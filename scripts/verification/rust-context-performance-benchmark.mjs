/**
 * Rust P12 Context Performance Benchmark Harness.
 *
 * Matches the measurement protocol in `tasks/rust-3.0/python-performance-baseline-v1.json`:
 *   1. SDK Startup: fresh_profile & prewarmed_profile x N trials (<= 50% of Python median & p95)
 *   2. Full Structure Index: fresh_process_missing_index & prewarmed_complete_rebuild x N trials (<= 50% of Python median & p95)
 *   3. Basic Retrieval: 16 frozen basic queries x N batches, cold (fresh_process with existing index)
 *      and prewarmed (prewarmed_process after full warmup batch) (<= 50% of Python median & p95)
 *   4. Optional Semantic CPU N=16 Prewarmed p95: against a local semantic bundle (e.g.
 *      `.runtime/rust-3.0/semantic-resources/int8-gather-v2`), verifying CPU p95 <= 2000ms.
 */
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { startBridge } from './rust-bridge-client.mjs';
import { TOKEN_BUDGET } from './context-evaluation.mjs';

const SCRIPT_PATH = fileURLToPath(import.meta.url);
const ROOT = process.cwd();
const SEMANTIC_CPU_P95_THRESHOLD_MS = 2000;
const PYTHON_RATIO_THRESHOLD = 0.5;

function usage() {
  return [
    'Usage: node scripts/verification/rust-context-performance-benchmark.mjs [options]',
    '',
    'Options:',
    '  --binary <path>             Path to reverie.exe (default: ReverieCli-rs/target/release/reverie.exe)',
    '  --corpus <dir>              Frozen corpus directory (default: .runtime/phase0B/corpus)',
    '  --output <dir>              Output directory (default: .runtime/rust-3.0/context-perf-<timestamp>)',
    '  --batches <N>               Number of trials/batches per phase (default: 30; e.g. 3 for fast sanity check)',
    '  --trials <N>                Alias for --batches',
    '  --baseline <path>           Python baseline JSON (default: tasks/rust-3.0/python-performance-baseline-v1.json)',
    '  --labels <path>             Frozen labels JSON (default: testdata/context-evaluation/queries-v1.json)',
    '  --manifest <path>           Frozen corpus manifest JSON (default: testdata/context-evaluation/frozen-corpus-v1.json)',
    '  --semantic-dir <dir>        Optional local semantic bundle dir (e.g. .runtime/rust-3.0/semantic-resources/int8-gather-v2)',
    '  --semantic-sha <sha256>     Optional expected SHA-256 of <semantic-dir>/manifest.json (auto-computed if omitted)',
    '  --semantic-threads <N>      ORT CPU threads for semantic inference (default: 6)',
    '  --semantic-batches <N>      Number of 16-query batches for semantic CPU measurement (default: 1 => N=16)',
    '  --warm-wait-ms <ms>         Inter-batch wait between prewarmed basic retrieval batches (default: 0)',
    '  --skip-startup              Skip SDK startup phase',
    '  --skip-index                Skip full structure index phase',
    '  --skip-basic-retrieval      Skip 16-basic-query retrieval phase',
    '  --skip-semantic             Skip semantic CPU phase even if --semantic-dir is passed',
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
    output: path.join(ROOT, `.runtime/rust-3.0/context-perf-${stamp}`),
    batches: 30,
    baseline: path.join(ROOT, 'tasks/rust-3.0/python-performance-baseline-v1.json'),
    labels: path.join(ROOT, 'testdata/context-evaluation/queries-v1.json'),
    manifest: path.join(ROOT, 'testdata/context-evaluation/frozen-corpus-v1.json'),
    semanticDir: null,
    semanticSha: null,
    semanticThreads: 6,
    semanticBatches: 1,
    warmWaitMs: 0,
    skipStartup: false,
    skipIndex: false,
    skipBasicRetrieval: false,
    skipSemantic: false,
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
    else if (flag === '--batches' || flag === '--trials') options.batches = Number.parseInt(next(), 10);
    else if (flag === '--baseline') options.baseline = path.resolve(next());
    else if (flag === '--labels') options.labels = path.resolve(next());
    else if (flag === '--manifest') options.manifest = path.resolve(next());
    else if (flag === '--semantic-dir') options.semanticDir = path.resolve(next());
    else if (flag === '--semantic-sha') options.semanticSha = next().trim().toLowerCase();
    else if (flag === '--semantic-threads') options.semanticThreads = Number.parseInt(next(), 10);
    else if (flag === '--semantic-batches') options.semanticBatches = Number.parseInt(next(), 10);
    else if (flag === '--warm-wait-ms') options.warmWaitMs = Number.parseInt(next(), 10);
    else if (flag === '--skip-startup') options.skipStartup = true;
    else if (flag === '--skip-index') options.skipIndex = true;
    else if (flag === '--skip-basic-retrieval') options.skipBasicRetrieval = true;
    else if (flag === '--skip-semantic') options.skipSemantic = true;
    else if (flag === '--allow-incomplete-corpus') options.allowIncompleteCorpus = true;
    else throw new Error(`Unknown option: ${flag}\n\n${usage()}`);
  }
  if (!Number.isSafeInteger(options.batches) || options.batches < 1) {
    throw new Error('--batches must be a positive integer');
  }
  if (!Number.isSafeInteger(options.semanticThreads) || options.semanticThreads < 1) {
    throw new Error('--semantic-threads must be a positive integer');
  }
  if (!Number.isSafeInteger(options.semanticBatches) || options.semanticBatches < 1) {
    throw new Error('--semantic-batches must be a positive integer');
  }
  if (!Number.isSafeInteger(options.warmWaitMs) || options.warmWaitMs < 0) {
    throw new Error('--warm-wait-ms must be a non-negative integer');
  }
  if (options.semanticSha && !/^[a-f0-9]{64}$/.test(options.semanticSha)) {
    throw new Error('--semantic-sha must be a 64-character lowercase hex SHA-256 digest');
  }
  return options;
}

const sha256Bytes = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const sha256File = filePath => sha256Bytes(fs.readFileSync(filePath));

function writeJson(filePath, data) {
  fs.writeFileSync(filePath, JSON.stringify(data, null, 2) + '\n', 'utf8');
}

function distribution(values) {
  if (!values.length) {
    return { n: 0, median: null, p95: null, p95_method: 'nearest rank', min: null, max: null, samples: [] };
  }
  const ordered = [...values].sort((a, b) => a - b);
  const mid = Math.floor(ordered.length / 2);
  const median = ordered.length % 2 === 1 ? ordered[mid] : (ordered[mid - 1] + ordered[mid]) / 2;
  const p95Index = Math.floor((ordered.length * 95 + 99) / 100) - 1;
  return {
    n: values.length,
    median,
    p95: ordered[Math.max(0, Math.min(ordered.length - 1, p95Index))],
    p95_method: 'nearest rank',
    min: ordered[0],
    max: ordered[ordered.length - 1],
    samples: values,
  };
}

function compareAgainstPython50Pct(rustDist, pythonDist) {
  const thresholdMedian = pythonDist.median * PYTHON_RATIO_THRESHOLD;
  const thresholdP95 = pythonDist.p95 * PYTHON_RATIO_THRESHOLD;
  const medianPassed = rustDist.median !== null && rustDist.median <= thresholdMedian;
  const p95Passed = rustDist.p95 !== null && rustDist.p95 <= thresholdP95;
  return {
    rust_n: rustDist.n,
    python_n: pythonDist.n,
    rust_median_ms: rustDist.median,
    python_median_ms: pythonDist.median,
    ratio_median: rustDist.median !== null ? rustDist.median / pythonDist.median : null,
    threshold_50pct_median_ms: thresholdMedian,
    median_passed: medianPassed,
    rust_p95_ms: rustDist.p95,
    python_p95_ms: pythonDist.p95,
    ratio_p95: rustDist.p95 !== null ? rustDist.p95 / pythonDist.p95 : null,
    threshold_50pct_p95_ms: thresholdP95,
    p95_passed: p95Passed,
    passed: medianPassed && p95Passed,
  };
}

function verifyFrozenCorpus(corpusDir, manifest, allowIncomplete) {
  const missing = [];
  const mismatched = [];
  for (const entry of manifest.files) {
    const rel = String(entry.repo_relative_path).replace(/\\/g, '/');
    const full = path.join(corpusDir, rel);
    if (!fs.existsSync(full)) {
      missing.push(rel);
      continue;
    }
    const hash = sha256File(full);
    if (hash !== entry.working_tree_sha256 && hash !== entry.file_sha256) {
      mismatched.push(rel);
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
    expected_files: manifest.files.length,
    verified_files: manifest.files.length - missing.length - mismatched.length,
    missing_files: missing,
    mismatched_files: mismatched,
    complete,
  };
}

function createProfile(profileDir, corpusDir, serverPort = null, seedProjectsDir = null) {
  fs.mkdirSync(profileDir, { recursive: true });
  const tempDir = path.join(profileDir, 'temp');
  const roamingDir = path.join(profileDir, 'roaming');
  const localDir = path.join(profileDir, 'local');
  const appRoot = path.join(profileDir, 'app');
  for (const dir of [tempDir, roamingDir, localDir, path.join(appRoot, '.reverie')]) {
    fs.mkdirSync(dir, { recursive: true });
  }
  const config =
    serverPort === null
      ? { auto_index: false }
      : {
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
              model: 'p12-context-fixture',
              profile_id: 'p12-context-fixture',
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
        };
  writeJson(path.join(appRoot, '.reverie/config.json'), config);

  if (seedProjectsDir && fs.existsSync(seedProjectsDir)) {
    const destProjectsDir = path.join(appRoot, '.reverie/projects');
    fs.cpSync(seedProjectsDir, destProjectsDir, {
      recursive: true,
      filter: src => !path.basename(src).startsWith('conversations.sqlite3'),
    });
  }

  const env = {
    TEMP: tempDir,
    TMP: tempDir,
    APPDATA: roamingDir,
    LOCALAPPDATA: localDir,
    NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(','),
    GIT_CEILING_DIRECTORIES: corpusDir,
  };
  return { appRoot, env };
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
          current.output = returned.at(-1).content;
        }
      }
      const payload = Buffer.from(
        JSON.stringify({
          id: `p12-${current.callId}`,
          object: 'chat.completion',
          created: Math.floor(Date.now() / 1000),
          model: 'p12-context-fixture',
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

async function shutdownBridge(bridge) {
  const start = process.hrtime.bigint();
  await bridge.request('shutdown', {}, 30000);
  const closed = await bridge.closed;
  assert.equal(closed.code, 0, `Bridge exited with code ${closed.code}: ${closed.stderr}`);
  return {
    exit_code: closed.code,
    shutdown_ms: Number(process.hrtime.bigint() - start) / 1e6,
  };
}

async function runQueryBatch(bridge, fixtureState, queries, group, batchNum) {
  const rows = [];
  for (const query of queries) {
    const callId = `p12_${group}_${batchNum}_${query.id}`;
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
      output: null,
    };
    fixtureState.current = current;

    const reqStart = process.hrtime.bigint();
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
    const sdkPromptRequestMs = Number(process.hrtime.bigint() - reqStart) / 1e6;
    assert.ifError(fixtureState.failure);
    assert.equal(reply.type, 'prompt.result', JSON.stringify(reply));
    assert.equal(reply.result.success, true, JSON.stringify(reply));
    assert.equal(current.requests, 2, `Expected 2 provider turns for ${callId}, got ${current.requests}`);
    assert.equal(typeof current.output, 'string', `Missing tool output for ${callId}`);
    assert(current.output.includes('[REVERIE CONTEXT ENGINE]'), `Unexpected context header for ${callId}`);

    const tokenEstimate = Math.floor(Array.from(current.output).length / 4);
    assert(tokenEstimate <= TOKEN_BUDGET, `Token estimate ${tokenEstimate} exceeded ${TOKEN_BUDGET}`);

    const queryDispatchMs = Number(current.returnedNs - current.dispatchNs) / 1e6;
    rows.push({
      group,
      batch: batchNum,
      query_id: query.id,
      sdk_prompt_request_ms: sdkPromptRequestMs,
      query_dispatch_to_complete_return_ms: queryDispatchMs,
      context_sha256: sha256Bytes(Buffer.from(current.output, 'utf8')),
      context_bytes: Buffer.byteLength(current.output, 'utf8'),
      estimated_tokens: tokenEstimate,
    });
  }
  const statusReply = await bridge.request('getContextStatus', {}, 30000);
  assert.equal(statusReply.type, 'context.status', JSON.stringify(statusReply));
  const engine = statusReply.context_engine;
  assert.equal(engine.ready, true, 'Context engine not ready after batch');
  assert.equal(engine.backend, 'rust', 'Expected rust context engine backend');

  return {
    group,
    batch: batchNum,
    queries: rows,
    context_status: engine,
    complete_query_batch_ms: rows.reduce((sum, r) => sum + r.query_dispatch_to_complete_return_ms, 0),
    complete_sdk_batch_ms: rows.reduce((sum, r) => sum + r.sdk_prompt_request_ms, 0),
  };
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

  const baselineBytes = fs.readFileSync(options.baseline);
  const baseline = JSON.parse(baselineBytes);
  const labelBytes = fs.readFileSync(options.labels);
  const labels = JSON.parse(labelBytes);
  assert.equal(
    labels.status,
    'frozen_after_independent_cross_review',
    'Labels must be frozen_after_independent_cross_review',
  );
  const basicQueries = labels.queries.filter(q => q.family === 'basic');
  assert.equal(basicQueries.length, 16, `Expected 16 frozen basic queries, got ${basicQueries.length}`);

  const manifestBytes = fs.readFileSync(options.manifest);
  const manifest = JSON.parse(manifestBytes);
  const corpusIntegrity = verifyFrozenCorpus(options.corpus, manifest, options.allowIncompleteCorpus);

  let semanticSha = options.semanticSha;
  const runSemantic = Boolean(options.semanticDir) && !options.skipSemantic;
  if (runSemantic) {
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

  fs.mkdirSync(options.output, { recursive: true });
  const progressPath = path.join(options.output, 'progress.json');
  const reportPath = path.join(options.output, 'report.json');

  const isFormal =
    options.batches >= 30 &&
    corpusIntegrity.complete &&
    !options.skipStartup &&
    !options.skipIndex &&
    !options.skipBasicRetrieval;

  const report = {
    schema: 'reverie.rust-context-performance-benchmark.v1',
    formal: isFormal,
    passed: false,
    started_at: new Date().toISOString(),
    finished_at: null,
    hardware: {
      platform: `${os.platform()}-${os.release()}`,
      arch: os.arch(),
      logical_cores: os.cpus().length,
      cpu_model: os.cpus()[0]?.model || 'unknown',
      memory_bytes: os.totalmem(),
    },
    units: { latency: 'milliseconds' },
    executable: options.binary,
    executable_sha256: sha256File(options.binary),
    harness_sha256: sha256File(SCRIPT_PATH),
    baseline_path: options.baseline,
    baseline_sha256: sha256Bytes(baselineBytes),
    labels_sha256: sha256Bytes(labelBytes),
    manifest_sha256: sha256Bytes(manifestBytes),
    corpus_integrity: corpusIntegrity,
    batches_configured: options.batches,
    basic_query_ids: basicQueries.map(q => q.id),
    sdk_startup: null,
    index: null,
    basic_retrieval: null,
    semantic_cpu_prewarmed: null,
    comparisons: {},
    gates: {},
  };

  let bridge = null;
  let server = null;
  let fixtureState = null;

  try {
    // 1. SDK Startup (fresh_profile & prewarmed_profile)
    if (!options.skipStartup) {
      const freshRows = [];
      const prewarmedRows = [];
      for (let trial = 1; trial <= options.batches; trial += 1) {
        const profileDir = path.join(options.output, `startup-${String(trial).padStart(2, '0')}`);
        const { appRoot, env } = createProfile(profileDir, options.corpus);
        for (const group of ['fresh_profile', 'prewarmed_profile']) {
          const spawnStart = process.hrtime.bigint();
          bridge = startBridge(options.binary, options.corpus, appRoot, env);
          await bridge.ready;
          const helloMs = Number(process.hrtime.bigint() - spawnStart) / 1e6;
          const initStart = process.hrtime.bigint();
          const initReply = await bridge.request(
            'initialize',
            { projectRoot: options.corpus, deferPayloads: true },
            60000,
          );
          const initMs = Number(process.hrtime.bigint() - initStart) / 1e6;
          const kernelUsableMs = Number(process.hrtime.bigint() - spawnStart) / 1e6;
          assert.equal(initReply.type, 'state', JSON.stringify(initReply));
          const closeInfo = await shutdownBridge(bridge);
          bridge = null;

          const row = {
            trial,
            group,
            hello_ms: helloMs,
            initialize_ms: initMs,
            kernel_usable_ms: kernelUsableMs,
            close: closeInfo,
          };
          if (group === 'fresh_profile') freshRows.push(row);
          else prewarmedRows.push(row);
          process.stdout.write(
            JSON.stringify({ phase: 'sdk_startup', group, trial, kernel_usable_ms: Number(kernelUsableMs.toFixed(2)) }) + '\n',
          );
        }
      }
      const freshDist = distribution(freshRows.map(r => r.kernel_usable_ms));
      const prewarmedDist = distribution(prewarmedRows.map(r => r.kernel_usable_ms));
      report.sdk_startup = {
        fresh_profile: freshDist,
        prewarmed_profile: prewarmedDist,
        rows: [...freshRows, ...prewarmedRows],
      };
      report.comparisons.sdk_startup_fresh_profile = compareAgainstPython50Pct(
        freshDist,
        baseline.sdk_startup.fresh_profile,
      );
      report.comparisons.sdk_startup_prewarmed_profile = compareAgainstPython50Pct(
        prewarmedDist,
        baseline.sdk_startup.prewarmed_profile,
      );
      writeJson(progressPath, report);
    }

    // 2. Full Structure Index (fresh_process_missing_index & prewarmed_complete_rebuild)
    let seedProjectsDir = null;
    if (!options.skipIndex) {
      const coldRows = [];
      for (let trial = 1; trial <= options.batches; trial += 1) {
        const profileDir = path.join(options.output, `index-cold-${String(trial).padStart(2, '0')}`);
        const { appRoot, env } = createProfile(profileDir, options.corpus);
        bridge = startBridge(options.binary, options.corpus, appRoot, env);
        await bridge.ready;
        await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);
        const start = process.hrtime.bigint();
        const res = await bridge.request('indexWorkspace', { force: false }, 600000);
        const requestMs = Number(process.hrtime.bigint() - start) / 1e6;
        assert.equal(res.type, 'workspace.indexed', JSON.stringify(res));
        assert.equal(res.workspace.index_ready, true);
        const closeInfo = await shutdownBridge(bridge);
        bridge = null;

        if (!seedProjectsDir) {
          seedProjectsDir = path.join(appRoot, '.reverie/projects');
        }
        coldRows.push({
          trial,
          group: 'fresh_process_missing_index',
          request_ms: requestMs,
          result: res.result,
          context_engine: res.workspace.context_engine,
          close: closeInfo,
        });
        process.stdout.write(
          JSON.stringify({
            phase: 'index',
            group: 'fresh_process_missing_index',
            trial,
            request_ms: Number(requestMs.toFixed(2)),
            scanned: res.result?.scanned,
            indexed: res.result?.indexed,
          }) + '\n',
        );
      }

      const warmProfileDir = path.join(options.output, 'index-warm');
      const { appRoot: warmAppRoot, env: warmEnv } = createProfile(warmProfileDir, options.corpus);
      bridge = startBridge(options.binary, options.corpus, warmAppRoot, warmEnv);
      await bridge.ready;
      await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);
      const warmupRes = await bridge.request('indexWorkspace', { force: true }, 600000);
      assert.equal(warmupRes.type, 'workspace.indexed', JSON.stringify(warmupRes));
      let prevRevision = warmupRes.workspace.context_engine.revision;

      const warmRows = [];
      for (let trial = 1; trial <= options.batches; trial += 1) {
        await delay(100);
        const start = process.hrtime.bigint();
        const res = await bridge.request('indexWorkspace', { force: true }, 600000);
        const requestMs = Number(process.hrtime.bigint() - start) / 1e6;
        assert.equal(res.type, 'workspace.indexed', JSON.stringify(res));
        const rev = res.workspace.context_engine.revision;
        assert(rev > prevRevision, `Expected revision to advance on forced rebuild (${prevRevision} -> ${rev})`);
        prevRevision = rev;
        warmRows.push({
          trial,
          group: 'prewarmed_complete_rebuild',
          request_ms: requestMs,
          result: res.result,
          context_engine: res.workspace.context_engine,
        });
        process.stdout.write(
          JSON.stringify({
            phase: 'index',
            group: 'prewarmed_complete_rebuild',
            trial,
            request_ms: Number(requestMs.toFixed(2)),
            revision: rev,
            indexed: res.result?.indexed,
          }) + '\n',
        );
      }
      const warmClose = await shutdownBridge(bridge);
      bridge = null;

      const coldDist = distribution(coldRows.map(r => r.request_ms));
      const warmDist = distribution(warmRows.map(r => r.request_ms));
      report.index = {
        fresh_process_missing_index: coldDist,
        prewarmed_complete_rebuild: warmDist,
        cold_rows: coldRows,
        warm_rows: warmRows,
        warm_close: warmClose,
      };
      report.comparisons.index_fresh_process_missing_index = compareAgainstPython50Pct(
        coldDist,
        baseline.index.fresh_process_missing_index,
      );
      report.comparisons.index_prewarmed_complete_rebuild = compareAgainstPython50Pct(
        warmDist,
        baseline.index.prewarmed_complete_rebuild,
      );
      writeJson(progressPath, report);
    }

    // Prepare loopback HTTP fixture if running retrieval or semantic phases
    if (!options.skipBasicRetrieval || runSemantic) {
      ({ server, state: fixtureState } = createFixtureServer());
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));

      // Build a seed structural index once if Phase 2 was skipped
      if (!seedProjectsDir) {
        const seedDir = path.join(options.output, 'seed-structural-index');
        const { appRoot, env } = createProfile(seedDir, options.corpus);
        bridge = startBridge(options.binary, options.corpus, appRoot, env);
        await bridge.ready;
        await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);
        const res = await bridge.request('indexWorkspace', { force: false }, 600000);
        assert.equal(res.type, 'workspace.indexed', JSON.stringify(res));
        await shutdownBridge(bridge);
        bridge = null;
        seedProjectsDir = path.join(appRoot, '.reverie/projects');
      }
    }

    // 3. Basic Retrieval: 16 basic queries x N batches (fresh_process & prewarmed_process)
    if (!options.skipBasicRetrieval) {
      const serverPort = server.address().port;
      const freshBatches = [];
      for (let batchNum = 1; batchNum <= options.batches; batchNum += 1) {
        const profileDir = path.join(options.output, `basic-cold-${String(batchNum).padStart(2, '0')}`);
        const { appRoot, env } = createProfile(profileDir, options.corpus, serverPort, seedProjectsDir);
        bridge = startBridge(options.binary, options.corpus, appRoot, env);
        await bridge.ready;
        await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);
        const row = await runQueryBatch(bridge, fixtureState, basicQueries, 'fresh_process', batchNum);
        row.close = await shutdownBridge(bridge);
        bridge = null;
        freshBatches.push(row);
        process.stdout.write(
          JSON.stringify({
            phase: 'basic_retrieval',
            group: 'fresh_process',
            batch: batchNum,
            complete_query_batch_ms: Number(row.complete_query_batch_ms.toFixed(2)),
          }) + '\n',
        );
      }

      const warmDir = path.join(options.output, 'basic-warm');
      const { appRoot: warmAppRoot, env: warmEnv } = createProfile(
        warmDir,
        options.corpus,
        serverPort,
        seedProjectsDir,
      );
      bridge = startBridge(options.binary, options.corpus, warmAppRoot, warmEnv);
      await bridge.ready;
      await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);
      const warmupBatch = await runQueryBatch(bridge, fixtureState, basicQueries, 'warmup', 0);

      const prewarmedBatches = [];
      for (let batchNum = 1; batchNum <= options.batches; batchNum += 1) {
        if (options.warmWaitMs > 0) await delay(options.warmWaitMs);
        const row = await runQueryBatch(bridge, fixtureState, basicQueries, 'prewarmed_process', batchNum);
        prewarmedBatches.push(row);
        process.stdout.write(
          JSON.stringify({
            phase: 'basic_retrieval',
            group: 'prewarmed_process',
            batch: batchNum,
            complete_query_batch_ms: Number(row.complete_query_batch_ms.toFixed(2)),
          }) + '\n',
        );
      }
      const warmClose = await shutdownBridge(bridge);
      bridge = null;

      const freshQueryDist = distribution(freshBatches.map(b => b.complete_query_batch_ms));
      const freshSdkDist = distribution(freshBatches.map(b => b.complete_sdk_batch_ms));
      const warmQueryDist = distribution(prewarmedBatches.map(b => b.complete_query_batch_ms));
      const warmSdkDist = distribution(prewarmedBatches.map(b => b.complete_sdk_batch_ms));

      const perQueryDist = batches =>
        Object.fromEntries(
          basicQueries.map(q => [
            q.id,
            distribution(
              batches.map(b => b.queries.find(item => item.query_id === q.id).query_dispatch_to_complete_return_ms),
            ),
          ]),
        );

      report.basic_retrieval = {
        queries_per_batch: basicQueries.length,
        batches_per_state: options.batches,
        observations: basicQueries.length * options.batches * 2,
        warm_inter_batch_wait_ms: options.warmWaitMs,
        groups: {
          fresh_process: {
            complete_query_batch: freshQueryDist,
            complete_sdk_batch: freshSdkDist,
            per_query: perQueryDist(freshBatches),
          },
          prewarmed_process: {
            complete_query_batch: warmQueryDist,
            complete_sdk_batch: warmSdkDist,
            per_query: perQueryDist(prewarmedBatches),
          },
        },
        warmup: warmupBatch,
        warm_close: warmClose,
      };
      report.comparisons.basic_retrieval_fresh_process = compareAgainstPython50Pct(
        freshQueryDist,
        baseline.basic_retrieval.groups.fresh_process.complete_query_batch,
      );
      report.comparisons.basic_retrieval_prewarmed_process = compareAgainstPython50Pct(
        warmQueryDist,
        baseline.basic_retrieval.groups.prewarmed_process.complete_query_batch,
      );
      writeJson(progressPath, report);
    }

    // 4. Optional Semantic CPU N=16 Prewarmed p95 <= 2000ms
    if (runSemantic) {
      const serverPort = server.address().port;
      const semDir = path.join(options.output, 'semantic-cpu-warm');
      const { appRoot, env } = createProfile(semDir, options.corpus, serverPort, seedProjectsDir);
      bridge = startBridge(options.binary, options.corpus, appRoot, env);
      await bridge.ready;
      await bridge.request('initialize', { projectRoot: options.corpus, deferPayloads: true }, 60000);

      const installed = await bridge.request(
        'installSemanticResources',
        {
          directory: options.semanticDir,
          manifestSha256: semanticSha,
          device: 'cpu',
          threads: options.semanticThreads,
          operationId: 'p12-install-semantic',
        },
        300000,
      );
      assert.equal(installed.type, 'context.resources', JSON.stringify(installed));
      assert.equal(installed.activated, true);

      const semIndexStart = process.hrtime.bigint();
      const semIndexed = await bridge.request(
        'indexSemanticWorkspace',
        { operationId: 'p12-index-semantic' },
        3600000,
      );
      const semanticIndexMs = Number(process.hrtime.bigint() - semIndexStart) / 1e6;
      assert.equal(semIndexed.type, 'context.semantic-indexed', JSON.stringify(semIndexed));

      const warmed = await bridge.request('warmSemanticResources', {}, 300000);
      assert.equal(warmed.type, 'context.resources', JSON.stringify(warmed));

      const warmupBatch = await runQueryBatch(bridge, fixtureState, basicQueries, 'semantic_warmup', 0);

      const measuredBatches = [];
      for (let b = 1; b <= options.semanticBatches; b += 1) {
        const row = await runQueryBatch(bridge, fixtureState, basicQueries, 'semantic_cpu_prewarmed', b);
        measuredBatches.push(row);
        process.stdout.write(
          JSON.stringify({
            phase: 'semantic_cpu_prewarmed',
            batch: b,
            complete_query_batch_ms: Number(row.complete_query_batch_ms.toFixed(2)),
          }) + '\n',
        );
      }
      const semClose = await shutdownBridge(bridge);
      bridge = null;

      const singleQueryLatencies = measuredBatches.flatMap(b =>
        b.queries.map(q => q.query_dispatch_to_complete_return_ms),
      );
      const first16Latencies = measuredBatches[0].queries.map(q => q.query_dispatch_to_complete_return_ms);
      const n16Dist = distribution(first16Latencies);
      const allDist = distribution(singleQueryLatencies);

      report.semantic_cpu_prewarmed = {
        bundle_dir: options.semanticDir,
        manifest_sha256: semanticSha,
        device: 'cpu',
        threads: options.semanticThreads,
        semantic_index_ms: semanticIndexMs,
        semantic_index: semIndexed.context_engine.semantic_index,
        batches: options.semanticBatches,
        n16_single_query: n16Dist,
        all_single_queries: allDist,
        warmup: warmupBatch,
        measured_batches: measuredBatches,
        close: semClose,
      };
      report.comparisons.semantic_cpu_n16_prewarmed = {
        n: n16Dist.n,
        rust_median_ms: n16Dist.median,
        rust_p95_ms: n16Dist.p95,
        threshold_p95_ms: SEMANTIC_CPU_P95_THRESHOLD_MS,
        passed: n16Dist.p95 !== null && n16Dist.p95 <= SEMANTIC_CPU_P95_THRESHOLD_MS,
      };
      writeJson(progressPath, report);
    }

    const comparisonEntries = Object.entries(report.comparisons);
    report.gates = {
      python_50pct_ratio_threshold: PYTHON_RATIO_THRESHOLD,
      semantic_cpu_n16_p95_threshold_ms: SEMANTIC_CPU_P95_THRESHOLD_MS,
      all_executed_gates_passed: comparisonEntries.length > 0 && comparisonEntries.every(([, c]) => c.passed),
      per_gate: Object.fromEntries(comparisonEntries.map(([k, v]) => [k, v.passed])),
    };
    report.passed = report.gates.all_executed_gates_passed;
    report.finished_at = new Date().toISOString();
    writeJson(reportPath, report);

    process.stdout.write(
      JSON.stringify({
        formal: report.formal,
        passed: report.passed,
        gates: report.gates.per_gate,
        report: reportPath,
      }) + '\n',
    );
  } catch (error) {
    report.error = String(error?.stack || error);
    report.finished_at = new Date().toISOString();
    writeJson(reportPath, report);
    throw error;
  } finally {
    if (bridge && bridge.child.exitCode === null) {
      bridge.child.stdin.end();
      await bridge.closed.catch(() => {});
    }
    if (server) {
      server.closeAllConnections();
      await new Promise(resolve => server.close(resolve));
    }
  }
}

main().catch(error => {
  process.stderr.write(`${error?.stack || error}\n`);
  process.exit(1);
});
