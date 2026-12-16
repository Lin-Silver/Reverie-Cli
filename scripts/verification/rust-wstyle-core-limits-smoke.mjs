import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-wstyle-core-limits-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sample = 'First original sample sentence about observed motion and specific choices. Second original sample sentence.';
const samplePath = path.join(project, 'sample.txt'); fs.writeFileSync(samplePath, sample);
const cardBody = '选择与场景目标有关的细节，用角色主动做出的决定推动变化。保留项目确定的事实、视角和限制。根据叙述任务调整长短句，不用固定句式模拟某位作者的独特语言。示例须重新创作，不复制样本角色、地名或可识别的语句。为行动建立原因和结果，并用具体的感知与反应体现情绪。安静的场景可以保留停顿，不强行加上悬念。复核每处重复是否改变意义；删去没有新信息的解释，允许有意识的回收。局限：少量片段不能代表完整作品、普遍规律或任何作者的全部风格。';
const requests = [], replies = [], checks = [];
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
let phase = 'bounded', bridge, fixtureFailure, pendingResponse;
const server = http.createServer(async (request, response) => {
  try {
    let bytes = ''; for await (const part of request) bytes += part;
    const body = JSON.parse(bytes); requests.push({phase, url: request.url, body}); save('provider-requests.json', requests);
    if (phase === 'service-error') {response.writeHead(503, {'content-type': 'application/json'}); response.end('{"error":{"message":"Synthetic unavailable"}}'); return;}
    if (phase === 'cancel') {pendingResponse = response; return;}
    const content = JSON.stringify({name: '可调机制', description: '有限原创样本的可调机制。', layer: 'prose', body: cardBody,
      observations: [{sample: 1, quote: 'observed motion', mechanism: '将感知和主动选择关联。'}], limitations: ['有限样本不代表完整作品或任何作者的全部风格。']});
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message: {role: 'assistant', content}, finish_reason: phase === 'unknown-finish' ? null : phase === 'length' ? 'length' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const configuration = {mode: 'writer', auto_index: false, stream_responses: true, api_timeout: 2, api_max_retries: 2, api_initial_backoff: 0.01,
  max_context_tokens: 128000, models: [{model: 'wstyle-fixture', profile_id: 'wstyle-fixture', provider: 'openai-chat', api_key: 'SYNTHETIC_WSTYLE',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, max_tokens: 32000, max_context_tokens: 128000}], active_model_source: 'standard', active_model_index: 0,
  security: {permission_mode: 'full_access', permission_level: 'full_control'}};
const configPath = path.join(app, '.reverie/config.json'); fs.writeFileSync(configPath, JSON.stringify(configuration));
const configBytes = fs.readFileSync(configPath);
async function request(action, payload = {}) {
  const reply = await bridge.request(action, payload, 20000); replies.push({action, payload, reply}); save('sdk.json', replies); return reply;
}
async function until(predicate, label) {
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {assert.ifError(fixtureFailure); const found = predicate(); if (found) return found; await new Promise(resolve => setTimeout(resolve, 10));}
  throw Error(`Timed out waiting for ${label}`);
}
try {
  save('identity.json', {executable, executable_sha256: sha(executable), script_sha256: sha(new URL(import.meta.url))});
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
  const session = (await request('createSession', {name: 'WStyle isolated helper'})).session.id;
  const conversation = await request('getConversationConfig', {sessionId: session});
  await request('getConversationConfig', {sessionId: session, revision: conversation.revision,
    configuration: {...conversation.configuration, settings: {...conversation.configuration.settings, stream_responses: false}}});
  phase = 'history-seed';
  const seed = await request('runPrompt', {sessionId: session, noIndex: true, prompt: 'HISTORY_EXCLUSION_SENTINEL: this private chat text is unrelated to the explicit editorial sample.'});
  assert.equal(seed.result.success, true, JSON.stringify(seed));
  for (phase of ['bounded', 'unknown-finish', 'length', 'service-error', 'cancel']) {
    const before = requests.length, eventStart = bridge.events.length;
    const running = request('wstyleCommand', {projectRoot: project, sessionId: session, args: `extract ${phase} --sample sample.txt --layer prose`});
    running.catch(() => {});
    if (phase === 'cancel') {
      await until(() => pendingResponse, 'pending WStyle request');
      const started = await until(() => bridge.events.slice(eventStart).map(item => item.event).find(item => item?.type === 'wstyle.started'), 'WStyle run identity');
      await request('stopPrompt', {runId: started.run_id, sessionId: session});
    }
    const reply = await running; assert.ifError(fixtureFailure); assert.equal(reply.type, 'wstyle.result', JSON.stringify(reply));
    const sent = requests.slice(before); assert.equal(sent.length, 1, `${phase}: editorial calls must not retry`);
    assert.equal(sent[0].url, '/v1/chat/completions'); assert.equal(sent[0].body.stream, false);
    assert(!sent[0].body.tools?.length, 'Editorial helpers must not receive execution tools');
    assert.equal(sent[0].body.messages.length, 2, 'Editorial helpers receive only their dedicated system and explicit-source JSON');
    assert(!JSON.stringify(sent[0].body.messages).includes('HISTORY_EXCLUSION_SENTINEL'), 'Chat history must stay outside editorial requests');
    const limit = sent[0].body.max_tokens ?? sent[0].body.max_completion_tokens;
    assert.equal(limit, 6144, `Extraction output must use its own limit, not the ordinary model's ${configuration.models[0].max_tokens}`);
    assert.equal(reply.success, phase === 'bounded', JSON.stringify(reply));
    const card = path.join(app, `.reverie/wstyles/${phase}.md`);
    assert.equal(fs.existsSync(card), phase === 'bounded', `${phase} committed an invalid card`);
    if (phase === 'bounded') {assert.equal(reply.data.enabled, false); assert.equal(reply.data.card.id, phase);}
    else {
      const started = bridge.events.slice(eventStart).map(item => item.event).find(item => item?.type === 'wstyle.started');
      assert(started?.diagnostics_path, `Missing ${phase} diagnostics identity`);
      const failure = JSON.parse(fs.readFileSync(path.join(started.diagnostics_path, 'failure.json')));
      assert.equal(typeof failure.error, 'string'); assert(failure.error.length > 0); save(`${phase}-failure-readback.json`, failure);
    }
    assert.deepEqual(fs.readFileSync(samplePath), Buffer.from(sample));
    assert.deepEqual(fs.readFileSync(configPath), configBytes, 'Helper limits must not alter ordinary configuration');
    checks.push(phase);
  }
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  save('report.json', {passed: true, checks, requests: requests.length, exit, executable_sha256: sha(executable),
    scope: 'Windows release SDK and deterministic HTTP; extraction limit, no retries, complete output, cancellation, source/config bytes and failure diagnostics. Native tests cover the 60-second upper bound and total input limit; no external service or review/GUI certification.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {
  if (bridge) {save('events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
