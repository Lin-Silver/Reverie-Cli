import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument || !outputArgument) throw Error('Usage: rust-context-git-history-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(exeArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app'), database = path.join(root, 'cli.sqlite3');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const marker = `HISTORY_${crypto.randomUUID().replaceAll('-', '')}`;
const secret = `SYNTHETIC_CONTEXT_SECRET_${crypto.randomUUID().replaceAll('-', '')}`;
const bodies = ['pub fn renderer() {\n    println!("Vulkan 中文😀");\n}\n', 'pub fn renderer() {\n    println!("Direct3D 中文😀");\n}\n'];
const checks = [], commands = [], requests = [], readbacks = [], exits = [];
let bridge, server, data, stage, providerFailure;
function run(program, args, cwd = root) {
  const result = spawnSync(program, args, {cwd, windowsHide: true, encoding: 'utf8', timeout: 60000});
  commands.push({program, args, cwd, exit_code: result.status, stdout: result.stdout, stderr: result.stderr});
  assert.ifError(result.error); assert.equal(result.status, 0, result.stderr);
  return result.stdout.trim();
}
function git(...args) {
  return run('git', ['--no-pager', '-C', project, '-c', 'user.name=Context History Fixture', '-c', 'user.email=fixture@localhost', '-c', 'commit.gpgsign=false', ...args]);
}
function cliLookup(includeHistory) {
  const request = {query_type: 'task', query: 'renderer', max_tokens: 12000, include_memory: false};
  if (includeHistory !== undefined) request.include_history = includeHistory;
  const text = run(executable, ['--context-engine', 'lookup', database, JSON.stringify(request)]);
  assert(Math.floor(Array.from(text).length / 4) <= 12000);
  return JSON.parse(text);
}
function verify(details, original, enabled) {
  assert(details.git_history && typeof details.git_history === 'object', 'Actual product is missing the declared Git-history lane');
  assert.equal(details.git_history.status, enabled ? 'ready' : 'not_requested');
  assert.equal(details.components.history, enabled);
  assert(!JSON.stringify(details).includes(secret), 'Credential-like commit metadata leaked');
  if (enabled) {
    const commit = details.history.find(item => item.commit_id === original);
    assert(commit); assert.equal(commit.source, 'git_history');
    assert.equal(commit.message, `renderer ${marker} 中文😀`);
    assert.equal(commit.message_sha256, hash(commit.message));
    assert.equal(commit.rendered_message_sha256, hash(commit.message));
    assert(commit.files_changed.includes('renderer.rs'));
    assert.equal(commit.content_hash, undefined, 'Git metadata must not impersonate current file evidence');
    assert.match(details.git_history.head, /^[a-f0-9]{40}$|^[a-f0-9]{64}$/);
  } else {
    assert.deepEqual(details.history, []);
    assert(!JSON.stringify(details).includes(marker));
  }
}
async function open() {
  bridge = startBridge(executable, project, app, {NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const initialized = await bridge.request('initialize', {projectRoot: project});
  assert.equal(initialized.type, 'state'); data = initialized.state.workspace.project_data_dir;
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
}
async function close() {
  await bridge.request('shutdown'); const exit = await bridge.closed; exits.push(exit);
  assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
  fs.writeFileSync(path.join(root, `sdk-events-${exits.length}.json`), JSON.stringify(bridge.events, null, 2));
  bridge = undefined;
}
try {
  git('init', '--quiet');
  fs.writeFileSync(path.join(project, 'renderer.rs'), bodies[0]);
  git('add', '--', 'renderer.rs'); git('commit', '--quiet', '-m', `renderer ${marker} 中文😀`);
  const original = git('rev-parse', 'HEAD');
  run(executable, ['--context-engine', 'index', project, database]);
  const first = cliLookup(undefined); verify(first, original, true);
  assert.equal(first.git_history.head, original);
  verify(cliLookup(false), original, false);
  const db = new DatabaseSync(path.toNamespacedPath(database), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const file = db.prepare('SELECT path,content_hash,body FROM files WHERE path=?').get('renderer.rs');
    assert.equal(file.content_hash, hash(bodies[0])); assert.equal(file.body, bodies[0]); readbacks.push({file});
  } finally {db.close();}
  checks.push('Native CLI default/false history contract, independent current-file SQLite body/hash and distinct commit identity');
  fs.writeFileSync(path.join(project, 'renderer.rs'), bodies[1]);
  git('add', '--', 'renderer.rs'); git('commit', '--quiet', '-m', `renderer token='${secret}'`);
  const current = git('rev-parse', 'HEAD');
  run(executable, ['--context-engine', 'index', project, database]);
  const updated = cliLookup(true); verify(updated, original, true);
  assert.equal(updated.git_history.head, current);
  const redacted = updated.history.find(item => item.commit_id === current);
  assert(redacted); assert.equal(redacted.message_status, 'redacted');
  assert.notEqual(redacted.message_sha256, redacted.rendered_message_sha256);
  checks.push('Second native CLI observes new Git HEAD and current source while preserving redacted original/rendered message digests');
  server = http.createServer(async (request, response) => {
    try {
      let text = ''; for await (const bytes of request) text += bytes;
      const body = JSON.parse(text); requests.push(body);
      let message;
      if (body.messages.at(-1).role === 'tool') {
        stage.actual = body.messages.at(-1).content;
        message = {role: 'assistant', content: 'Verified the source-bound Git history.'};
      } else {
        const arguments_ = {query_type: 'task', query: 'renderer', include_memory: false, max_tokens: 3000};
        if (stage.includeHistory !== undefined) arguments_.include_history = stage.includeHistory;
        message = {role: 'assistant', content: null, tool_calls: [{id: crypto.randomUUID(), type: 'function', function: {
          name: stage.alias, arguments: JSON.stringify(arguments_),
        }}]};
      }
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
    } catch (error) {providerFailure = error; response.destroy(error);}
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
    stream_responses: false, api_max_retries: 0,
    models: [{model: 'git-history-fixture', profile_id: 'git-history-fixture', provider: 'openai-chat',
      base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'LOCAL_HISTORY_FIXTURE'}],
    active_model_source: 'standard', active_model_index: 0,
    security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
  await open();
  const cases = [['codebase-retrieval', undefined], ['codebase-retrieval', false], ['codebase_retrieval', true], ['codebase_retrieval', false]];
  for (const [index, [alias, includeHistory]] of cases.entries()) {
    if (index === 2) {await close(); await open();}
    stage = {alias, includeHistory};
    const session = (await bridge.request('createSession', {name: 'Read-only Git context'})).session;
    const reply = await bridge.request('runPrompt', {sessionId: session.id, runId: crypto.randomUUID(), prompt: 'Inspect renderer source and its history contract.', stream: false}, 60000);
    assert.ifError(providerFailure); assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true);
    const sessionDb = new DatabaseSync(path.toNamespacedPath(path.join(data, 'conversations.sqlite3')), {readOnly: true});
    try {
      const messages = sessionDb.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(session.id).map(row => JSON.parse(row.payload));
      const persisted = messages.findLast(item => item.role === 'tool'); assert(persisted);
      const result = JSON.parse(persisted.content), details = JSON.parse(result.output);
      assert.equal(result.success, true); verify(details, original, includeHistory !== false);
      const model = result.data.model_context;
      assert.equal(model.content, stage.actual);
      assert.equal(model.characters, Array.from(stage.actual).length);
      assert.equal(model.estimated_tokens, Math.floor(model.characters / 4)); assert(model.estimated_tokens <= 3000);
      assert.equal(stage.actual.includes(marker), includeHistory !== false);
      assert(!stage.actual.includes(secret)); assert(stage.actual.includes(bodies[1].trimEnd()));
      assert(stage.actual.includes(hash(bodies[1])));
      readbacks.push({alias, include_history: includeHistory ?? 'default', session: session.id, original: persisted, model});
    } finally {sessionDb.close();}
    checks.push(`${alias} include_history=${includeHistory ?? 'default'}: actual model text, source body/hash, commit lane and durable independent readback`);
  }
  await close();
  assert.equal(git('status', '--porcelain'), '', 'Context history changed the fixture repository');
  assert(!JSON.stringify(requests).includes(secret));
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({schema: 'reverie.git-history-process.v1', passed: true,
    finished_at: new Date().toISOString(), executable, executable_sha256: hash(fs.readFileSync(executable)),
    script_sha256: hash(fs.readFileSync(new URL(import.meta.url))), checks, requests: requests.length, exits,
    input: {project, first_commit: original, current_commit: current, source_sha256: bodies.map(hash)},
    scope: 'Windows actual CLI/JSONL Agent/Git/Provider/SQLite/restart slice. Not whole Context acceptance, formal quality/performance or other platforms.'}, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, provider_error: providerFailure?.stack,
    executable, executable_sha256: hash(fs.readFileSync(executable)), script_sha256: hash(fs.readFileSync(new URL(import.meta.url))), checks, exits}, null, 2));
  throw error;
} finally {
  fs.writeFileSync(path.join(root, 'commands.json'), JSON.stringify(commands, null, 2));
  fs.writeFileSync(path.join(root, 'requests.json'), JSON.stringify(requests, null, 2));
  fs.writeFileSync(path.join(root, 'readbacks.json'), JSON.stringify(readbacks, null, 2));
  if (bridge) {
    fs.writeFileSync(path.join(root, 'sdk-events-failure.json'), JSON.stringify(bridge.events, null, 2));
    if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  }
  if (server?.listening) {server.closeAllConnections(); await new Promise(resolve => server.close(resolve));}
}
