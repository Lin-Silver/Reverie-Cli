import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-trusted-question-smoke.mjs <release-exe> <new-output-directory>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const requests = [], transcript = [], checks = [], snapshots = [], exits = [];
let bridge, data, active, fixtureFailure;
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const call = (name, args) => ({role: 'assistant', content: null, tool_calls: [{id: `trusted-${requests.length}`, type: 'function', function: {name, arguments: JSON.stringify(args)}}]});
const result = body => { const message = body.messages.at(-1); assert.equal(message.role, 'tool'); return JSON.parse(message.content); };
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.url, '/v1/chat/completions');
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw); requests.push({scenario: active?.name, body}); save('requests.json', requests);
    assert(active?.steps.length, 'Unexpected Provider request');
    const message = active.steps.shift()(body);
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  api_max_retries: 0, stream_responses: false, models: [{model: 'trusted-question', profile_id: 'trusted-question',
    provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'SYNTHETIC_TRUSTED_QUESTION'}],
  active_model_source: 'standard', active_model_index: 0, security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
async function request(action, payload = {}) {
  const reply = await bridge.request(action, payload, 60000); transcript.push({action, payload, reply}); save('sdk.json', transcript); return reply;
}
async function open() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  const reply = await request('initialize', {projectRoot: project}); assert.equal(reply.type, 'state'); data = reply.state.workspace.project_data_dir;
}
async function close() {
  if (!bridge) return;
  await request('shutdown'); const exit = await bridge.closed; exits.push(exit); assert.equal(exit.code, 0, exit.stderr);
  save(`events-${exits.length}.json`, bridge.events); bridge = undefined;
}
function readback(label) {
  const db = new DatabaseSync(path.toNamespacedPath(path.join(data, 'memory/rust-3.0.sqlite3')), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const snapshot = {label, confirmations: db.prepare("SELECT payload FROM memory_events WHERE event_type='user_confirmation' ORDER BY id").all().map(row => JSON.parse(row.payload)),
      proposals: db.prepare('SELECT payload FROM memory_proposals ORDER BY id').all().map(row => JSON.parse(row.payload)),
      memories: db.prepare('SELECT payload FROM memories ORDER BY id').all().map(row => JSON.parse(row.payload))};
    snapshots.push(snapshot); save('sqlite-readback.json', snapshots); return snapshot;
  } finally {db.close();}
}
async function question(after) {
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    if (fixtureFailure) throw fixtureFailure;
    const event = bridge.events.slice(after).find(item => item.event?.type === 'user.question');
    if (event) return event.event;
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  throw Error('No real user.question event');
}
const done = {role: 'assistant', content: 'Trusted question verification finished.'};
let session;
try {
  save('identity.json', {executable, sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url)))});
  await open(); session = (await request('createSession', {name: 'Trusted confirmation'})).session.id;
  for (const choice of ['free-text', 'selected', 'stop']) {
    let proposal;
    active = {name: choice, steps: [
      () => call('evolution_feedback', {action: 'propose', feedback: `Keep exact ${choice} workflow evidence`}),
      body => {const tool = result(body); assert.equal(tool.success, true); proposal = tool.data.proposal; return call('learning_feedback', {action: 'apply', proposal_id: proposal.id, force: true, confirmed: true, approved: true});},
      body => {
        const tool = result(body); assert.equal(tool.success, choice === 'selected', `Free text must not authorize force: ${JSON.stringify(tool)}`);
        if (choice === 'selected') assert.equal(tool.data.memory.provenance, 'user_confirmed_feedback');
        return done;
      }
    ]};
    const after = bridge.events.length;
    const running = request('runPrompt', {sessionId: session, prompt: `Verify exact confirmation ${choice}`, noIndex: true});
    const pending = await question(after);
    const before = readback(`before-${choice}`); assert.equal(before.proposals.find(item => item.id === proposal.id).status, 'pending_validation');
    assert(!before.memories.some(item => item.metadata?.learning_proposal_id === proposal.id));
    if (choice === 'stop') {
      assert.equal((await request('stopPrompt', {runId: pending.run_id, sessionId: session})).type, 'run.control');
    } else if (choice === 'selected') {
      assert.deepEqual(pending.option_ids, ['apply_proposal', 'decline']);
      const valid = {questionId: pending.question_id, sessionId: session, runId: pending.run_id, selectedOptionId: 'apply_proposal'};
      for (const invalid of [{...valid, runId: 'foreign-run'}, {...valid, selectedOptionId: 'foreign'}, {...valid, answer: 'Decline'}]) assert.equal((await request('resolveUserInput', invalid)).type, 'error');
      assert.equal((await request('resolveUserInput', valid)).type, 'user.resolved');
      assert.equal((await request('resolveUserInput', valid)).type, 'error');
    } else assert.equal((await request('resolveUserInput', {questionId: pending.question_id, sessionId: session, runId: pending.run_id, answer: 'Apply this proposal'})).type, 'user.resolved');
    const reply = await running; assert.ifError(fixtureFailure); assert.equal(reply.type, 'prompt.result');
    assert.equal(reply.result.success, choice !== 'stop', JSON.stringify(reply));
    const afterState = readback(`after-${choice}`), saved = afterState.proposals.find(item => item.id === proposal.id);
    assert.equal(saved.status, choice === 'selected' ? 'applied' : 'pending_validation');
    assert.equal(afterState.memories.filter(item => item.metadata?.learning_proposal_id === proposal.id).length, choice === 'selected' ? 1 : 0);
    const confirmations = afterState.confirmations.filter(item => item.payload.proposal_id === proposal.id);
    assert.equal(confirmations.length, choice === 'selected' ? 1 : 0, 'Only the exact real selection may commit approval evidence');
    if (choice === 'selected') {
      const ordered = value => Array.isArray(value) ? value.map(ordered) : value && typeof value === 'object'
        ? Object.fromEntries(Object.keys(value).sort().map(key => [key, ordered(value[key])])) : value;
      const proof = {question_id: pending.question_id, run_id: pending.run_id, session_id: session,
        selected_option_id: 'apply_proposal', proposal_sha256: sha(JSON.stringify(ordered(proposal)))};
      const item = afterState.memories.find(item => item.metadata?.learning_proposal_id === proposal.id);
      assert.deepEqual(confirmations[0].payload.user_confirmation, proof);
      assert.deepEqual(saved.metadata.user_confirmation, proof);
      assert.deepEqual(item.metadata.user_confirmation, proof);
      assert(item.source_event_ids.includes(confirmations[0].id));
      assert(item.evidence.some(evidence => evidence.event_id === confirmations[0].id && JSON.stringify(ordered(evidence.user_confirmation)) === JSON.stringify(ordered(proof))));
    }
    if (choice !== 'stop') assert.equal(active.steps.length, 0);
    checks.push(choice);
  }
  await close(); await open();
  const saved = readback('restart'); assert.equal(saved.proposals.filter(item => item.status === 'applied').length, 1);
  assert.equal(saved.confirmations.length, 1);
  assert.deepEqual(saved.memories.find(item => item.provenance === 'user_confirmed_feedback').metadata.user_confirmation,
    saved.confirmations[0].payload.user_confirmation);
  const raw = new DatabaseSync(path.toNamespacedPath(path.join(data, 'conversations.sqlite3')), {readOnly: true});
  try { assert.equal(raw.prepare('PRAGMA user_version').get().user_version, 7); assert.equal(raw.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const messages = raw.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(session); save('raw-messages.json', messages);
    assert(messages.some(row => row.payload.includes('user_confirmed_feedback'))); } finally {raw.close();}
  await close(); checks.push('restart-and-independent-sqlite');
  save('report.json', {passed: true, checks, requests: requests.length, executable_sha256: sha(fs.readFileSync(executable)), exits,
    scope: 'Private Windows release SDK/loopback and independent read-only SQLite; Atlas, main/UI/platform are separate.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, root}));
} catch (error) {
  if (bridge) save('failed-events.json', bridge.events);
  save('failure.json', {message: error.stack, requests: requests.length, fixture_failure: fixtureFailure?.stack}); throw error;
} finally {
  if (bridge) {try {await close();} catch {bridge.child.kill();}}
  await new Promise(resolve => server.close(resolve));
}
