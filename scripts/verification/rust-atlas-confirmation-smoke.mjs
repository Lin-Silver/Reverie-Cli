import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-atlas-confirmation-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true}); const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const contract = path.join(project, 'contract.md'), state = path.join(project, 'artifacts/atlas/atlas_state.json');
fs.writeFileSync(contract, '# Contract\nPreserve the reviewed original bytes.\n');
const requests = [], replies = [], checks = [], sessions = [], questions = [];
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
let bridge, scenario, fixtureFailure, finished;
const server = http.createServer(async (request, response) => {
  try {
    let text = ''; for await (const bytes of request) text += bytes;
    const body = JSON.parse(text); requests.push({scenario, body}); save('provider-requests.json', requests);
    const last = body.messages.at(-1), message = last.role === 'tool'
      ? {role: 'assistant', content: 'Atlas confirmation fixture finished.'}
      : {role: 'assistant', content: null, tool_calls: [{id: `atlas-${scenario}`, type: 'function', function: {
          name: 'atlas_delivery_orchestrator', arguments: JSON.stringify({action: 'register_contract',
            objective: 'Deliver the exact reviewed scope', contract_summary: 'Explicit review only',
            master_document_path: 'contract.md', contract_confirmed: true, confirmation_notes: 'MODEL_CANNOT_AUTHORIZE'})}}]};
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie-atlas', auto_index: false,
  stream_responses: false, api_max_retries: 0, models: [{model: 'atlas-fixture', profile_id: 'atlas-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'SYNTHETIC_ATLAS'}], active_model_source: 'standard', active_model_index: 0,
  security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
async function request(action, payload = {}) {const reply = await bridge.request(action, payload, 60000); replies.push({action, payload, reply}); save('sdk.json', replies); return reply;}
try {
  save('identity.json', {executable, executable_sha256: sha(executable), script_sha256: sha(new URL(import.meta.url))});
  bridge = startBridge(executable, project, app); await bridge.ready;
  const initialized = await request('initialize', {projectRoot: project}); assert.equal(initialized.type, 'state');
  for (scenario of ['free-text', 'selected', 'changed', 'stop']) {
    const session = (await request('createSession', {name: `Atlas ${scenario}`})).session.id; sessions.push(session);
    const before = fs.existsSync(state) ? fs.readFileSync(state) : null, eventStart = bridge.events.length;
    finished = undefined;
    const running = request('runPrompt', {sessionId: session, prompt: `Register the ${scenario} contract`, noIndex: true}).then(reply => (finished = reply));
    let pending; const deadline = Date.now() + 15000;
    while (!finished && Date.now() < deadline && !pending) {
      pending = bridge.events.slice(eventStart).find(item => item.event?.type === 'user.question')?.event;
      if (!pending) await new Promise(resolve => setTimeout(resolve, 10));
    }
    if (!pending) {save('missing-question-state.json', {finished, state: fs.existsSync(state) ? JSON.parse(fs.readFileSync(state)) : null});}
    assert(pending, 'Atlas model-filled confirmation must produce a real structured user question before any contract commit');
    questions.push(pending); assert.deepEqual(pending.option_ids, ['confirm_contract', 'revise_contract', 'cancel']);
    assert.deepEqual(fs.existsSync(state) ? fs.readFileSync(state) : null, before);
    if (scenario === 'stop') await request('stopPrompt', {runId: pending.run_id, sessionId: session});
    else {
      if (scenario === 'changed') fs.writeFileSync(contract, '# External change during review\n');
      const decision = {questionId: pending.question_id, runId: pending.run_id, sessionId: session,
        ...(scenario === 'free-text' ? {answer: 'Confirm contract'} : {selectedOptionId: 'confirm_contract'})};
      assert.equal((await request('resolveUserInput', decision)).type, 'user.resolved');
    }
    const reply = await running; assert.ifError(fixtureFailure); assert.equal(reply.type, 'prompt.result');
    assert.equal(reply.result.success, scenario !== 'stop', JSON.stringify(reply));
    const after = fs.existsSync(state) ? fs.readFileSync(state) : null;
    if (scenario === 'selected') {
      const saved = JSON.parse(after); assert.equal(saved.contract_confirmed, true);
      assert.equal(saved.contract_confirmation.question_id, pending.question_id);
      assert.equal(saved.contract_confirmation.run_id, pending.run_id);
      assert.equal(saved.contract_confirmation.session_id, session);
      assert.equal(saved.contract_confirmation.selected_option_id, 'confirm_contract');
      assert.match(saved.contract_confirmation.contract_digest, /^[0-9a-f]{64}$/);
    } else assert.deepEqual(after, before, `${scenario} must not commit Atlas state`);
    checks.push(scenario);
  }
  const db = new DatabaseSync(path.toNamespacedPath(path.join(initialized.state.workspace.project_data_dir, 'conversations.sqlite3')), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA user_version').get().user_version, 7);
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const rows = sessions.map(session => ({session, runs: db.prepare('SELECT state,result FROM task_runs WHERE session_id=?').all(session),
      user_count: db.prepare("SELECT count(*) n FROM messages WHERE session_id=? AND json_extract(payload,'$.role')='user'").get(session).n}));
    for (const [index, row] of rows.entries()) {assert.equal(row.user_count, 1); assert.equal(row.runs.length, 1); assert.equal(row.runs[0].state, index === 3 ? 'cancelled' : 'completed');}
    save('independent-sqlite.json', rows);
  } finally {db.close();}
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  save('report.json', {passed: true, checks, questions, requests: requests.length, exit, executable_sha256: sha(executable), scope: 'Windows release SDK/loopback plus actual Atlas bytes and independent schema7 tasks. Locked native commit cancellation remains a separate gate.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {
  if (bridge) {save('events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
