import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-atlas-state-smoke.mjs <Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, '项目 😀'), app = path.join(output, 'app');
fs.mkdirSync(path.join(project, 'artifacts/atlas'), {recursive: true});
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const statePath = path.join(project, 'artifacts/atlas/atlas_state.json');
const masterPath = path.join(project, 'artifacts/Master Document.md');
const original = Buffer.from('# 原始研究 😀\r\n\r\n  必须保留的资料与交付约束。  \r\n');
fs.writeFileSync(masterPath, original);
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
let calls = 0, bridge;
const checks = [], exits = [];
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const server = http.createServer(async (request, response) => {
  for await (const _chunk of request) {}
  calls++;
  response.writeHead(200, {'content-type': 'application/json'});
  response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: 'Atlas legacy state read.'}, finish_reason: 'stop'}]}));
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie-atlas', auto_index: false,
  stream_responses: false, api_max_retries: 0, models: [{model: 'atlas-state-fixture', profile_id: 'atlas-state-fixture',
    provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'SYNTHETIC_ATLAS_STATE'}],
  active_model_source: 'standard', active_model_index: 0, security: {permission_mode: 'full_access', permission_level: 'workspace_write'}}));
async function start() {
  bridge = startBridge(executable, project, app, {NO_PROXY: '127.0.0.1,localhost'});
  await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state');
}
async function close() {
  await bridge.request('shutdown');
  const exit = await bridge.closed; exits.push(exit); assert.equal(exit.code, 0); bridge = undefined;
}
try {
  save('identity.json', {executable, exe_sha256: sha(fs.readFileSync(executable)), started: new Date().toISOString(),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), scope: 'Local synthetic Provider; state recovery and original-byte preservation only'});
  await start();
  const session = (await bridge.request('createSession', {name: 'Atlas damaged state 😀'})).session.id;
  for (const state of [null, [], '损坏 😀', 7, true, {slices: {}}, {blockers: false},
    {slices: [null]}, {slices: [{slice_id: 'slice-001', title: '原计划', status: 'unknown'}]},
    {native_revision: -1}, {native_revision: '3'}, {blockers: [{blocker_id: 'b1', status: 'unknown'}]},
    {user_requested_implementation: 'false'}, {delivery_mode: 'unknown'}, {success_criteria: [false]},
    {slices: [{slice_id: 's1', title: '初稿', status: 'planned', dependencies: [false]}]},
    {verifications: [{verification_id: 'v1', slice_id: 's1', summary: '检查', passed: 'yes'}]},
    {checkpoints: [{summary: '进度', open_risks: [{}]}]}, {document_manifest: [{path: 7, exists: true}]}]) {
    const bytes = Buffer.from(JSON.stringify(state) + '\r\n');
    fs.writeFileSync(statePath, bytes);
    const reply = await bridge.request('runPrompt', {sessionId: session, prompt: 'Inspect the saved delivery state.', noIndex: true}, 10000);
    save(`reply-${checks.length}.json`, reply);
    assert(reply.type === 'error' || (reply.type === 'prompt.result' && reply.result.success === false), JSON.stringify(reply));
    assert.match(JSON.stringify(reply), /Invalid Atlas|Mode state must be an object/i);
    assert.equal(calls, 0, 'Invalid persisted state must fail before contacting the Provider');
    assert.deepEqual(fs.readFileSync(statePath), bytes);
    assert.deepEqual(fs.readFileSync(masterPath), original);
    assert.equal((await bridge.request('getSession', {sessionId: session})).type, 'session', 'The host remains usable after the error');
    checks.push({state, preserved_sha256: sha(bytes), host_usable: true});
  }
  await close(); await start();
  assert.equal(calls, 0, 'Restart must not replay a failed prompt');
  const legacy = Buffer.from(JSON.stringify({objective: '兼容旧交付 😀', appendix_paths: [], slices: [], legacy_metadata: {保留: true}}));
  fs.writeFileSync(statePath, legacy);
  const restored = (await bridge.request('createSession', {name: 'Atlas legacy recovery'})).session.id;
  const result = await bridge.request('runPrompt', {sessionId: restored, prompt: 'Read the existing delivery context.', noIndex: true}, 30000);
  assert.equal(result.type, 'prompt.result', JSON.stringify(result)); assert.equal(result.result.success, true, JSON.stringify(result));
  assert.equal(calls, 1); assert.deepEqual(fs.readFileSync(masterPath), original);
  assert.deepEqual(fs.readFileSync(statePath), legacy, 'Reading legacy Atlas state must not rewrite it');
  await close();
  save('report.json', {checks, legacy_partial_state_usable: true, provider_calls: calls, exits, finished: new Date().toISOString()});
  console.log(JSON.stringify({checks: checks.length, provider_calls: calls, output}));
} catch (error) {save('failure.json', {error: error.stack, checks, provider_calls: calls}); throw error;}
finally {
  if (bridge) {
    save('events.json', bridge.events); bridge.child.stdin.end();
    const timer = setTimeout(() => bridge.child.kill(), 3000);
    await bridge.closed.finally(() => clearTimeout(timer));
  }
  await new Promise(resolve => server.close(resolve));
}
