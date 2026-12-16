import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/storage-collision-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const executableHash = digest(fs.readFileSync(executable));
const identity = project => crypto.createHash('sha1').update(project.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase()).digest('hex').slice(0, 16);
const oldName = project => project.replace(/[<>:"/\\|?*\x00-\x1f]/g, '_').replace(/_+/g, '_').replace(/\s+/g, ' ').replace(/^[ ._]+|[ ._]+$/g, '').slice(0, 120);
const normalize = project => path.normalize(project.replace(/^\\\\\?\\/, '')).toLowerCase();
const checks = [], traffic = [], clients = new Set(), receipts = [];
const a = path.join(root, 'collision/a/b'), b = path.join(root, 'collision/a_b');
for (const [project, text] of [[a, 'OWNER_A 中文 😀'], [b, 'OWNER_B 独立数据']]) {
  fs.mkdirSync(project, {recursive: true});
  fs.writeFileSync(path.join(project, 'identity.txt'), text);
}
assert.equal(oldName(a), oldName(b));
let phase, serverFailure;
const server = http.createServer(async (request, response) => {
  try {
    assert(phase, 'Every HTTP request needs a named assertion phase');
    let raw = ''; for await (const bytes of request) raw += bytes;
    const body = JSON.parse(raw);
    assert.equal(body.model, 'collision-fixture');
    assert.equal(request.url, '/v1/chat/completions');
    const tool = body.messages.findLast(message => message.role === 'tool' && message.tool_call_id === phase.name);
    if (tool) assert(tool.content.includes(phase.text), 'File read must come from the selected execution root');
    if (phase.absent) assert(!raw.includes(phase.absent), 'The other project transcript leaked into this request');
    const message = phase.text && !tool
      ? {role: 'assistant', content: null, tool_calls: [{id: phase.name, type: 'function', function: {name: 'file_ops', arguments: JSON.stringify({operation: 'read', path: 'identity.txt'})}}]}
      : {role: 'assistant', content: `completed ${phase.name}`};
    traffic.push({phase: phase.name, body});
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const baseUrl = `http://127.0.0.1:${server.address().port}/v1`;
function configuration(app, autoIndex = false) {
  fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({
    active_model_source: 'standard', active_model_index: 0, mode: 'reverie',
    models: [{model: 'collision-fixture', profile_id: 'storage-owner-model', provider: 'openai-chat', base_url: baseUrl, api_key: 'local-fixture-only'}],
    auto_index: autoIndex, stream_responses: false, api_max_retries: 0,
    security: {permission_level: 'full_control', permission_mode: 'full_access'},
  }));
}
function sidecar(storage, project) {
  fs.mkdirSync(storage, {recursive: true});
  const bytes = Buffer.from(JSON.stringify({schema: 'reverie.project_storage.v4', project_path: project,
    project_data_name: path.basename(storage), unknown: {preserve: '原文 😀'}}, null, 2) + '\r\n');
  fs.writeFileSync(path.join(storage, 'project_metadata.json'), bytes);
  return bytes;
}
function legacy(storage, project, id, content) {
  fs.mkdirSync(path.join(storage, 'sessions'), {recursive: true});
  const bytes = Buffer.from(JSON.stringify({id, name: id, created_at: '2025-01-01T01:02:03', updated_at: '2025-02-03T04:05:06',
    metadata: {workspace_id: identity(project), workspace_path: project}, messages: [{role: 'user', content, private: {keep: true}}]}, null, 2) + '\r\n');
  fs.writeFileSync(path.join(storage, 'sessions', id + '.json'), bytes);
  return bytes;
}
async function open(project, app) {
  const bridge = startBridge(executable, project, app, {NO_PROXY: '127.0.0.1,localhost'});
  clients.add(bridge); await bridge.ready;
  const state = (await request(bridge, 'initialize', {projectRoot: project}, 'state')).state;
  const data = state.workspace.project_data_dir;
  receipts.push({project, app, data});
  return {bridge, data};
}
async function request(bridge, action, payload = {}, type) {
  const reply = await bridge.request(action, payload, 60000);
  if (serverFailure) throw serverFailure;
  assert.equal(reply.type, type || reply.type);
  assert.notEqual(reply.type, 'error', JSON.stringify(reply));
  return reply;
}
async function close(client) {
  if (client.bridge.child.exitCode !== null) return;
  await request(client.bridge, 'shutdown', {}, 'shutdown');
  assert.equal((await client.bridge.closed).code, 0);
}
function database(storage, edit) {
  const db = new DatabaseSync(path.toNamespacedPath(path.join(storage, 'conversations.sqlite3')), {readOnly: !edit});
  try {return edit ? edit(db) : db.prepare('SELECT id,metadata,revision FROM conversations ORDER BY id').all().map(row => ({...row, metadata: JSON.parse(row.metadata)}));}
  finally {db.close();}
}
function messages(storage) {
  const db = new DatabaseSync(path.toNamespacedPath(path.join(storage, 'conversations.sqlite3')), {readOnly: true});
  try {return db.prepare('SELECT session_id,sequence,id,payload,digest FROM messages ORDER BY session_id,sequence').all().map(row => ({...row}));}
  finally {db.close();}
}
async function run(client, sessionId, name, options = {}) {
  phase = {name, ...options};
  const before = traffic.length;
  const reply = await request(client.bridge, 'runPrompt', {sessionId, runId: name, prompt: name,
    stream: false, noIndex: !options.executionRoot, ...(options.executionRoot ? {executionRoot: options.executionRoot} : {})}, 'prompt.result');
  assert.equal(reply.result.success, true, JSON.stringify(reply));
  assert.equal(reply.result.state, 'completed');
  assert.equal(traffic.length - before, options.text ? 2 : 1);
}
async function denied(project, app, expected) {
  const bridge = startBridge(executable, project, app);
  clients.add(bridge);
  await assert.rejects(bridge.ready, expected);
  const outcome = await bridge.closed;
  assert.notEqual(outcome.code, 0);
  return outcome.stderr;
}
let failure;
try {
  const app = path.join(root, 'application'); configuration(app);
  const oldStorage = path.join(app, '.reverie/projects', oldName(a));
  const originalSidecar = sidecar(oldStorage, a);
  const originalText = 'LEGACY_A 原始\r\n正文 😀';
  const originalLegacy = legacy(oldStorage, a, 'legacy-owner', originalText);
  let first = await open(a, app), second = await open(b, app);
  assert.equal(normalize(first.data), normalize(oldStorage)); assert.notEqual(normalize(first.data), normalize(second.data));
  assert(path.basename(second.data).endsWith('--' + identity(b)));
  assert(path.basename(second.data).length <= 120);
  assert.deepEqual((await request(second.bridge, 'listSessions')).sessions.items, []);
  assert(messages(first.data).some(row => JSON.parse(row.payload).content === originalText));
  const secondId = (await request(second.bridge, 'createSession', {name: 'separate owner'}, 'session.created')).session.id;
  await run(second, secondId, 'PROJECT_B_ONLY', {absent: 'LEGACY_A'});
  await close(first); await close(second);
  const secondStorage = second.data;
  for (const [storage, mode] of [[first.data, 'writer'], [second.data, 'reverie']]) {
    fs.writeFileSync(path.join(storage, 'config.json'), JSON.stringify({use_workspace_config: true, mode}));
  }
  first = await open(a, app); second = await open(b, app);
  assert.equal(second.data, secondStorage);
  assert.equal((await request(first.bridge, 'getWorkspaceConfig')).workspace.mode, 'writer');
  assert.equal((await request(second.bridge, 'getWorkspaceConfig')).workspace.mode, 'reverie');
  await close(first); await close(second);
  for (const storage of [first.data, second.data]) {
    fs.writeFileSync(path.join(storage, 'config.json'), JSON.stringify({use_workspace_config: false}));
    database(storage, db => db.exec("UPDATE conversations SET metadata=json_remove(metadata,'$.runtime_config')"));
  }
  const beforeRows = [database(first.data), database(second.data)], beforeMessages = [messages(first.data), messages(second.data)];
  assert(beforeRows.flat().every(row => !Object.hasOwn(row.metadata, 'runtime_config')));
  first = await open(a, app);
  await request(first.bridge, 'selectModel', {source: 'modelscope', modelId: 'Qwen/Qwen3.8-27B'}, 'model.selected');
  const afterRows = [database(first.data), database(second.data)];
  afterRows.forEach((rows, index) => rows.forEach(row => {
    assert.equal(row.metadata.runtime_config.model_ref.model, 'collision-fixture');
    assert.equal(row.revision, beforeRows[index].find(original => original.id === row.id).revision + 1);
  }));
  assert.deepEqual([messages(first.data), messages(second.data)], beforeMessages);
  await run(first, 'legacy-owner', 'PROJECT_A_AFTER_FREEZE', {absent: 'PROJECT_B_ONLY'});
  second = await open(b, app);
  await run(second, secondId, 'PROJECT_B_AFTER_FREEZE', {absent: 'LEGACY_A'});
  await close(first); await close(second);
  assert.deepEqual(fs.readFileSync(path.join(oldStorage, 'project_metadata.json')), originalSidecar);
  assert.deepEqual(fs.readFileSync(path.join(oldStorage, 'sessions/legacy-owner.json')), originalLegacy);
  checks.push('Legacy import and original bytes; isolated messages and workspace configs; restart; global provider freeze and actual HTTP routing');

  const concurrentApp = path.join(root, 'concurrent-app');
  const pair = await Promise.all([open(a, concurrentApp), open(b, concurrentApp)]);
  assert.notEqual(pair[0].data, pair[1].data);
  for (const client of pair) await close(client);
  const again = await Promise.all([open(a, concurrentApp), open(b, concurrentApp)]);
  assert.deepEqual(again.map(client => client.data), pair.map(client => client.data));
  for (const client of again) await close(client);
  const sameApp = path.join(root, 'same-owner-app');
  const same = await Promise.all([open(a, sameApp), open(a, sameApp)]);
  assert.equal(same[0].data, same[1].data);
  for (const client of same) await close(client);
  checks.push('Different-process first claims isolate colliding owners; same-owner concurrency is idempotent');

  const executionApp = path.join(root, 'execution-app'); configuration(executionApp, true);
  const home = path.join(root, 'execution-controller'); fs.mkdirSync(home);
  const controller = await open(home, executionApp);
  for (const [index, project, text] of [[0, a, 'OWNER_A 中文 😀'], [1, b, 'OWNER_B 独立数据']]) {
    const session = (await request(controller.bridge, 'createSession', {name: 'execution-' + index}, 'session.created')).session.id;
    await run(controller, session, 'execution-' + index, {executionRoot: project, text});
  }
  await close(controller);
  const executions = path.join(controller.data, 'executions');
  const indexes = fs.readdirSync(executions, {withFileTypes: true}).filter(item => item.isDirectory()).map(item => path.join(executions, item.name, 'context/rust-3.0.sqlite3'));
  assert.equal(indexes.length, 2);
  const indexedOwners = [];
  for (const file of indexes) {
    const db = new DatabaseSync(path.toNamespacedPath(file), {readOnly: true});
    try {
      const state = db.prepare('SELECT root FROM state WHERE id=1').get();
      indexedOwners.push(normalize(state.root));
      const bodies = db.prepare("SELECT body FROM files WHERE path='identity.txt'").all();
      assert.equal(bodies.length, 1);
      assert.equal(bodies[0].body, normalize(state.root) === normalize(a) ? 'OWNER_A 中文 😀' : 'OWNER_B 独立数据');
    } finally {db.close();}
  }
  assert.deepEqual(indexedOwners.sort(), [normalize(a), normalize(b)].sort());
  checks.push('One real kernel uses separate execution indexes and reads each selected root; SQLite indexed roots and content match');

  const prefix = path.join(root, 'long'.repeat(40)), longA = path.join(prefix, 'first'), longB = path.join(prefix, 'second');
  fs.mkdirSync(longA, {recursive: true}); fs.mkdirSync(longB, {recursive: true});
  assert.equal(oldName(longA), oldName(longB)); assert.equal(oldName(longA).length, 120);
  const longApp = path.join(root, 'long-app');
  const longFirst = await open(longA, longApp), longSecond = await open(longB, longApp);
  assert.notEqual(longFirst.data, longSecond.data); assert(path.basename(longSecond.data).length <= 120);
  await close(longFirst); await close(longSecond);
  checks.push('Real startup separates project names truncated at 120 characters');

  if (process.platform === 'win32') {
    const boundaryRoot = fs.mkdtempSync(path.resolve('.runtime/storage-boundary-'));
    for (const boundary of ['.', ' ']) {
      const padding = 'p'.repeat(118 - oldName(boundaryRoot).length);
      const project = path.join(boundaryRoot, padding + boundary + 'suffix');
      fs.mkdirSync(project, {recursive: true});
      assert.equal(oldName(project).length, 120); assert(oldName(project).endsWith(boundary));
      const app = path.join(boundaryRoot, boundary === '.' ? 'dot-app' : 'space-app');
      const first = await open(project, app); await close(first);
      const sidecarPath = path.join(first.data, 'project_metadata.json'), original = fs.readFileSync(sidecarPath);
      const reopened = await open(project, app); assert.equal(reopened.data, first.data); await close(reopened);
      assert.deepEqual(fs.readFileSync(sidecarPath), original);
      const other = path.join(boundaryRoot, padding + boundary + 'other'); fs.mkdirSync(other);
      assert.equal(oldName(other), oldName(project));
      const foreign = await open(other, app); assert.notEqual(foreign.data, first.data); await close(foreign);
      assert.deepEqual(fs.readFileSync(sidecarPath), original);
    }
    checks.push('Windows truncated dot/space aliases reopen across processes without sidecar rewrites or cross-owner reuse');
  }

  for (const mixed of [false, true]) {
    const badApp = path.join(root, mixed ? 'mixed-app' : 'unknown-app');
    const storage = path.join(badApp, '.reverie/projects', oldName(a));
    fs.mkdirSync(storage, {recursive: true}); fs.writeFileSync(path.join(storage, 'unknown.txt'), 'retain unknown owner');
    const raw = mixed ? sidecar(storage, a) : null;
    if (mixed) legacy(storage, b, 'foreign', 'must not import');
    const stderr = await denied(a, badApp, mixed ? /conflicting owner/i : /owner is unknown/i);
    assert(stderr.replaceAll('\\', '/').toLowerCase().includes(storage.replaceAll('\\', '/').toLowerCase()));
    assert(!fs.existsSync(path.join(storage, 'conversations.sqlite3')));
    assert(!fs.existsSync(path.join(storage, 'backups')));
    assert.equal(fs.readFileSync(path.join(storage, 'unknown.txt'), 'utf8'), 'retain unknown owner');
    if (raw) assert.deepEqual(fs.readFileSync(path.join(storage, 'project_metadata.json')), raw);
    const home = fs.mkdtempSync(path.resolve('.runtime/storage-switch-' + mixed + '-'));
    assert.notEqual(oldName(home), oldName(a), 'The valid switch control must not share unknown storage');
    const valid = await open(home, badApp);
    const session = (await request(valid.bridge, 'createSession', {name: 'retain current workspace'}, 'session.created')).session;
    const reply = await valid.bridge.request('initialize', {projectRoot: b});
    assert.equal(reply.type, 'error');
    const current = (await request(valid.bridge, 'getState', {}, 'state')).state;
    assert.equal(normalize(current.workspace.project_root), normalize(home));
    assert.equal(current.workspace.project_data_dir, valid.data);
    assert.equal((await request(valid.bridge, 'getSession', {sessionId: session.id}, 'session')).session.name, session.name);
    assert(!fs.existsSync(path.join(storage, 'conversations.sqlite3')));
    assert(!fs.existsSync(path.join(storage, 'backups')));
    await close(valid);
  }
  checks.push('Unknown and mixed owners fail before import or backup; failed switches preserve the active root, storage and conversation');

  const stableApp = path.join(root, 'stable-app');
  const stableFirst = await open(a, stableApp), stableSecond = await open(b, stableApp);
  const stableData = stableSecond.data;
  await close(stableFirst); await close(stableSecond);
  fs.renameSync(stableFirst.data, path.join(root, 'retained-stable-legacy'));
  const stableAgain = await open(b, stableApp);
  assert.equal(stableAgain.data, stableData);
  assert(!fs.existsSync(stableFirst.data));
  await close(stableAgain);
  checks.push('A digest allocation remains stable after its original legacy collision is moved aside');

  for (const damaged of [false, true]) {
    const badApp = path.join(root, damaged ? 'damaged-digest-app' : 'foreign-digest-app');
    const parent = path.join(badApp, '.reverie/projects');
    sidecar(path.join(parent, oldName(a)), a);
    const storage = path.join(parent, oldName(b).slice(0, 102) + '--' + identity(b));
    const original = damaged ? Buffer.from('{damaged metadata') : sidecar(storage, a);
    fs.mkdirSync(storage, {recursive: true});
    fs.writeFileSync(path.join(storage, 'project_metadata.json'), original);
    const entries = fs.readdirSync(parent).filter(name => name !== '.project-storage.lock').sort();
    await denied(b, badApp, /cannot be resolved/i);
    assert.deepEqual(fs.readFileSync(path.join(storage, 'project_metadata.json')), original);
    assert.deepEqual(fs.readdirSync(parent).filter(name => name !== '.project-storage.lock').sort(), entries);
    assert(!fs.existsSync(path.join(storage, 'conversations.sqlite3')));
  }
  checks.push('Foreign or damaged digest allocations are refused without overwrites or alternate-directory fallback');
} catch (error) {failure = error;}
finally {
  for (const bridge of clients) {
    if (bridge.child.exitCode === null) {
      try {await bridge.request('shutdown', {}, 5000); await bridge.closed;}
      catch {bridge.child.kill(); await bridge.closed;}
    }
  }
  await new Promise(resolve => server.close(resolve));
  fs.writeFileSync(path.join(root, 'traffic.json'), JSON.stringify(traffic, null, 2));
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({executable, executableHash, root, checks,
    passed: !failure, receipts, httpRequests: traffic.length, failure: failure?.stack}, null, 2));
}
if (failure) throw failure;
console.log(JSON.stringify({passed: true, checks: checks.length, httpRequests: traffic.length, report: path.join(root, 'report.json')}, null, 2));
