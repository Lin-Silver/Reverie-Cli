import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination, candidateManifest] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-aio-memory-smoke.mjs <Rust-exe> <new-output> [candidate-manifest]');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, '项目 😀'), app = path.join(output, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const original = '用户要求逐章保留完整原文及版本。';
const corrected = '用户更正：正文、失败稿与来源都须分别留存。';
const sourceIds = ['memory-source-one', 'memory-source-two'].map(id => `decision:${id}-observation`);
const projectOnly = 'PROJECT_SCOPE_ONLY_SENTINEL_不能进入AiO判断';
const speech = '  AiO 完整原文\r\n第二行 😀  ';
const captures = [], checks = [], exits = [], allEvents = [];
let bridge, serverFailure, calls = 0, phase = 'ordinary', proposal;
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw); calls++;
    assert.equal(request.url, '/v1/chat/completions');
    assert.equal(body.model, 'aio-memory-fixture'); assert.equal(body.stream, false);
    let content;
    if (phase === 'ordinary') content = projectOnly;
    else {
      assert(!body.tools?.length, 'AiO judgment must have no execution tools');
      assert.equal(body.messages.length, 2, 'Judgment uses its dedicated bounded messages');
      assert(body.messages[0].content.includes('No tools are available'));
      const input = JSON.parse(body.messages[1].content);
      assert.deepEqual(input.workspaces, [project]);
      assert.equal(input.context.history_ref.session_id, 'aio-mainline');
      assert(!JSON.stringify(input).includes(projectOnly), 'Ordinary project history is outside app-level AiO context');
      captures.push({phase, input, route: request.url});
      content = JSON.stringify(proposal);
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message: {role: 'assistant', content}, finish_reason: 'stop'}]}));
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const config = {mode: 'reverie', models: [{model: 'aio-memory-fixture', provider: 'openai-chat',
  profile_id: 'aio-memory-fixture', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'FIXTURE_SECRET'}],
  active_model_source: 'standard', active_model_index: 0, auto_index: false, stream_responses: false,
  security: {permission_level: 'read_only', permission_mode: 'default'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(config));
async function request(action, payload = {}, expected) {
  const reply = await bridge.request(action, payload, 30000);
  if (serverFailure) throw serverFailure;
  if (expected) assert.equal(reply.type, expected, JSON.stringify(reply));
  assert(!JSON.stringify(reply).includes('FIXTURE_SECRET'));
  return reply;
}
const aio = (action, payload = {}, expected) => request(action, {assistantId: 'aio', ...payload}, expected);
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  await request('initialize', {projectRoot: project}, 'state');
}
async function close() {
  allEvents.push(...bridge.events); await request('shutdown');
  const exit = await bridge.closed; assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
async function decision(event, memories = [], text = '') {
  phase = event; proposal = {speech: text, tasks: [], memories};
  return await aio('aioDecision', {observation: {event_id: event, type: 'fixture', query: '原文 版本 来源'},
    workspaces: [project], urgent: true}, 'aio.decision');
}
function memoryProposal(content) {return {content, kind: 'preference', provenance: 'explicit_statement', confidence: 1};}
function lastMemories() {return captures.at(-1).input.context.memories;}
function readback(label) {
  const script = 'import {DatabaseSync} from "node:sqlite";const d=new DatabaseSync(process.argv[1],{readOnly:true});' +
    'const q=s=>d.prepare(s).all();console.log(JSON.stringify({integrity:q("PRAGMA quick_check"),' +
    'rows:q("SELECT id,status,payload FROM memories ORDER BY id"),sources:q("SELECT * FROM assistant_memory_sources"),' +
    'suppressions:q("SELECT * FROM assistant_memory_suppressions")}));d.close();';
  const file = path.join(app, '.reverie/aio/memory/memory.sqlite3');
  const actual = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, file], {encoding: 'utf8'}));
  assert.equal(actual.integrity[0].quick_check, 'ok'); save(`sqlite-${label}.json`, actual); return actual;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), candidate_manifest: candidateManifest ? path.resolve(candidateManifest) : null,
    candidate_manifest_sha256: candidateManifest ? sha(fs.readFileSync(candidateManifest)) : null, platform: process.platform,
    scope: 'Local loopback, actual Rust SDK and independent SQLite; no desktop input or live Provider'});
  await start();
  const ordinary = (await request('createSession', {name: 'ordinary-project-scope'}, 'session.created')).session.id;
  const seeded = await request('runPrompt', {sessionId: ordinary, prompt: projectOnly, noIndex: true}, 'prompt.result');
  assert.equal(seeded.result.success, true);
  await aio('aioControl', {enable: true}, 'aio.state');
  assert.equal((await request('getSession', {sessionId: 'aio-mainline'})).type, 'error');
  await decision('memory-source-one', [memoryProposal(original)], speech);
  await decision('memory-source-two', [memoryProposal(original)]);
  let active = (await aio('aioMemory', {}, 'aio.memory')).memories;
  assert.equal(active.length, 1);
  assert.deepEqual([...active[0].source_event_ids].sort(), sourceIds);
  const mainline = (await aio('getSession', {sessionId: 'aio-mainline'}, 'session')).session;
  assert.equal(mainline.messages.filter(message => message.content === speech).length, 1);
  const duplicateCalls = calls;
  const duplicate = await decision('memory-source-one', [memoryProposal(original)], speech);
  assert.equal(duplicate.decision.skipped, 'already_accepted'); assert.equal(calls, duplicateCalls);
  checks.push('Two accepted source events retained; duplicate decision does not repeat Provider or exact CRLF speech');
  readback('before-correction');
  active = (await aio('aioMemory', {memoryId: active[0].id, content: corrected}, 'aio.memory')).memories;
  assert.equal(active.length, 1); assert.equal(active[0].content, corrected);
  await decision('after-correction');
  assert(lastMemories().some(memory => memory.content === corrected));
  assert(!lastMemories().some(memory => memory.content === original));
  await close(); const coldCalls = calls; await start(); assert.equal(calls, coldCalls, 'Cold start must not call Provider');
  await decision('after-restart');
  assert(lastMemories().some(memory => memory.content === corrected));
  checks.push('Correction affects the next dedicated judgment and survives a separate Rust process');
  active = (await aio('aioMemory', {}, 'aio.memory')).memories;
  await aio('aioMemory', {memoryId: active[0].id, content: null}, 'aio.memory');
  await decision('after-deletion'); assert.equal(lastMemories().length, 0);
  const beforeReplay = calls;
  await decision('memory-source-two', [memoryProposal(original)]);
  assert.equal(calls, beforeReplay, 'An accepted old source event must not run again');
  await decision('new-event-old-fingerprint', [memoryProposal(original)]);
  assert.equal((await aio('aioMemory', {}, 'aio.memory')).memories.length, 0);
  await close(); const beforeCold = calls; await start(); assert.equal(calls, beforeCold);
  await decision('after-deletion-restart'); assert.equal(lastMemories().length, 0);
  const persisted = readback('final');
  assert(persisted.rows.some(row => row.status === 'superseded'));
  assert(persisted.rows.some(row => row.status === 'deleted'));
  assert.equal(persisted.rows.filter(row => row.status === 'active').length, 0);
  assert(sourceIds.every(id => persisted.sources.some(source => source.event_id === id)));
  assert(persisted.suppressions.length >= 2);
  checks.push('Deletion and both original sources are tombstoned; old event replay, old fingerprint and restart cannot revive active memory');
  const after = (await aio('getSession', {sessionId: 'aio-mainline'}, 'session')).session;
  assert.equal(after.messages.filter(message => message.content === speech).length, 1);
  assert(!fs.existsSync(path.join(project, 'memory')), 'App memory must not create a project MemoryOS store');
  checks.push('App judgment excludes ordinary project history and preserves original mainline speech once');
  await close();
  save('report.json', {checks, provider_requests: calls, accepted_sources: 2, rust_process_exits: exits,
    finished: new Date().toISOString(), formal_stability: 'OPEN; this smoke is not the final four-way 7200-second run'});
  console.log(JSON.stringify({checks: checks.length, requests: calls, output}));
} catch (error) {save('failure.json', {error: error.stack, checks}); throw error;}
finally {
  save('http-requests.json', captures); save('sdk-events.json', [...allEvents, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  await new Promise(resolve => server.close(resolve));
}
