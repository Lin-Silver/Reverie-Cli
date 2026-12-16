import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArgument, outputArgument] = process.argv.slice(2);
if (!executableArgument || !outputArgument) throw Error('Usage: node rust-memoryos-smoke.mjs <release-exe> <new-output-directory>');
const executable = path.resolve(executableArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project-记忆😀'), foreign = path.join(root, 'foreign-project');
const app = path.join(root, 'application');
for (const directory of [project, foreign, path.join(app, '.reverie')]) fs.mkdirSync(directory, {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const checks = [], requests = [], results = [], exits = [], snapshots = [];
let bridge, active, serverFailure, database, sessionDatabase;
const injection = body => body.messages.filter(message => message.role === 'system').map(message => message.content).join('\n');
function toolResult(body, success = true) {
  const message = body.messages.at(-1);
  assert.equal(message.role, 'tool', JSON.stringify(message));
  const result = JSON.parse(message.content);
  assert.equal(result.success, success, JSON.stringify(result));
  results.push(result);
  return result.data ?? JSON.parse(result.output);
}
const call = (name, arguments_) => ({role: 'assistant', content: null, tool_calls: [{id: `memory-${requests.length}`, type: 'function',
  function: {name, arguments: JSON.stringify(arguments_)}}]});
const done = () => ({role: 'assistant', content: 'Verified isolated MemoryOS operation.'});
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.url, '/v1/chat/completions');
    let text = ''; for await (const chunk of request) text += chunk;
    const body = JSON.parse(text); requests.push({scenario: active?.name, body});
    for (const name of ['memory_manager', 'memory_retrieval', 'evolution_feedback']) {
      assert(body.tools.some(tool => tool.function.name === name), `Actual model catalog lacks ${name}`);
    }
    assert(active && active.steps.length, 'Unexpected model request outside the scenario');
    const message = await active.steps.shift()(body);
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false,
  api_max_retries: 0, max_context_tokens: 128000,
  models: [{model: 'memory-fixture', profile_id: 'memory-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'MEMORYOS_LOCAL_FIXTURE'}],
  active_model_source: 'standard', active_model_index: 0,
  security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
async function open(workspace = project) {
  bridge = startBridge(executable, workspace, app, {NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const state = await bridge.request('initialize', {projectRoot: workspace});
  assert.equal(state.type, 'state', JSON.stringify(state));
  const data = state.state.workspace.project_data_dir;
  database = path.join(data, 'memory/rust-3.0.sqlite3');
  sessionDatabase = path.join(data, 'conversations.sqlite3');
  return state;
}
async function close() {
  if (!bridge) return;
  await bridge.request('shutdown'); const exit = await bridge.closed; exits.push(exit);
  assert.equal(exit.code, 0, exit.stderr);
  fs.writeFileSync(path.join(root, `sdk-events-${exits.length}.json`), JSON.stringify(bridge.events, null, 2));
  bridge = undefined;
}
async function session(name) {
  const result = await bridge.request('createSession', {name});
  assert.equal(result.type, 'session.created', JSON.stringify(result)); return result.session.id;
}
async function run(id, name, prompt, steps) {
  active = {name, steps};
  const reply = await bridge.request('runPrompt', {sessionId: id, runId: `memoryos-${name}-${crypto.randomUUID()}`, prompt, stream: false}, 60000);
  assert.ifError(serverFailure);
  assert.equal(reply.type, 'prompt.result', JSON.stringify(reply));
  assert.equal(reply.result.success, true, JSON.stringify(reply));
  assert.equal(active.steps.length, 0, `Unexecuted steps: ${name}`);
  active = undefined;
  return reply;
}
function readback(label) {
  const db = new DatabaseSync(path.toNamespacedPath(database), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const memories = db.prepare('SELECT payload FROM memories ORDER BY id').all().map(row => JSON.parse(row.payload));
    const events = db.prepare('SELECT payload FROM memory_events ORDER BY id').all().map(row => JSON.parse(row.payload));
    const meta = Object.fromEntries(db.prepare('SELECT key,value FROM memory_meta').all().map(row => [row.key, row.value]));
    snapshots.push({label, database, meta, memories, events});
    return snapshots.at(-1);
  } finally {db.close();}
}
let first, corrected, persisted, privateId, proposal;
try {
  await open(); const id = await session('MemoryOS process acceptance');
  await run(id, 'event', 'Always prefer the isolated journal mode Alder for this project.', [body => {
    assert(injection(body).includes('journal mode Alder'), 'User event was not consolidated before the first model request');
    return done();
  }]);
  let snapshot = readback('captured-user-event');
  const inferred = snapshot.memories.find(item => item.content.includes('journal mode Alder'));
  assert(inferred && inferred.provenance === 'inferred_from_event');
  assert(inferred.source_event_ids.some(eventId => snapshot.events.some(event => event.id === eventId && event.event_type === 'user_message')));
  checks.push('Actual durable user event is consolidated before the first Provider request with original event ID and inferred provenance');

  await run(id, 'lifecycle', 'Verify the orbital_marker lifecycle in this isolated project.', [
    () => call('memory_manager', {action: 'remember', content: 'The orbital_marker is CERULEAN.', memory_type: 'fact'}),
    body => {
      const result = toolResult(body); first = result.memory.id;
      assert.equal(result.searchable_immediately, true);
      assert(injection(body).includes(first) && injection(body).includes('CERULEAN'));
      assert(result.memory.source_event_ids.length && result.memory.version === 1);
      return call('manage_memory', {action: 'correct', memory_id: first, content: 'The orbital_marker is AMBER.'});
    },
    body => {
      corrected = toolResult(body).memory;
      assert.equal(corrected.version, 2); assert.notEqual(corrected.id, first);
      assert(injection(body).includes(corrected.id) && injection(body).includes('AMBER'));
      assert(!injection(body).includes('CERULEAN'), 'Superseded evidence remains in the next injected package');
      return call('memory-manager', {action: 'delete', memory_id: corrected.id});
    },
    body => {
      assert.equal(toolResult(body).deleted, true);
      assert(!injection(body).includes('AMBER') && !injection(body).includes('CERULEAN'));
      return call('memory_retrieval', {query: 'orbital_marker', memory_type: 'fact'});
    },
    body => {assert.equal(toolResult(body).memories.length, 0); return done();}
  ]);
  snapshot = readback('corrected-deleted');
  assert.equal(snapshot.memories.find(item => item.id === first).status, 'superseded');
  assert.equal(snapshot.memories.find(item => item.id === corrected.id).status, 'deleted');
  const raw = new DatabaseSync(path.toNamespacedPath(sessionDatabase), {readOnly: true});
  try {
    const history = raw.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => row.payload).join('\n');
    assert(history.includes('CERULEAN') && history.includes('AMBER'), 'Original tool history must remain preserved');
  } finally {raw.close();}
  checks.push('Real tool loop and aliases remember/correct/delete immediately refresh the next request while durable raw history remains intact');

  await run(id, 'persist', 'Store the comet_marker and session_private_marker with verified provenance.', [
    () => call('memory_manager', {action: 'remember', content: 'Use INDIGO for the comet_marker.', memory_type: 'instruction'}),
    body => {persisted = toolResult(body).memory; return call('memory_manager', {action: 'remember', content: 'The session_private_marker is ISOLATED.', scope: 'session', memory_type: 'fact'});},
    body => {privateId = toolResult(body).memory.id; return call('memory_search', {query: 'comet_marker', action: 'answer'});},
    body => {
      const answer = toolResult(body); assert.equal(answer.grounded, true);
      assert(answer.sources.some(source => source.memory_id === persisted.id && source.version === persisted.version && source.evidence_event_ids.length));
      return done();
    }
  ]);
  const other = await session('Independent session');
  await run(other, 'scope', 'Recall the comet_marker and session_private_marker.', [body => {
    assert(injection(body).includes(persisted.id)); assert(!injection(body).includes(privateId));
    return call('query_memory', {query: 'session_private_marker', scope: 'session'});
  }, body => {assert.equal(toolResult(body).memories.length, 0); return done();}]);
  checks.push('Project records cross sessions with source/version; session-private evidence is excluded from another session');

  await run(other, 'feedback', 'Verify the feedback pipeline for the comet_marker workflow.', [
    () => call('evolution_feedback', {action: 'observe', feedback: 'Keep the comet_marker journal verification before finalizing.'}),
    body => {proposal = toolResult(body).proposal; assert.equal(proposal.status, 'pending_validation'); return call('learning_feedback', {action: 'apply', proposal_id: proposal.id});},
    body => {toolResult(body, false); return call('feedback_evolution', {action: 'evaluate', proposal_id: proposal.id, score: 0.7, approved: false});},
    body => {assert.equal(toolResult(body).proposal.status, 'validated'); return call('evolution_feedback', {action: 'apply', proposal_id: proposal.id});},
    body => {const memory = toolResult(body).memory; assert.equal(memory.provenance, 'validated_feedback'); assert(memory.source_event_ids.length); return done();}
  ]);
  checks.push('Actual feedback aliases persist pending/evaluated/applied state and reject application before validation');

  await run(other, 'secrets', 'Verify sanitized marker evidence.', [
    () => call('memory_manager', {action: 'remember', content: 'sanitized_marker api_key=FAKE_MEMORYOS_SECRET_0000000000000000'}),
    body => {const memory = toolResult(body).memory; assert(!JSON.stringify(memory).includes('FAKE_MEMORYOS_SECRET')); return done();}
  ]);
  snapshot = readback('before-restart');
  assert(!JSON.stringify(snapshot).includes('FAKE_MEMORYOS_SECRET'));
  const native = snapshot.events.filter(event => event.id.startsWith('native_'));
  assert(native.length && native.every(event => event.payload.source_record_id && event.payload.source_digest && event.payload.timestamp_source === 'event_recorded_at'));
  assert.equal(new Set(native.map(event => `${event.session_id}:${event.payload.source_record_id}:${event.payload.source_digest}`)).size, native.length);
  checks.push('Independent SQLite verifies sanitized events, stable raw source identities, owner binding and duplicate-free collection');

  await close(); await open();
  await run(other, 'restart', 'Recall the comet_marker after process restart.', [body => {
    assert(injection(body).includes(persisted.id));
    assert(!injection(body).includes(corrected.id) && !injection(body).includes(privateId));
    return call('memory-retrieval', {query: 'comet_marker', memory_type: 'instruction'});
  }, body => {assert(toolResult(body).memories.some(item => item.id === persisted.id)); return done();}]);
  snapshot = readback('second-process');
  assert.equal(snapshot.memories.find(item => item.id === corrected.id).status, 'deleted');
  await close(); await open(foreign); const foreignSession = await session('Foreign project');
  await run(foreignSession, 'foreign', 'Recall the comet_marker from this project.', [body => {
    assert(!injection(body).includes(persisted.id) && !injection(body).includes('INDIGO'));
    return call('memory_retrieval', {query: 'comet_marker'});
  }, body => {assert.equal(toolResult(body).memories.length, 0); return done();}]);
  checks.push('Second native process retains committed versions/tombstones; same application with another project cannot retrieve or inject them');
  await close(); assert.ifError(serverFailure);
  const report = {schema: 'reverie.rust-memoryos-smoke.v1', passed: true, verified_at: new Date().toISOString(),
    executable, executable_sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url))),
    root, checks, requests: requests.length, exits,
    scope: 'Windows real SDK bridge, Agent tool loop, loopback Provider capture and independent SQLite/second process. Does not certify all MemoryIndexer, migration/UI/fault, formal quality/performance or native platforms.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, server_error: serverFailure?.stack, checks, exits}, null, 2)); throw error;
} finally {
  if (bridge) {
    bridge.child.stdin.end(); await bridge.closed;
    fs.writeFileSync(path.join(root, 'sdk-events-failure.json'), JSON.stringify(bridge.events, null, 2));
  }
  fs.writeFileSync(path.join(root, 'provider-requests.json'), JSON.stringify(requests, null, 2));
  fs.writeFileSync(path.join(root, 'tool-results.json'), JSON.stringify(results, null, 2));
  fs.writeFileSync(path.join(root, 'independent-readback.json'), JSON.stringify(snapshots, null, 2));
  await new Promise(resolve => server.close(resolve));
}
