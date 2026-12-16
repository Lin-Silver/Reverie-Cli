import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-wstyle-corpus-smoke.mjs <Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true}); const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const corpusFile = new URL('./wstyle_corpus.json', import.meta.url);
const corpus = JSON.parse(fs.readFileSync(corpusFile)); assert.equal(corpus.schema, 'reverie.writer.evaluation-corpus.v1');
const sha = value => crypto.createHash('sha256').update(value).digest('hex');
const requests = [], checks = [], plan = [];
let bridge, active, fixtureFailure;
let refreshCard, refreshRound = 0;
const save = (name, data) => fs.writeFileSync(path.join(root, name), JSON.stringify(data, null, 2));
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw); requests.push({case: active.case, variant: active.variant, ids: active.ids, body}); save('requests.json', requests);
    let message = {role: 'assistant', content: 'CORPUS_FIXTURE_ONLY: request captured; no literary sample generated.'};
    if (active.variant === 'same-turn-refresh' && ++refreshRound === 1) {
      assert(system(body).includes('WSTYLE_SAME_TURN_OLD'));
      assert(body.tools.some(tool => tool.function.name === 'serial_novel'));
      fs.writeFileSync(refreshCard, fs.readFileSync(refreshCard, 'utf8').replace('WSTYLE_SAME_TURN_OLD', 'WSTYLE_SAME_TURN_NEW'));
      message = {role: 'assistant', content: null, tool_calls: [{id: 'same-turn-style-refresh', type: 'function',
        function: {name: 'serial_novel', arguments: '{"action":"status"}'}}]};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'writer', auto_index: false, stream_responses: false,
  active_model_source: 'standard', active_model_index: 0, api_max_retries: 0, max_context_tokens: 128000,
  models: [{profile_id: 'corpus-fixture', model: 'corpus-fixture', provider: 'openai-chat', tool_calling: false,
    max_output_tokens: 32000, max_tokens: 32000, max_context_tokens: 128000, temperature: 0.7,
    base_url: `http://127.0.0.1:${server.address().port}/v1`}]}));
async function request(action, payload = {}) {const reply = await bridge.request(action, payload, 30000); assert.ifError(fixtureFailure); return reply;}
async function start() {bridge = startBridge(executable, project, app); await bridge.ready; await request('initialize', {projectRoot: project});}
async function close() {if (!bridge) return; await request('shutdown'); assert.equal((await bridge.closed).code, 0); bridge = undefined;}
function scenePrompt(item) {
  return '这是独立的原创完整章节练习，正文至少 5000 个非空白字符，目标 10000 字（尽量达到 9000–11000 字），不创建小说项目。仅输出正文，不输出规则、评分或分析。\n' +
    '通过连续场景、具体行动、人物判断和行动后果达到篇幅；不复述、填充或反复总结，不以提前揭晓真相换篇幅。\n' +
    '设定：' + item.premise + '\n不可改动的事实：\n' + item.facts.map(fact => '- ' + fact).join('\n') + '\n任务：' + item.scene;
}
function system(body) {return body.messages.filter(message => message.role === 'system').map(message => message.content).join('\n');}
function creative(body) {
  const content = system(body), prefix = '## WStyle creative preferences';
  const start = content.indexOf(prefix);
  if (start === -1) return {cards: []};
  assert.equal(content.indexOf(prefix, start + prefix.length), -1, 'Historical style System snapshots must not accumulate');
  const data = content.slice(content.indexOf('\n{', start) + 1).split('\nEnd of creative data.')[0];
  return JSON.parse(data);
}
function parameters(body) {return Object.fromEntries(['model', 'temperature', 'top_p', 'max_tokens', 'max_completion_tokens', 'stream'].filter(key => key in body).map(key => [key, body[key]]));}
try {
  await start(); const savedParams = [];
  for (const item of corpus.cases) {
    const prompt = scenePrompt(item); let expectedParams;
    for (const [variant, ids] of [['off', []], ['single', item.single], ['multi', item.multi]]) {
      active = {case: item.id, variant, ids};
      const session = (await request('createSession', {name: `Corpus ${item.id} ${variant}`})).session.id;
      const before = requests.length;
      const selected = await request('wstyleCommand', {sessionId: session, args: ids.length ? `use ${ids.join(' ')} --global` : 'off --global'});
      assert.equal(selected.success, true, JSON.stringify(selected)); assert.equal(requests.length, before, 'Offline selection must not call a Provider');
      const reply = await request('runPrompt', {sessionId: session, prompt, noIndex: true});
      assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true, JSON.stringify(reply));
      assert.equal(requests.length, before + 1);
      const sent = requests.at(-1).body;
      assert.deepEqual(creative(sent).cards.map(card => card.id), ids);
      assert.equal(sent.messages.findLast(message => message.role === 'user').content, prompt);
      assert(!sent.tools?.length, 'This standalone corpus fixture disables model execution tools');
      expectedParams ??= parameters(sent); assert.deepEqual(parameters(sent), expectedParams);
      assert.equal(sent.max_tokens ?? sent.max_completion_tokens, 32000, 'Ordinary generation must retain its long-form budget');
      plan.push({case_id: item.id, variant, card_ids: ids, prompt, prompt_sha256: sha(prompt),
        system_sha256: sha(system(sent)), parameters: parameters(sent), state: 'protocol_captured_no_literary_sample'});
    }
    savedParams.push(expectedParams); checks.push(`${item.id}: off/single/multi actual Rust requests use identical prompt/parameters and current ordered Cards`);
  }
  assert(savedParams.every(item => JSON.stringify(item) === JSON.stringify(savedParams[0])));
  const last = requests.at(-1), card = path.join(app, '.reverie/wstyles/commercial-serial-engagement.md');
  const original = fs.readFileSync(card); fs.appendFileSync(card, '\n当前请求失效标记：新增场景观察。\n');
  const session = (await request('createSession', {name: 'Refresh and restart'})).session.id;
  await request('runPrompt', {sessionId: session, prompt: 'Inspect the current creative preferences only.', noIndex: true});
  assert(system(requests.at(-1).body).includes('当前请求失效标记')); assert.notEqual(sha(system(last.body)), sha(system(requests.at(-1).body)));
  await close(); await start();
  await request('runPrompt', {sessionId: session, prompt: 'Check the preserved selection after restart.', noIndex: true});
  assert(system(requests.at(-1).body).includes('当前请求失效标记'));
  fs.unlinkSync(card);
  await request('runPrompt', {sessionId: session, prompt: 'Report the current available creative preferences.', noIndex: true});
  assert(!creative(requests.at(-1).body).cards.some(item => item.id === 'commercial-serial-engagement'));
  await close(); await start();
  assert(!fs.existsSync(card), 'A deleted bundled Card must stay deleted after restart');
  fs.writeFileSync(path.join(root, 'original-commercial-card.md'), original);
  checks.push('Card edit invalidates next request; selection survives Rust restart; deleted built-in stays absent');
  const added = await request('addStandardModel', {model: {model: 'corpus-tools-fixture', provider: 'openai-chat',
    tool_calling: true, base_url: `http://127.0.0.1:${server.address().port}/v1`, max_tokens: 32000}});
  const refreshSession = (await request('createSession', {name: 'Style changes within one native tool turn'})).session.id;
  assert.equal((await request('selectModel', {sessionId: refreshSession, source: 'standard', modelId: 'corpus-tools-fixture', profileId: added.profile_id})).type, 'model.selected');
  assert.equal((await request('wstyleCommand', {sessionId: refreshSession, args: 'use delicate-prose --global'})).success, true);
  refreshCard = path.join(app, '.reverie/wstyles/delicate-prose.md');
  fs.appendFileSync(refreshCard, '\nWSTYLE_SAME_TURN_OLD\n');
  active = {case: 'per-request-refresh', variant: 'same-turn-refresh', ids: ['delicate-prose']};
  const refreshStart = requests.length;
  const refreshed = await request('runPrompt', {sessionId: refreshSession, prompt: 'Read native Writer status once, then report the current preferences.', noIndex: true});
  assert.equal(refreshed.result.success, true, JSON.stringify(refreshed));
  assert.equal(requests.length, refreshStart + 2);
  const current = requests.at(-1).body;
  assert(system(current).includes('WSTYLE_SAME_TURN_NEW'));
  assert(!system(current).includes('WSTYLE_SAME_TURN_OLD'));
  assert.deepEqual(creative(current).cards.map(item => item.id), ['delicate-prose']);
  checks.push('A Card changed after the first request is refreshed before the next Provider request in the same native tool turn');
  await close(); save('corpus-plan.json', {origin: corpus.origin, corpus_sha256: sha(fs.readFileSync(corpusFile)), cases: plan,
    continuity: corpus.cases.find(item => item.chapters)?.chapters, review_dimensions: corpus.review_dimensions, limitations: corpus.limitations});
  fs.writeFileSync(path.join(root, 'reader-sheet.md'), '# 文学验收待真实生成\n\n本次仅捕获真实 Rust 请求，没有生成或评分文学样本。后续同模型参数按 corpus-plan.json 生成匿名正文，每篇至少5000非空白字符，目标10000；阅读后逐项引用原文行号、人物、因果、情绪、节奏和连续性。三章练习不证明十万字稳定；模型审稿须标为模型意见。\n');
  save('report.json', {passed: true, checks, requests: requests.length, executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), time: new Date().toISOString(),
    literary_acceptance: 'OPEN: deterministic loopback proves request wiring, never literary quality; no live Provider or Python backend used.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, root}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {if (bridge) {bridge.child.stdin.end(); await bridge.closed;} server.closeAllConnections(); await new Promise(resolve => server.close(resolve));}
