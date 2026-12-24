/**
 * Rust P11 Context Quality Benchmark Harness.
 *
 * Runs the frozen 48-query evaluation set (or a single diagnostic query) for N trials
 * against `reverie.exe --sdk-bridge` on the frozen corpus directory, captures the exact
 * `codebase-retrieval` model_context returned to a loopback OpenAI-compatible protocol
 * fixture, writes `<output>/responses.json` in the exact schema required by
 * `scripts/verification/context-evaluation.mjs` and `scripts/verification/context-ndcg.mjs`,
 * and runs both evaluators to report Recall@10 (basic/hard) and nDCG@10.
 */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { startBridge } from './rust-bridge-client.mjs';
import {
  evaluateSet,
  FRAGMENT_LINES,
  QUALITY_THRESHOLDS,
  QUALITY_TRIALS,
  TOKEN_BUDGET,
  TOP_K,
} from './context-evaluation.mjs';
import { evaluateNdcgQuery } from './context-ndcg.mjs';

const SCRIPT_PATH = fileURLToPath(import.meta.url);
const SCRIPT_DIR = path.dirname(SCRIPT_PATH);
const ROOT = process.cwd();

const PYTHON_NDCG_BASELINE = Object.freeze({
  ndcg_at_10_macro: 0.0930520551512461,
  basic_ndcg_at_10_macro: 0.20915459272085332,
  hard_ndcg_at_10_macro: 0.03500078636644249,
});

function usage() {
  return [
    'Usage: node scripts/verification/rust-context-quality-benchmark.mjs [options]',
    '',
    'Options:',
    '  --binary <path>             Path to reverie.exe (default: ReverieCli-rs/target/release/reverie.exe)',
    '  --corpus <dir>              Frozen corpus directory (default: .runtime/phase0B/corpus)',
    '  --output <dir>              Output directory (default: .runtime/rust-3.0/context-quality-<timestamp>)',
    '  --trials <N>                Trials per query (default: 30 for formal; e.g. 3 for fast sanity check)',
    '  --labels <path>             Frozen labels JSON (default: testdata/context-evaluation/queries-v1.json)',
    '  --manifest <path>           Frozen corpus manifest JSON (default: testdata/context-evaluation/frozen-corpus-v1.json)',
    '  --semantic-dir <dir>        Optional local semantic resource bundle directory (enables hybrid retrieval)',
    '  --semantic-sha <sha256>     Optional expected SHA-256 of <semantic-dir>/manifest.json (auto-computed if omitted)',
    '  --semantic-threads <N>      ORT CPU threads for semantic inference (default: 6)',
    '  --query-id <id>             Optional single query ID for diagnostic run (non-formal)',
    '  --allow-incomplete-corpus   Allow running even if corpus manifest check finds missing/changed files (non-formal)',
    '  -h, --help                  Show this help message',
  ].join('\n');
}

function parseArgs(argv) {
  const defaultExe = path.join(
    ROOT,
    `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`,
  );
  const stamp = new Date().toISOString().replace(/[:.]/g, '-');
  const options = {
    binary: defaultExe,
    corpus: path.join(ROOT, '.runtime/phase0B/corpus'),
    output: path.join(ROOT, `.runtime/rust-3.0/context-quality-${stamp}`),
    trials: QUALITY_TRIALS,
    labels: path.join(ROOT, 'testdata/context-evaluation/queries-v1.json'),
    manifest: path.join(ROOT, 'testdata/context-evaluation/frozen-corpus-v1.json'),
    semanticDir: null,
    semanticSha: null,
    semanticThreads: 6,
    queryId: null,
    allowIncompleteCorpus: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === '-h' || flag === '--help') {
      process.stdout.write(`${usage()}\n`);
      process.exit(0);
    }
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`Missing value for ${flag}`);
      i += 1;
      return argv[i];
    };
    if (flag === '--binary') options.binary = path.resolve(next());
    else if (flag === '--corpus') options.corpus = path.resolve(next());
    else if (flag === '--output') options.output = path.resolve(next());
    else if (flag === '--trials') options.trials = Number.parseInt(next(), 10);
    else if (flag === '--labels') options.labels = path.resolve(next());
    else if (flag === '--manifest') options.manifest = path.resolve(next());
    else if (flag === '--semantic-dir') options.semanticDir = path.resolve(next());
    else if (flag === '--semantic-sha') options.semanticSha = next().trim().toLowerCase();
    else if (flag === '--semantic-threads') options.semanticThreads = Number.parseInt(next(), 10);
    else if (flag === '--query-id') options.queryId = next().trim();
    else if (flag === '--allow-incomplete-corpus') options.allowIncompleteCorpus = true;
    else throw new Error(`Unknown option: ${flag}\n\n${usage()}`);
  }
  if (!Number.isSafeInteger(options.trials) || options.trials < 1) {
    throw new Error('--trials must be a positive integer');
  }
  if (!Number.isSafeInteger(options.semanticThreads) || options.semanticThreads < 1) {
    throw new Error('--semantic-threads must be a positive integer');
  }
  if (options.semanticSha && !/^[a-f0-9]{64}$/.test(options.semanticSha)) {
    throw new Error('--semantic-sha must be a 64-character lowercase hex SHA-256 digest');
  }
  return options;
}

const sha256Bytes = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const sha256File = filePath => sha256Bytes(fs.readFileSync(filePath));
const mean = values => (values.length ? values.reduce((sum, v) => sum + v, 0) / values.length : null);
const range = values => (values.length ? [Math.min(...values), Math.max(...values)] : null);

function writeJson(filePath, data) {
  fs.writeFileSync(filePath, JSON.stringify(data, null, 2) + '\n', 'utf8');
}

function normalizeRelPath(filePath) {
  return String(filePath).replace(/\\/g, '/').replace(/^\.\//, '');
}

function verifyFrozenCorpus(corpusDir, manifest, allowIncomplete) {
  const provenanceByPath = new Map();
  const missing = [];
  const mismatched = [];
  for (const entry of manifest.files) {
    const rel = normalizeRelPath(entry.repo_relative_path);
    provenanceByPath.set(rel, entry);
    const full = path.join(corpusDir, rel);
    if (!fs.existsSync(full)) {
      missing.push(rel);
      continue;
    }
    const raw = fs.readFileSync(full);
    const workingHash = sha256Bytes(raw);
    if (workingHash !== entry.working_tree_sha256 && workingHash !== entry.file_sha256) {
      mismatched.push({
        path: rel,
        expected_working_tree_sha256: entry.working_tree_sha256,
        expected_file_sha256: entry.file_sha256,
        actual_sha256: workingHash,
      });
    }
  }
  const complete = missing.length === 0 && mismatched.length === 0;
  if (!complete && !allowIncomplete) {
    throw new Error(
      `Frozen corpus integrity check failed (${manifest.files.length - missing.length - mismatched.length}/${manifest.files.length} valid; ` +
      `missing=${missing.length}, mismatched=${mismatched.length}). Pass --allow-incomplete-corpus for non-formal diagnostics.`,
    );
  }
  return {
    provenanceByPath,
    integrity: {
      expected_files: manifest.files.length,
      verified_files: manifest.files.length - missing.length - mismatched.length,
      missing_files: missing,
      mismatched_files: mismatched,
      complete,
    },
  };
}

function createFixtureServer() {
  const state = {
    current: null,
    failure: null,
  };
  const server = http.createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const receivedNs = process.hrtime.bigint();
      const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      const current = state.current;
      if (!current) {
        throw new Error('Loopback fixture received a request with no active query');
      }
      const toolNames = (body.tools || []).map(item => item?.function?.name).filter(Boolean);
      const returned = (body.messages || []).filter(
        msg => msg.role === 'tool' && msg.tool_call_id === current.callId,
      );
      current.requests += 1;
      const toolName = toolNames.find(name =>
        ['codebase-retrieval', 'codebase_retrieval', 'retrieve_codebase', 'repo_context'].includes(name),
      );
      let message;
      let finishReason;
      let dispatching = false;
      if (toolName && returned.length === 0) {
        message = {
          role: 'assistant',
          content: null,
          tool_calls: [
            {
              id: current.callId,
              type: 'function',
              function: {
                name: toolName,
                arguments: JSON.stringify(current.arguments),
              },
            },
          ],
        };
        finishReason = 'tool_calls';
        dispatching = true;
      } else {
        message = {
          role: 'assistant',
          content: 'Local retrieval protocol fixture completed.',
        };
        finishReason = 'stop';
        if (returned.length > 0) {
          current.returnedNs = receivedNs;
          current.providerToolContent = returned.at(-1).content;
        }
      }
      const payload = Buffer.from(
        JSON.stringify({
          id: `p11-${current.callId}`,
          object: 'chat.completion',
          created: Math.floor(Date.now() / 1000),
          model: 'p11-context-fixture',
          choices: [{ index: 0, message, finish_reason: finishReason }],
          usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 },
        }),
        'utf8',
      );
      res.writeHead(200, {
        'content-type': 'application/json',
        'content-length': String(payload.length),
      });
      if (dispatching) {
        current.dispatchNs = process.hrtime.bigint();
      }
      res.end(payload);
    } catch (error) {
      state.failure = error;
      res.destroy(error);
    }
  });
  return { server, state };
}

function seedAppRoot(appRoot, serverPort) {
  fs.mkdirSync(path.join(appRoot, '.reverie'), { recursive: true });
  writeJson(path.join(appRoot, '.reverie/config.json'), {
    mode: 'reverie',
    auto_index: false,
    stream_responses: false,
    active_model_source: 'standard',
    active_model_index: 0,
    max_context_tokens: 128000,
    api_max_retries: 0,
    api_timeout: 300,
    models: [
      {
        model: 'p11-context-fixture',
        profile_id: 'p11-context-fixture',
        provider: 'openai-chat',
        model_display_name: 'Local retrieval protocol fixture',
        base_url: `http://127.0.0.1:${serverPort}/v1`,
        api_key: 'test-only',
        max_context_tokens: 128000,
      },
    ],
    security: {
      permission_level: 'full_control',
      permission_mode: 'default',
    },
  });
}

function readDurableToolMessage(projectDataDir, sessionId, callId) {
  const dbPath = path.toNamespacedPath(path.join(projectDataDir, 'conversations.sqlite3'));
  const db = new DatabaseSync(dbPath, { readOnly: true });
  try {
    const rows = sessionId
      ? db.prepare('SELECT payload FROM messages WHERE session_id = ? ORDER BY sequence').all(sessionId)
      : db.prepare('SELECT payload FROM messages ORDER BY sequence DESC LIMIT 20').all().reverse();
    const messages = rows.map(row => JSON.parse(row.payload));
    const found = messages.findLast(
      msg =>
        msg.role === 'tool' &&
        (msg.tool_call_id === callId ||
          ['codebase-retrieval', 'codebase_retrieval', 'retrieve_codebase', 'repo_context'].includes(msg.name)),
    );
    assert(found, `Durable codebase-retrieval tool message missing for call ${callId}`);
    return found;
  } finally {
    db.close();
  }
}

function mapProjectedFragments(projected, actualProviderContent, provenanceByPath, defaultSourceCommit) {
  assert.equal(
    actualProviderContent,
    projected.content,
    'Provider tool content diverged from durable data.model_context.content',
  );
  const actualChars = Array.from(actualProviderContent).length;
  const estimatedTokens = Math.floor(actualChars / 4);
  assert.equal(projected.characters, actualChars, 'model_context.characters mismatch');
  assert.equal(projected.estimated_tokens, estimatedTokens, 'model_context.estimated_tokens mismatch');
  assert(
    estimatedTokens <= TOKEN_BUDGET,
    `Returned context estimated tokens (${estimatedTokens}) exceed budget (${TOKEN_BUDGET})`,
  );

  const contextBytes = Buffer.from(actualProviderContent, 'utf8');
  const fragments = [];
  for (const frag of projected.fragments) {
    const relPath = normalizeRelPath(frag.file_path);
    const info = provenanceByPath.get(relPath);
    assert(info, `Returned fragment path not in frozen-corpus-v1.json: ${relPath}`);
    const slice = contextBytes.subarray(frag.context_start_byte, frag.context_end_byte).toString('utf8');
    assert.equal(slice, frag.rendered_text, `Fragment byte slice mismatch for ${relPath}`);
    assert.equal(
      frag.fragment_sha256,
      sha256Bytes(Buffer.from(slice, 'utf8')),
      `Fragment SHA-256 mismatch for ${relPath}`,
    );
    assert(
      frag.end_line - frag.start_line + 1 <= FRAGMENT_LINES,
      `Fragment exceeds ${FRAGMENT_LINES} lines: ${relPath}:${frag.start_line}-${frag.end_line}`,
    );
    assert(
      frag.content_hash === info.file_sha256 || frag.content_hash === info.working_tree_sha256,
      `Fragment content_hash mismatch for ${relPath}: got ${frag.content_hash}`,
    );
    const countEvalLines = text => {
      const split = text.replace(/\r\n/g, '\n').split('\n');
      if (split.at(-1) === '') split.pop();
      return split.length;
    };
    let effectiveEndLine = frag.end_line;
    let effectiveRendered = frag.rendered_text;
    let effectiveEndByte = frag.context_end_byte;
    while (
      countEvalLines(effectiveRendered) < effectiveEndLine - frag.start_line + 1 &&
      effectiveRendered.endsWith('\n') &&
      effectiveEndLine > frag.start_line &&
      effectiveEndByte - 1 > frag.context_start_byte
    ) {
      // Rust render_model_context joins lines with LF; trailing blank lines end
      // with '\n', which context-evaluation.mjs's lines() pops. Narrow end_line
      // and context_end_byte in lockstep without altering context_string bytes.
      effectiveEndLine -= 1;
      effectiveRendered = effectiveRendered.slice(0, -1);
      effectiveEndByte -= 1;
    }
    fragments.push({
      repo_relative_path: relPath,
      source_commit: info.source_commit || defaultSourceCommit,
      blob_sha1: info.blob_sha1,
      file_sha256: info.file_sha256,
      start_line: frag.start_line,
      end_line: effectiveEndLine,
      rendered_text: effectiveRendered,
      render_format: frag.render_format,
      context_start_byte: frag.context_start_byte,
      context_end_byte: effectiveEndByte,
    });
  }
  return { fragments, estimatedTokens, actualChars };
}

function evaluateNonFormalTrials(labels, responses, trialsCount, selectedQueries) {
  const subsetLabels = { ...labels, queries: selectedQueries };
  const trialBuckets = Array.from({ length: trialsCount }, () => []);
  for (const rec of responses) {
    trialBuckets[rec.trial - 1].push(rec);
  }
  const perTrialScores = trialBuckets.map(bucket => evaluateSet(subsetLabels, bucket));
  const recallResults = selectedQueries.map((query, idx) => {
    const rows = perTrialScores.map((score, t) => ({ trial: t + 1, ...score.results[idx] }));
    const vals = rows.map(r => r.recall_at_10);
    const avg = mean(vals);
    return {
      query_id: query.id,
      domain: query.domain,
      family: query.family,
      query_language: query.query_language,
      required: rows[0].required,
      trials_per_query: rows.length,
      recall_at_10_mean: avg,
      recall_at_10_range: range(vals),
      recall_at_10_population_stddev: Math.sqrt(mean(vals.map(v => (v - avg) ** 2))),
      overlength_runs: rows.filter(r => !r.actual_fragment_bounds_passed).length,
      trials: rows,
    };
  });
  const avgFamily = (group, fam) => mean(group.filter(r => r.family === fam).map(r => r.recall_at_10_mean));
  const basicRecall = avgFamily(recallResults, 'basic');
  const hardRecall = avgFamily(recallResults, 'hard');
  const fragmentBoundsPassed = recallResults.every(r => r.overlength_runs === 0);
  const thresholdsMet =
    fragmentBoundsPassed &&
    basicRecall !== null &&
    hardRecall !== null &&
    basicRecall >= QUALITY_THRESHOLDS.basic_recall_at_10_macro_minimum &&
    hardRecall >= QUALITY_THRESHOLDS.hard_recall_at_10_macro_minimum;
  const recallDomains = Object.fromEntries(
    [...new Set(recallResults.map(r => r.domain))].map(domain => {
      const group = recallResults.filter(r => r.domain === domain);
      return [
        domain,
        {
          queries: group.length,
          basic_recall_at_10_macro: avgFamily(group, 'basic'),
          hard_recall_at_10_macro: avgFamily(group, 'hard'),
        },
      ];
    }),
  );
  const scores = {
    schema: 'reverie.context-evaluation.repeated-scores.v1',
    formal: false,
    aggregation: `mean Recall per question over ${trialsCount} trials, then equal-weight per-question macro average`,
    queries: recallResults.length,
    observations: responses.length,
    trials_per_query: trialsCount,
    budget: perTrialScores[0].budget,
    domains: recallDomains,
    basic_recall_at_10_macro: basicRecall,
    hard_recall_at_10_macro: hardRecall,
    basic_macro_range: range(perTrialScores.map(s => s.basic_recall_at_10_macro).filter(v => v !== null)),
    hard_macro_range: range(perTrialScores.map(s => s.hard_recall_at_10_macro).filter(v => v !== null)),
    actual_fragment_bounds_passed: fragmentBoundsPassed,
    quality_gate: {
      ...QUALITY_THRESHOLDS,
      actual_fragment_bounds_passed: fragmentBoundsPassed,
      thresholds_met: thresholdsMet,
    },
    ndcg_at_10: null,
    ndcg_status: perTrialScores[0].ndcg_status,
    results: recallResults,
  };

  const labelsById = new Map(selectedQueries.map(q => [q.id, q]));
  const byQuery = new Map(selectedQueries.map(q => [q.id, []]));
  for (const rec of responses) {
    byQuery.get(rec.query_id).push({
      trial: rec.trial,
      ...evaluateNdcgQuery(labelsById.get(rec.query_id), rec, labels.source_commit),
    });
  }
  const ndcgResults = selectedQueries.map(query => {
    const trials = byQuery.get(query.id).sort((a, b) => a.trial - b.trial);
    const vals = trials.map(item => item.ndcg_at_10);
    const avg = mean(vals);
    return {
      query_id: query.id,
      domain: query.domain,
      family: query.family,
      trials_per_query: trials.length,
      ndcg_at_10_mean: avg,
      ndcg_at_10_range: range(vals),
      ndcg_at_10_population_stddev: Math.sqrt(mean(vals.map(v => (v - avg) ** 2))),
      trials,
    };
  });
  const ndcgFamilyMean = (items, fam) => mean(items.filter(i => i.family === fam).map(i => i.ndcg_at_10_mean));
  const ndcg = {
    schema: 'reverie.context-evaluation.ndcg-observation.v1',
    formal: false,
    source_commit: labels.source_commit,
    observations: responses.length,
    queries: ndcgResults.length,
    trials_per_query: trialsCount,
    acceptance_gate: false,
    budget: scores.budget,
    policy: {
      required_grade: 2,
      supplementary_grade: 1,
      gain: '2^grade-1',
      discount: 'log2(rank+1)',
      matching: 'one-to-one; ranks in returned order, required first, augment equal-grade matches',
      ideal: `all frozen evidence grades descending, at most ${TOP_K}`,
      aggregation: `mean per question over ${trialsCount} trials, then equal-weight macro average`,
    },
    ndcg_at_10_macro: mean(ndcgResults.map(i => i.ndcg_at_10_mean)),
    basic_ndcg_at_10_macro: ndcgFamilyMean(ndcgResults, 'basic'),
    hard_ndcg_at_10_macro: ndcgFamilyMean(ndcgResults, 'hard'),
    domains: Object.fromEntries(
      [...new Set(ndcgResults.map(i => i.domain))].map(domain => {
        const items = ndcgResults.filter(i => i.domain === domain);
        return [
          domain,
          {
            basic_ndcg_at_10_macro: ndcgFamilyMean(items, 'basic'),
            hard_ndcg_at_10_macro: ndcgFamilyMean(items, 'hard'),
          },
        ];
      }),
    ),
    results: ndcgResults,
  };
  return { scores, ndcg };
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (!fs.existsSync(options.binary)) {
    throw new Error(`Binary not found: ${options.binary}`);
  }
  if (!fs.existsSync(options.corpus)) {
    throw new Error(`Corpus directory not found: ${options.corpus}`);
  }
  if (fs.existsSync(options.output)) {
    throw new Error(`Output directory already exists (use a fresh directory): ${options.output}`);
  }

  const labelBytes = fs.readFileSync(options.labels);
  const labels = JSON.parse(labelBytes);
  assert.equal(
    labels.status,
    'frozen_after_independent_cross_review',
    'Labels must be frozen_after_independent_cross_review',
  );
  const manifestBytes = fs.readFileSync(options.manifest);
  const manifest = JSON.parse(manifestBytes);
  const { provenanceByPath, integrity: corpusIntegrity } = verifyFrozenCorpus(
    options.corpus,
    manifest,
    options.allowIncompleteCorpus,
  );

  let semanticSha = options.semanticSha;
  if (options.semanticDir) {
    const manifestPath = path.join(options.semanticDir, 'manifest.json');
    if (!fs.existsSync(manifestPath)) {
      throw new Error(`Semantic bundle manifest not found: ${manifestPath}`);
    }
    const actualSha = sha256File(manifestPath);
    if (semanticSha && semanticSha !== actualSha) {
      throw new Error(`Semantic manifest SHA-256 mismatch: expected ${semanticSha}, got ${actualSha}`);
    }
    semanticSha = actualSha;
  }

  let queries = labels.queries;
  if (options.queryId) {
    queries = queries.filter(q => q.id === options.queryId);
    if (queries.length !== 1) {
      throw new Error(`Requested --query-id not found in labels: ${options.queryId}`);
    }
  }

  const isFormalRun =
    options.trials === QUALITY_TRIALS &&
    !options.queryId &&
    queries.length === labels.queries.length &&
    corpusIntegrity.complete;

  fs.mkdirSync(options.output, { recursive: true });
  const appRoot = path.join(options.output, 'app');
  const tempDir = path.join(options.output, 'temp');
  fs.mkdirSync(tempDir, { recursive: true });

  const { server, state: fixtureState } = createFixtureServer();
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const serverPort = server.address().port;
  seedAppRoot(appRoot, serverPort);

  const startedAt = new Date().toISOString();
  const responsesJsonlPath = path.join(options.output, 'responses.jsonl');
  const responsesJsonPath = path.join(options.output, 'responses.json');
  const scoresJsonPath = path.join(options.output, 'scores.json');
  const ndcgJsonPath = path.join(options.output, 'ndcg.json');
  const progressJsonPath = path.join(options.output, 'progress.json');
  const summaryJsonPath = path.join(options.output, 'summary.json');

  const records = [];
  const jsonlStream = fs.createWriteStream(responsesJsonlPath, { flags: 'wx', encoding: 'utf8' });
  let bridge = null;
  let semanticStatus = null;
  let structuralIndexMs = null;
  let semanticIndexMs = null;

  try {
    const env = {
      NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(','),
      TEMP: tempDir,
      TMP: tempDir,
      GIT_CEILING_DIRECTORIES: options.corpus,
    };
    bridge = startBridge(options.binary, options.corpus, appRoot, env);
    await bridge.ready;

    const initialized = await bridge.request(
      'initialize',
      { projectRoot: options.corpus, deferPayloads: true },
      60000,
    );
    assert.equal(initialized.type, 'state', JSON.stringify(initialized));
    const projectDataDir = initialized.state.workspace.project_data_dir;

    const indexStart = process.hrtime.bigint();
    const indexed = await bridge.request('indexWorkspace', { force: false }, 600000);
    structuralIndexMs = Number(process.hrtime.bigint() - indexStart) / 1e6;
    assert.equal(indexed.type, 'workspace.indexed', JSON.stringify(indexed));
    assert.equal(indexed.workspace.index_ready, true, 'Structural index not ready after indexWorkspace');

    if (options.semanticDir) {
      const installed = await bridge.request(
        'installSemanticResources',
        {
          directory: options.semanticDir,
          manifestSha256: semanticSha,
          device: 'cpu',
          threads: options.semanticThreads,
          operationId: 'p11-install-semantic',
        },
        300000,
      );
      assert.equal(installed.type, 'context.resources', JSON.stringify(installed));
      assert.equal(installed.activated, true, 'Semantic resources failed to activate');

      const semStart = process.hrtime.bigint();
      const semIndexed = await bridge.request(
        'indexSemanticWorkspace',
        { operationId: 'p11-index-semantic' },
        3600000,
      );
      semanticIndexMs = Number(process.hrtime.bigint() - semStart) / 1e6;
      assert.equal(semIndexed.type, 'context.semantic-indexed', JSON.stringify(semIndexed));
      semanticStatus = semIndexed.context_engine.semantic_index;

      const warmed = await bridge.request('warmSemanticResources', {}, 300000);
      assert.equal(warmed.type, 'context.resources', JSON.stringify(warmed));
    }

    const totalExpected = options.trials * queries.length;
    for (let trial = 1; trial <= options.trials; trial += 1) {
      for (const query of queries) {
        const callId = `p11_t${String(trial).padStart(2, '0')}_${query.id}`;
        const toolArgs = {
          query_type: 'task',
          query: query.query,
          max_files: 6,
          max_symbols: 12,
          max_tokens: TOKEN_BUDGET,
          include_history: true,
          include_memory: true,
        };
        const current = {
          callId,
          arguments: toolArgs,
          requests: 0,
          dispatchNs: null,
          returnedNs: null,
          providerToolContent: null,
        };
        fixtureState.current = current;

        const promptStart = process.hrtime.bigint();
        const reply = await bridge.request(
          'runPrompt',
          {
            prompt: '执行一次只读上下文查询后结束。',
            stream: false,
            freshSession: true,
            noIndex: true,
          },
          300000,
        );
        const promptMs = Number(process.hrtime.bigint() - promptStart) / 1e6;
        assert.ifError(fixtureState.failure);
        assert.equal(reply.type, 'prompt.result', JSON.stringify(reply));
        assert.equal(reply.result.success, true, JSON.stringify(reply));
        assert.equal(current.requests, 2, `Expected 2 provider requests for ${callId}, got ${current.requests}`);
        assert.equal(typeof current.providerToolContent, 'string', `Missing provider tool output for ${callId}`);

        const sessionId = reply.session?.id || reply.result?.session_id || null;
        const durable = readDurableToolMessage(projectDataDir, sessionId, callId);
        const toolResult = JSON.parse(durable.content);
        assert.equal(toolResult.success, true, `Tool result failed for ${callId}`);
        const parsedOutput = JSON.parse(toolResult.output);
        const projected = toolResult.data.model_context;
        assert(projected && typeof projected.content === 'string', `Missing data.model_context for ${callId}`);

        const { fragments, estimatedTokens, actualChars } = mapProjectedFragments(
          projected,
          current.providerToolContent,
          provenanceByPath,
          labels.source_commit,
        );

        const queryDispatchMs =
          current.dispatchNs !== null && current.returnedNs !== null
            ? Number(current.returnedNs - current.dispatchNs) / 1e6
            : null;

        const record = {
          query_id: query.id,
          trial,
          context_string: projected.content,
          fragments,
          context_sha256: sha256Bytes(Buffer.from(projected.content, 'utf8')),
          estimated_tokens: estimatedTokens,
          characters: actualChars,
          query_dispatch_to_complete_return_ms: queryDispatchMs,
          sdk_prompt_request_ms: promptMs,
          semantic_used: Boolean(parsedOutput?.components?.semantic),
          backend: 'rust',
        };
        records.push(record);
        jsonlStream.write(JSON.stringify(record) + '\n');
        writeJson(progressJsonPath, {
          completed_observations: records.length,
          expected_observations: totalExpected,
          last_query: query.id,
          last_trial: trial,
          complete: false,
        });
        process.stdout.write(
          JSON.stringify({
            trial,
            query_id: query.id,
            fragments: fragments.length,
            estimated_tokens: estimatedTokens,
            semantic_used: record.semantic_used,
            query_ms: queryDispatchMs !== null ? Number(queryDispatchMs.toFixed(2)) : null,
          }) + '\n',
        );
      }
    }

    await bridge.request('shutdown', {}, 30000);
    const closed = await bridge.closed;
    assert.equal(closed.code, 0, `Bridge exited with code ${closed.code}: ${closed.stderr}`);
    bridge = null;

    await new Promise((resolve, reject) => {
      jsonlStream.end(err => (err ? reject(err) : resolve()));
    });
    writeJson(responsesJsonPath, records);
    writeJson(progressJsonPath, {
      completed_observations: records.length,
      expected_observations: totalExpected,
      last_query: records.at(-1)?.query_id || null,
      last_trial: records.at(-1)?.trial || null,
      complete: true,
    });

    let scores;
    let ndcg;
    if (options.trials === QUALITY_TRIALS && !options.queryId && queries.length === labels.queries.length) {
      const evalScript = path.join(SCRIPT_DIR, 'context-evaluation.mjs');
      const ndcgScript = path.join(SCRIPT_DIR, 'context-ndcg.mjs');

      const evalRun = spawnSync(
        process.execPath,
        [evalScript, options.labels, responsesJsonPath, scoresJsonPath],
        { encoding: 'utf8', windowsHide: true },
      );
      if (evalRun.status !== 0) {
        throw new Error(`context-evaluation.mjs failed (${evalRun.status}): ${evalRun.stderr || evalRun.stdout}`);
      }
      const ndcgRun = spawnSync(
        process.execPath,
        [ndcgScript, options.labels, responsesJsonPath, ndcgJsonPath],
        { encoding: 'utf8', windowsHide: true },
      );
      if (ndcgRun.status !== 0) {
        throw new Error(`context-ndcg.mjs failed (${ndcgRun.status}): ${ndcgRun.stderr || ndcgRun.stdout}`);
      }
      scores = JSON.parse(fs.readFileSync(scoresJsonPath, 'utf8'));
      ndcg = JSON.parse(fs.readFileSync(ndcgJsonPath, 'utf8'));
    } else {
      const evaluated = evaluateNonFormalTrials(labels, records, options.trials, queries);
      scores = {
        ...evaluated.scores,
        labels_sha256: sha256Bytes(labelBytes),
        responses_sha256: sha256File(responsesJsonPath),
      };
      ndcg = {
        ...evaluated.ndcg,
        computed_at: new Date().toISOString(),
        labels_sha256: sha256Bytes(labelBytes),
        responses_sha256: sha256File(responsesJsonPath),
      };
      writeJson(scoresJsonPath, scores);
      writeJson(ndcgJsonPath, ndcg);
    }

    const summary = {
      schema: 'reverie.rust-context-quality-benchmark.v1',
      formal: isFormalRun,
      started_at: startedAt,
      finished_at: new Date().toISOString(),
      hardware: {
        platform: `${os.platform()}-${os.release()}`,
        arch: os.arch(),
        cpus: os.cpus().length,
        cpu_model: os.cpus()[0]?.model || 'unknown',
        memory_bytes: os.totalmem(),
      },
      executable: options.binary,
      executable_sha256: sha256File(options.binary),
      harness_sha256: sha256File(SCRIPT_PATH),
      labels_sha256: sha256Bytes(labelBytes),
      manifest_sha256: sha256Bytes(manifestBytes),
      responses_sha256: sha256File(responsesJsonPath),
      scores_sha256: sha256File(scoresJsonPath),
      ndcg_sha256: sha256File(ndcgJsonPath),
      corpus_integrity: corpusIntegrity,
      semantic: options.semanticDir
        ? {
            enabled: true,
            bundle_dir: options.semanticDir,
            manifest_sha256: semanticSha,
            threads: options.semanticThreads,
            semantic_index_ms: semanticIndexMs,
            semantic_index: semanticStatus,
          }
        : { enabled: false },
      structural_index_ms: structuralIndexMs,
      trials_per_query: options.trials,
      queries: queries.length,
      observations: records.length,
      recall_at_10: {
        basic_macro: scores.basic_recall_at_10_macro,
        hard_macro: scores.hard_recall_at_10_macro,
        basic_threshold_minimum: QUALITY_THRESHOLDS.basic_recall_at_10_macro_minimum,
        hard_threshold_minimum: QUALITY_THRESHOLDS.hard_recall_at_10_macro_minimum,
        actual_fragment_bounds_passed: scores.actual_fragment_bounds_passed,
        thresholds_met: Boolean(scores.quality_gate?.thresholds_met),
        domains: scores.domains,
      },
      ndcg_at_10_observation: {
        acceptance_gate: false,
        macro: ndcg.ndcg_at_10_macro,
        basic_macro: ndcg.basic_ndcg_at_10_macro,
        hard_macro: ndcg.hard_ndcg_at_10_macro,
        python_baseline: PYTHON_NDCG_BASELINE,
        domains: ndcg.domains,
      },
      outputs: {
        responses: responsesJsonPath,
        scores: scoresJsonPath,
        ndcg: ndcgJsonPath,
        summary: summaryJsonPath,
      },
    };
    writeJson(summaryJsonPath, summary);
    process.stdout.write(
      JSON.stringify({
        formal: summary.formal,
        queries: summary.queries,
        trials: summary.trials_per_query,
        basic_recall_at_10_macro: summary.recall_at_10.basic_macro,
        hard_recall_at_10_macro: summary.recall_at_10.hard_macro,
        thresholds_met: summary.recall_at_10.thresholds_met,
        ndcg_at_10_macro: summary.ndcg_at_10_observation.macro,
        basic_ndcg_at_10_macro: summary.ndcg_at_10_observation.basic_macro,
        hard_ndcg_at_10_macro: summary.ndcg_at_10_observation.hard_macro,
        summary: summaryJsonPath,
      }) + '\n',
    );
  } finally {
    if (!jsonlStream.writableEnded) {
      jsonlStream.end();
    }
    if (bridge && bridge.child.exitCode === null) {
      bridge.child.stdin.end();
      await bridge.closed.catch(() => {});
    }
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
  }
}

main().catch(error => {
  process.stderr.write(`${error?.stack || error}\n`);
  process.exit(1);
});
