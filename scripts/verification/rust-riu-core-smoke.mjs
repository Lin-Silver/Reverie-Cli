import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-riu-core-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const html = '<!doctype html><html><body>PRIVATE_HTML_原文😀</body></html>';
fs.writeFileSync(path.join(project, 'table.html'), html);
fs.writeFileSync(path.join(project, 'source.txt'), 'original source\r\n');
const requests = [], replies = [], checks = [];
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const executableSha256 = sha(executable);
let bridge, phase = 'render', fixtureFailure, initialized, session, view;
const server = http.createServer(async (request, response) => {
  try {
    let bytes = ''; for await (const part of request) bytes += part;
    const body = JSON.parse(bytes); requests.push({phase, body}); save('provider-requests.json', requests);
    const rendered = body.messages.some(message => message.role === 'tool' && message.name === 'render_view');
    const message = phase === 'render' && !rendered
      ? {role: 'assistant', content: null, tool_calls: [{id: 'render-call', type: 'function', function: {name: 'render_view',
          arguments: JSON.stringify({artifact_path: 'table.html', title: 'Table', summary: 'Safe reference', callable_tools: ['file_ops', 'create_file']})}}]}
      : {role: 'assistant', content: 'Completed the requested fixture operation.'};
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  stream_responses: false, api_max_retries: 0, models: [{model: 'riu-fixture', profile_id: 'riu-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'SYNTHETIC_RIU'}], active_model_source: 'standard', active_model_index: 0,
  security: {permission_mode: 'normal', permission_level: 'full_control'}}));
async function request(action, payload = {}) {
  const reply = await bridge.request(action, payload, 30000); replies.push({action, payload, reply}); save('sdk.json', replies); return reply;
}
function raw(sessionId) {
  const db = new DatabaseSync(path.toNamespacedPath(path.join(initialized.state.workspace.project_data_dir, 'conversations.sqlite3')), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA user_version').get().user_version, 7);
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    return {messages: db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(sessionId),
      runs: db.prepare('SELECT id,state,result,request FROM task_runs WHERE session_id=? ORDER BY created_at,id').all(sessionId)};
  } finally {db.close();}
}
try {
  save('identity.json', {executable, executable_sha256: executableSha256, script_sha256: sha(new URL(import.meta.url))});
  bridge = startBridge(executable, project, app); await bridge.ready;
  initialized = await request('initialize', {projectRoot: project}); assert.equal(initialized.type, 'state');
  session = (await request('createSession', {name: 'RIU ordinary project'})).session.id;
  const prompt = await request('runPrompt', {sessionId: session, prompt: 'Render the existing table.', noIndex: true});
  assert.equal(prompt.type, 'prompt.result', JSON.stringify(prompt)); assert.equal(prompt.result.success, true);
  assert.ifError(fixtureFailure);
  const wire = requests.flatMap(item => item.body.messages).find(message => message.role === 'tool' && message.name === 'render_view');
  assert(wire, 'The real model request must contain the native render_view result');
  const result = JSON.parse(wire.content); assert.equal(result.success, true, wire.content);
  view = result.data.view.view_id; assert.equal(typeof view, 'string');
  assert(!wire.content.includes('PRIVATE_HTML_')); assert(!wire.content.includes(project));
  const ready = bridge.events.map(item => item.event).find(event => event?.type === 'ui.event' && event.event?.event === 'view_ready');
  assert.equal(ready?.session_id, session); assert.equal(ready.event.view_id, view);
  const before = raw(session); save('raw-before-callbacks.json', before); checks.push('render-reference-and-real-event');

  const call = {sessionId: session, viewId: view, revision: 1, callId: 'read-once', toolName: 'file_ops',
    arguments: {operation: 'read', path: 'source.txt'}, runId: 'FORGED_RUN'};
  const networkBefore = requests.length;
  const first = await request('callViewTool', call); assert.equal(first.type, 'view.tool_result', JSON.stringify(first));
  assert.equal(first.status, 'success', JSON.stringify(first)); assert.match(first.output, /original source/);
  assert.notEqual(first.run_id, call.runId);
  fs.writeFileSync(path.join(project, 'source.txt'), 'changed outside the tool');
  const repeated = await request('callViewTool', call); assert.equal(repeated.duplicate, true); assert.equal(repeated.output, first.output);
  assert.equal(requests.length, networkBefore, 'Native callbacks must not invent a model round');
  const after = raw(session); save('raw-after-callbacks.json', after);
  assert.deepEqual(after.messages, before.messages, 'Component callbacks must not add or rewrite conversation messages');
  assert.equal(after.runs.length, before.runs.length + 2);
  assert(after.runs.every(run => !['running', 'waiting_user', 'stopping'].includes(run.state)));
  const receipts = (await request('getView', {sessionId: session, viewId: view})).resolved.calls;
  save('public-receipts.json', receipts ?? null);
  const receiptDirectory = path.join(initialized.state.workspace.project_data_dir, 'views', session, view, 'calls', '1');
  const receiptFiles = fs.readdirSync(receiptDirectory).filter(name => name.endsWith('.json'));
  assert.equal(receiptFiles.length, 1);
  const receipt = JSON.parse(fs.readFileSync(path.join(receiptDirectory, receiptFiles[0])));
  assert.equal(receipt.callId, 'read-once'); assert.equal(receipt.status, 'success'); assert.equal(receipt.session_id, session);
  assert.equal(receipt.run_id, first.run_id); assert.match(receipt.fingerprint, /^[0-9a-f]{64}$/);
  save('independent-receipt.json', receipt); checks.push('native-run-and-no-replay');

  assert.equal((await request('setViewState', {sessionId: session, viewId: view, revision: 1, baseRevision: 0, state: {private: 'PRIVATE_SELECTION'}})).revision, 1);
  assert.equal((await request('setViewState', {sessionId: session, viewId: view, revision: 1, baseRevision: 0, state: {private: 'stale'}})).type, 'error');
  assert.equal((await request('updateViewModelContext', {sessionId: session, viewId: view, summary: 'CURRENT_SELECTION_中文', source: 'system'})).type, 'view.model_context');
  phase = 'context';
  assert.equal((await request('runPrompt', {sessionId: session, prompt: 'Describe the selected view.', noIndex: true})).result.success, true);
  const actual = requests.find(item => item.phase === 'context').body.messages;
  assert(actual.some(message => message.role === 'user' && message.content.includes('CURRENT_SELECTION_中文')), 'Next actual Provider request omitted current view context');
  assert(!JSON.stringify(actual).includes('PRIVATE_SELECTION')); checks.push('private-state-cas-and-current-model-context');

  const sourcePage = (await request('getSession', {sessionId: session})).session;
  const fork = await request('forkSession', {sessionId: session, revision: sourcePage.revision});
  assert.equal(fork.type, 'session.updated', JSON.stringify(fork)); const forkId = fork.session.id;
  assert.equal((await request('getView', {sessionId: forkId, viewId: view})).type, 'view.resolved');
  const rewound = await request('rewindSession', {sessionId: session, revision: sourcePage.revision, messageCount: 1, confirmed: true});
  assert.equal(rewound.type, 'session.updated', JSON.stringify(rewound));
  assert.equal((await request('getView', {sessionId: session, viewId: view})).type, 'error');
  checks.push('raw-prefix-fork-and-rewind-visibility');

  const deleted = await request('deleteSession', {sessionId: forkId, confirmed: true});
  assert.equal(deleted.type, 'session.updated', JSON.stringify(deleted));
  const viewDirectory = path.join(initialized.state.workspace.project_data_dir, 'views', forkId);
  assert.equal(fs.existsSync(viewDirectory), false, 'Deleted-session view bytes remain reachable');
  assert.equal(fs.readFileSync(path.join(project, 'table.html'), 'utf8'), html); checks.push('delete-retains-original-artifact');
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  assert.equal(sha(executable), executableSha256);
  save('events.json', bridge.events);
  save('report.json', {passed: true, checks, requests: requests.length, exit, executable_sha256: sha(executable),
    scope: 'Ordinary project HTML views, native callbacks and current context, raw schema7 readback and view lifecycle. MCP Apps, plugin callbacks, GUI and cross-platform acceptance remain separate.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {
  if (bridge) {save('events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
