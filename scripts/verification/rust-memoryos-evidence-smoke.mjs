// Exercises only synthetic project data through the native SDK and a loopback provider.
import assert from 'node:assert/strict';
import {createHash, randomUUID} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, output] = process.argv.slice(2);
if (!binary || !output) throw Error('Usage: node rust-memoryos-evidence-smoke.mjs <exe> <output-directory>');
const executable = path.resolve(binary);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(path.resolve(output), 'evidence-'));
const app = path.join(root, 'app');
const project = path.join(root, 'project-记忆');
for (const folder of [project, path.join(app, '.reverie')]) fs.mkdirSync(folder, {recursive: true});
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const report = {executable_sha256: sha(executable), script_sha256: sha(new URL(import.meta.url)),
  requests: 0, checks: [], exits: [], scope: 'Synthetic project; native SDK tool loop, local provider only.'};

let bridge, sessionId, database, call, result, serverError;
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.url, '/v1/chat/completions');
    let raw = '';
    for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw);
    report.requests++;
    let message;
    if (call) {
      assert(body.tools.some(tool => tool.function.name === call.name));
      message = {role: 'assistant', content: null, tool_calls: [
        {id: randomUUID(), type: 'function', function: call}
      ]};
      call = undefined;
    } else {
      const last = body.messages.at(-1);
      assert(!result && last.role === 'tool');
      const response = JSON.parse(last.content);
      assert(response.success, JSON.stringify(response));
      result = response.data ?? JSON.parse(response.output);
      message = {role: 'assistant', content: 'Fixture result received.'};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {
    serverError = error;
    response.destroy(error);
  }
});
async function open() {
  bridge = startBridge(executable, project, app, {NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost'});
  await bridge.ready;
  const state = await bridge.request('initialize', {projectRoot: project});
  assert.equal(state.type, 'state');
  database = path.resolve(state.state.workspace.project_data_dir, 'memory/rust-3.0.sqlite3');
  assert(database.startsWith(app + path.sep));
  sessionId = (await bridge.request('createSession', {name: 'MemoryOS evidence'})).session.id;
}
async function close() {
  await bridge.request('shutdown');
  const exit = await bridge.closed;
  bridge = undefined;
  report.exits.push(exit.code);
  assert.equal(exit.code, 0, exit.stderr);
}
async function invoke(name, args) {
  call = {name, arguments: JSON.stringify(args)};
  result = undefined;
  const reply = await bridge.request('runPrompt', {
    sessionId, runId: randomUUID(), prompt: 'Inspect the synthetic fixture.', stream: false
  }, 60000);
  assert.ifError(serverError);
  assert.equal(reply.type, 'prompt.result', JSON.stringify(reply.error));
  assert(reply.result.success && result && !call);
  return result;
}
async function verify(label, query, expected, options = {}) {
  const value = await invoke('memory_retrieval', {action: 'answer', query, ...options});
  const ids = value.sources.map(source => source.memory_id);
  const pass = value.grounded === Boolean(expected) && (expected
    ? ids.length === 1 && ids[0] === expected.id && value.answer.endsWith('- ' + expected.content)
      && value.sources[0].version === expected.version
      && value.sources[0].evidence_event_ids.includes(expected.source_event_ids.at(-1))
    : ids.length === 0 && value.answer === 'No project memory supports an answer.');
  report.checks.push({label, pass, expected: expected?.id ?? null, observed: value});
}

try {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({
    mode: 'reverie', auto_index: false, stream_responses: false, api_max_retries: 0,
    max_context_tokens: 128000, active_model_source: 'standard', active_model_index: 0,
    models: [{model: 'fixture', profile_id: 'fixture', provider: 'openai-chat',
      base_url: 'http://127.0.0.1:' + server.address().port + '/v1', api_key: 'LOCAL_TEST_ONLY'}],
    security: {permission_level: 'workspace_write', permission_mode: 'full_access'}
  }));
  await open();
  const remember = async (content, options = {}) => (await invoke('memory_manager', {
    action: 'remember', content, ...options
  })).memory;
  const preference = await remember('The notebook_marker is teal.', {memory_type: 'preference'});
  const old = await remember('The orchard_marker is APRICOT. 果园采用杏色。');
  await remember('Store the sapphire_scope inside this session.', {scope: 'session'});
  const current = (await invoke('memory_manager', {action: 'correct', memory_id: old.id,
    content: 'The orchard_marker is PLUM. 果园采用梅色。'})).memory;
  await close();
  await open();
  await verify('unrelated durable preference', 'quasar', null);
  await verify('unrelated Chinese', '火星轨道', null);
  await verify('compound identifier sharing only a suffix', 'absent_marker', null);
  await verify('session private after restart', 'sapphire_scope', null);
  await verify('target is not a distractor', 'notebook_marker', preference);
  await verify('after correction', 'What is the orchard_marker?', current);
  await verify('old valid instant', 'orchard_marker', old, {as_of: old.valid_from, limit: 1});
  await verify('new validity boundary', 'orchard_marker', current, {as_of: current.valid_from, limit: 1});
  await verify('Chinese evidence', '果园', current);
  await invoke('memory_manager', {action: 'delete', memory_id: current.id});
  await verify('deleted answer with unrelated preference still present', 'orchard_marker', null);
  const recall = await invoke('memory_retrieval', {action: 'recall', query: 'quasar'});
  assert(recall.memories.some(row => row.id === preference.id), 'ordinary recall must retain durable fallback');
  await close();
  const db = new DatabaseSync(path.toNamespacedPath(database), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const fetch = db.prepare('SELECT payload FROM memories WHERE id=?');
    for (const [record, status] of [[old, 'superseded'], [current, 'deleted'], [preference, 'active']]) {
      const stored = JSON.parse(fetch.get(record.id).payload);
      assert.equal(stored.status, status);
      assert.equal(stored.content, record.content);
    }
  } finally { db.close(); }
  assert.equal(sha(executable), report.executable_sha256);
  const failed = report.checks.filter(check => !check.pass).map(check => check.label);
  assert.deepEqual(failed, [], 'Unsubstantiated or missed answers: ' + failed.join(', '));
  report.passed = true;
} catch (error) {
  report.error = String(serverError || error);
  throw error;
} finally {
  if (bridge) {
    bridge.child.stdin.end();
    await bridge.closed.catch(() => {});
  }
  await new Promise(resolve => server.close(resolve));
  const file = path.join(root, 'report.json');
  fs.writeFileSync(file, JSON.stringify(report, null, 2));
  console.log(JSON.stringify({report: file, passed: report.passed === true,
    checks: report.checks.length, requests: report.requests, exits: report.exits}));
}
