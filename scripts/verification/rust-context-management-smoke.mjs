import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
const output = path.resolve(process.argv[3] || '.runtime/rust-3.0/context-management-smoke');
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, '上下文 工作区😀');
const app = path.join(root, 'application');
fs.mkdirSync(project, {recursive: true});
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(project, 'read.txt'), '完整工具结果😀');
fs.writeFileSync(path.join(project, 'gdd.md'), '# 星河😀\nGenre: adventure\nEngine: fixture\n');
fs.writeFileSync(path.join(project, 'tasks.json'), JSON.stringify({tasks: [{state: 'COMPLETED'}, {state: 'IN_PROGRESS'}]}));
fs.writeFileSync(path.join(project, 'assets.json'), JSON.stringify({assets: [{type: 'sprite'}, {type: 'audio'}]}));
const checks = [];
const requests = [];
let bridge;
let dbPath;
let phase;
let failure;
process.env.NO_PROXY = [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',');
const digest = value => crypto.createHash('sha256').update(value).digest('hex');
function finish(response, message) {
  response.writeHead(200, {'content-type': 'application/json'});
  response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls?.length ? 'tool_calls' : 'stop'}]}));
}
function call(id, name, args) {
  return {id, type: 'function', function: {name, arguments: JSON.stringify(args)}};
}
const server = http.createServer(async (request, response) => {
  try {
    let bytes = '';
    for await (const chunk of request) bytes += chunk;
    const body = JSON.parse(bytes);
    assert.equal(request.url, '/v1/chat/completions');
    assert.equal(body.model, 'context-fixture');
    assert.equal(request.headers.authorization, 'Bearer CONTEXT_FIXTURE_SECRET');
    assert(!bytes.includes('CONTEXT_FIXTURE_SECRET'));
    assert(phase, 'Every model request belongs to an explicit phase');
    const summary = !body.tools?.length;
    requests.push({phase: phase.name, summary, messages: body.messages.length, sha256: digest(bytes)});
    if (summary) {
      assert.equal(body.messages.length, 2);
      finish(response, {role: 'assistant', content: 'Summary:\n\n1. **Primary Request and Intent:**\n- Preserve original messages and continue the current requested task.\n\n9. **Immediate Next Step and Resume Instructions:**\n- Finish the verified context operation and report the actual result.'});
      return;
    }
    assert(body.messages.every(message => message.segment_boundary === undefined && message.native_context === undefined && message.context_replay === undefined));
    assert.equal(body.tools.filter(tool => tool.function.name === 'context_management').length, 1);
    if (phase.inspect) phase.inspect(body.messages);
    const currentCalls = body.messages.filter(message => message.role === 'assistant').flatMap(message => message.tool_calls || []);
    if (phase.tool && !currentCalls.some(item => item.id === `${phase.name}-context`)) {
      finish(response, {role: 'assistant', content: null, tool_calls: [
        call(`${phase.name}-context`, phase.tool, phase.args),
        call(`${phase.name}-read`, 'read_file', {path: 'read.txt'}),
      ]});
      return;
    }
    const resultPrefix = `Context management result for tool call ${phase.name}-context: `;
    const applied = body.messages.findLast(message => message.role === 'system' && message.content?.startsWith(resultPrefix));
    if (phase.tool && !applied) {
      finish(response, {role: 'assistant', content: 'Waiting for the actual context operation outcome.'});
      return;
    }
    if (phase.tool) {
      phase.applied = JSON.parse(applied.content.slice(resultPrefix.length));
      assert.equal(phase.applied.success ?? phase.applied.changed, true, JSON.stringify(applied));
      assert.equal(applied.context_management_result, undefined, 'Internal report metadata is not a Provider field');
    }
    finish(response, {role: 'assistant', content: 'Context operation verified in the actual native request.'});
  } catch (error) { failure = error; response.destroy(error); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  models: [{model: 'context-fixture', profile_id: 'context-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'CONTEXT_FIXTURE_SECRET'}],
  active_model_source: 'standard', active_model_index: 0, stream_responses: false,
  api_max_retries: 0, max_context_tokens: 500000,
  security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
async function request(action, payload = {}, expected) {
  const result = await bridge.request(action, {projectRoot: project, ...payload}, 30000);
  if (failure) throw failure;
  if (expected) assert.equal(result.type, expected, JSON.stringify(result));
  assert(!JSON.stringify(result).includes('CONTEXT_FIXTURE_SECRET'));
  return result;
}
async function start() {
  bridge = startBridge(executable, project, app);
  await bridge.ready;
  const initialized = await request('initialize', {}, 'state');
  dbPath = path.join(initialized.state.workspace.project_data_dir, 'conversations.sqlite3');
}
async function stop() {
  if (bridge?.child.exitCode === null) await request('shutdown', {}, 'shutdown');
  if (bridge) assert.equal((await bridge.closed).code, 0);
}
function raw(id) {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    return db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => ({...row}));
  } finally { db.close(); }
}
function originals(before, id) { assert.deepEqual(raw(id).slice(0, before.length), before); }
function boundaries(id) { return raw(id).map(row => JSON.parse(row.payload)).filter(message => message.segment_boundary); }
function projection(id) {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    return JSON.parse(db.prepare('SELECT metadata FROM conversations WHERE id=?').get(id).metadata).native_context_projection;
  } finally { db.close(); }
}
async function seed(name, strict = false) {
  const item = (await request('createSession', {name}, 'session.created')).session;
  if (strict) {
    const saved = await request('getConversationConfig', {sessionId: item.id}, 'conversation.config');
    await request('getConversationConfig', {sessionId: item.id, revision: saved.revision,
      configuration: {...saved.configuration, settings: {...saved.configuration.settings,
        security: {permission_level: 'workspace_write', permission_mode: 'strict'}}}}, 'conversation.config');
  }
  await stop();
  const history = [{role: 'system', content: 'Durable original instruction.'},
    ...Array.from({length: 30}, (_, index) => ({role: index % 2 ? 'Reverie' : 'user',
      content: `Original ${index} 中文😀\r\n` + 'Preserve every original record and unknown field. '.repeat(150),
      unknown: {token: 'USER-TOKEN-TEXT', index}})),
    {role: 'user', content: `Saved user ${name}\r\n完整正文😀\n`, attachment: {path: '原文.png', revision: 4}}];
  const db = new DatabaseSync(path.toNamespacedPath(dbPath));
  try {
    db.exec('BEGIN IMMEDIATE');
    const insert = db.prepare('INSERT INTO messages VALUES (?,?,?,?,?)');
    history.forEach((message, sequence) => {
      const payload = JSON.stringify(message);
      insert.run(item.id, sequence, `${name}-source-${sequence}`, payload, digest(payload));
    });
    db.prepare('UPDATE conversations SET message_count=?,revision=revision+1 WHERE id=?').run(history.length, item.id);
    db.exec('COMMIT');
  } finally { db.close(); }
  await start();
  return item.id;
}
async function manage(id, action, args = {}) {
  const reply = await request('compactContext', {sessionId: id, action, ...args}, 'context.compacted');
  assert.equal(reply.success, true, JSON.stringify(reply));
  return reply.compaction;
}
async function wait(check, label) {
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    if (failure) throw failure;
    const result = check();
    if (result) return result;
    await delay(20);
  }
  throw new Error(`Timed out waiting for ${label}`);
}
function events(runId) { return bridge.events.map(item => item.event).filter(event => event?.run_id === runId); }

try {
  await start();
  const restored = await seed('checkpoint-restore');
  const original = raw(restored);
  const checkpoint = await manage(restored, 'checkpoint');
  assert.equal(checkpoint.changed, false);
  assert.equal(path.basename(checkpoint.checkpoint.path), checkpoint.checkpoint_id);
  assert.deepEqual(JSON.parse(fs.readFileSync(checkpoint.checkpoint.path, 'utf8')).records, original);
  assert.deepEqual(raw(restored), original);
  const truncated = await manage(restored, 'truncate_history', {keep_last_messages: 2});
  assert.equal(truncated.changed, true);
  originals(original, restored);
  const restoredReply = await manage(restored, 'restore', {checkpoint_id: checkpoint.checkpoint_id});
  assert.equal(restoredReply.restored_checkpoint_id, checkpoint.checkpoint_id);
  assert.equal(boundaries(restored).at(-1).native_context.kind, 'restore');
  originals(original, restored);
  await stop();
  await start();
  phase = {name: 'restored-provider', inspect(messages) {
    assert(messages.some(message => message.content?.includes('Original 0 中文😀')));
    assert(messages.every(message => message.unknown === undefined), 'Stored unknown fields must not become unsupported Provider fields');
    assert.equal(messages.filter(message => message.content === 'Saved user checkpoint-restore\r\n完整正文😀\n').length, 1);
  }};
  const restoredRun = await request('runPrompt', {sessionId: restored, prompt: 'Verify restored request', noIndex: true}, 'prompt.result');
  assert.equal(restoredRun.result.success, true, JSON.stringify(restoredRun));
  originals(original, restored);
  checks.push('Checkpoint, complete-window truncation and restoration retain exact original rows and survive native restart into a real HTTP request');

  const invalidBefore = raw(restored);
  for (const checkpoint_id of ['../outside.json', checkpoint.checkpoint.path, 'missing.json']) {
    await request('compactContext', {sessionId: restored, action: 'restore', checkpoint_id}, 'error');
    assert.deepEqual(raw(restored), invalidBefore);
  }
  const intact = fs.readFileSync(checkpoint.checkpoint.path);
  fs.writeFileSync(checkpoint.checkpoint.path, '{broken');
  await request('compactContext', {sessionId: restored, action: 'restore', checkpoint_id: checkpoint.checkpoint_id}, 'error');
  assert.deepEqual(raw(restored), invalidBefore);
  fs.writeFileSync(checkpoint.checkpoint.path, intact);
  checks.push('Corrupt, missing and non-managed checkpoint references fail without changing any transcript row');

  for (const action of ['summarize_history', 'summarize_game_context', 'compress']) {
    const id = await seed(action);
    const before = raw(id);
    phase = {name: action};
    const summary = await manage(id, action, {keep_last_messages: 2, summary: 'Explicit Unicode summary😀',
      gdd_path: 'gdd.md', task_list_path: 'tasks.json', asset_manifest_path: 'assets.json'});
    assert.equal(summary.changed, true);
    originals(before, id);
    const boundary = boundaries(id).at(-1);
    if (action === 'summarize_history') assert(boundary.content.includes('Explicit Unicode summary😀'));
    if (action === 'summarize_game_context') {
      assert(boundary.content.includes('星河😀'));
      assert(boundary.content.includes('Total 2, In Progress 1, Completed 1'));
    }
    assert.equal(projection(id).tail_sequences.length, 3);
    checks.push(`${action}: actual native entry preserves complete groups and original payload bytes`);
  }

  for (const [tool, action] of [['context_management', 'checkpoint'], ['manage_context', 'summarize_history'], ['compress_context', 'compress']]) {
    const id = await seed(`tool-${tool}`);
    const before = raw(id);
    phase = {name: `tool-${tool}`, tool, args: {action, keep_last_messages: 2, summary: 'Explicit tool summary😀'}};
    const result = await request('runPrompt', {sessionId: id, runId: phase.name, prompt: `Run ${tool}`, noIndex: true}, 'prompt.result');
    assert.equal(result.result.success, true, JSON.stringify(result));
    assert(phase.applied);
    originals(before, id);
    const saved = JSON.parse(fs.readFileSync(phase.applied.checkpoint.path, 'utf8'));
    assert(saved.records.some(row => JSON.parse(row.payload).tool_call_id === `${phase.name}-read`));
    assert(saved.records.some(row => JSON.parse(row.payload).tool_call_id === `${phase.name}-context`));
    assert(!saved.records.some(row => JSON.parse(row.payload).content?.includes('"status":"pending_approval"')));
    checks.push(`${tool}: complete tool batch is saved before applying the queued operation and the model receives the actual result`);
  }

  const guarded = await seed('pending-stop', true);
  phase = {name: 'pending-stop', tool: 'context_management', args: {action: 'summarize_history', keep_last_messages: 2, summary: 'Must not be applied'}};
  const pending = request('runPrompt', {sessionId: guarded, runId: phase.name, prompt: 'Wait for both approvals', noIndex: true}, 'prompt.result');
  const contextApproval = await wait(() => events(phase.name).find(event => event.type === 'approval.request' && event.tool_call_id === 'pending-stop-context'), 'context approval');
  await request('resolveApproval', {sessionId: guarded, runId: phase.name, approvalId: contextApproval.approval_id, decision: 'once'}, 'approval.resolved');
  const readApproval = await wait(() => events(phase.name).find(event => event.type === 'approval.request' && event.tool_call_id === 'pending-stop-read'), 'second approval');
  assert.equal(boundaries(guarded).length, 0, 'No projection is applied with unresolved approvals');
  await request('stopPrompt', {sessionId: guarded, runId: phase.name});
  assert.equal((await pending).result.success, false);
  const stopped = raw(guarded);
  await request('resolveApproval', {sessionId: guarded, runId: phase.name, approvalId: readApproval.approval_id, decision: 'once'}, 'error');
  await delay(250);
  assert.deepEqual(raw(guarded), stopped, 'Late approval cannot write after stop');
  assert.equal(boundaries(guarded).length, 0);
  checks.push('Strict approval waits for a complete tool group, and stopping discards queued context changes and rejects late approval');
  await stop();
  const report = {root, executable, executable_sha256: digest(fs.readFileSync(executable)), checks, requests,
    limitations: ['Loopback provider protocol evidence only; external model quality and other operating systems remain unverified.']};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({message: error.message, stack: error.stack, checks, requests}, null, 2));
  throw error;
} finally {
  if (bridge?.child.exitCode === null) {
    try { await bridge.request('shutdown', {}, 3000); } catch { bridge.child.kill(); }
    await bridge.closed;
  }
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
