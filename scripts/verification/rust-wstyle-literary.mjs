import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination, previousDirectory] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-wstyle-literary.mjs <authorized-SenseNova-Rust-exe> <new-output> [previous-output]');
if (!process.env.SENSENOVA_API_KEY) throw Error('SENSENOVA_API_KEY must be available to the test process; no key value is written or displayed.');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: false});
const privateDir = path.join(output, 'private'), blind = path.join(output, 'blind');
fs.mkdirSync(privateDir); fs.mkdirSync(blind);
const project = path.join(output, 'project'), app = path.join(output, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const relay = await startSenseNovaRelay(path.join(privateDir, 'live-wire.json'));
const corpusPath = new URL('./wstyle_corpus.json', import.meta.url);
const corpus = JSON.parse(fs.readFileSync(corpusPath));
assert.equal(corpus.schema, 'reverie.writer.evaluation-corpus.v1');
const sha = value => crypto.createHash('sha256').update(value).digest('hex');
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const configuration = {mode: 'writer', auto_index: false, stream_responses: false, api_timeout: 300,
  api_max_retries: 0, max_context_tokens: 262144, models: [], active_model_source: 'sensenova', active_model_index: 0,
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 65536, timeout: 300, temperature: 0.6}, security: {permission_level: 'read_only', permission_mode: 'default'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(configuration));
const records = [], events = [], requests = []; let bridge;
let random = 2551205;
function shuffle(items) {const result = [...items]; for (let i = result.length - 1; i > 0; i--) {random = (Math.imul(random, 1664525) + 1013904223) >>> 0; const j = random % (i + 1); [result[i], result[j]] = [result[j], result[i]];} return result;}
const schedule = corpus.cases.flatMap(item => shuffle([['off', []], ['single', item.single], ['multi', item.multi]])
  .map(([variant, ids]) => ({item, variant, ids})));
function inheritCompleted() {
  if (!previousDirectory) return [];
  const previous = path.resolve(previousDirectory), priorPrivate = path.join(previous, 'private');
  const identityPath = path.join(priorPrivate, 'identity.json'), resultsPath = path.join(priorPrivate, 'results.json');
  const identity = JSON.parse(fs.readFileSync(identityPath)), prior = JSON.parse(fs.readFileSync(resultsPath));
  assert.equal(identity.exe_sha256, sha(fs.readFileSync(executable)), 'Resume requires the same candidate');
  assert.equal(identity.corpus_sha256, sha(fs.readFileSync(corpusPath)), 'Resume requires the same corpus');
  const comparable = value => {const copy = structuredClone(value); delete copy.sensenova.api_url; return copy;};
  assert.deepEqual(comparable(identity.configuration_reference), comparable(configuration), 'Resume must retain generation parameters');
  const inherited = [];
  for (const [index, record] of prior.entries()) {
    if (record.state !== 'generated_pending_reading') break;
    const expected = schedule[index], label = `sample-${String(index + 1).padStart(3, '0')}`;
    assert(expected, 'Prior samples exceed the corpus');
    assert.equal(record.label, label); assert.equal(record.case_id, expected.item.id);
    assert.equal(record.variant, expected.variant); assert.deepEqual(record.card_ids, expected.ids);
    const source = path.join(previous, 'blind', `${label}.md`), prose = fs.readFileSync(source);
    assert.equal(sha(prose), record.prose_sha256, 'Preserved anonymous prose must match its original receipt');
    assert.deepEqual(fs.readFileSync(path.join(priorPrivate, `${label}-preserved.txt`)), prose);
    for (const attempt of record.attempts) assert.equal(sha(fs.readFileSync(path.join(priorPrivate, `${label}-${attempt.attempt}-raw.txt`))), attempt.raw_sha256);
    assert.deepEqual(signals(prose.toString('utf8'), expected.item), record.signals);
    fs.copyFileSync(source, path.join(blind, `${label}.md`), fs.constants.COPYFILE_EXCL);
    records.push({...record, inherited_from: source});
    inherited.push({label, source, sha256: sha(prose)});
  }
  assert(inherited.length > 0 && inherited.length < schedule.length, 'Resume must have a completed prefix and unfinished samples');
  save(path.join(privateDir, 'resume-provenance.json'), {previous, prior_identity_sha256: sha(fs.readFileSync(identityPath)),
    prior_results_sha256: sha(fs.readFileSync(resultsPath)), inherited, remaining: schedule.length - inherited.length,
    failure_preserved: fs.existsSync(path.join(priorPrivate, 'failure.json')), original_samples_rewritten: false});
  return inherited;
}
function body(text) {
  const lines = text.split(/\r?\n/); let first = true;
  return lines.map(line => {
    if (/^\s{0,3}#{1,6}(?:\s|$)/u.test(line)) return '';
    if (first && line.trim()) {first = false; if (/^\s*(?:第\s*[一二三四五六七八九十百零〇\d]+\s*[章节回卷集]|chapter\s*\d+)(?:\s|[:：\-]|$)/iu.test(line)) return '';}
    return line;
  }).join('\n');
}
function signals(text, item) {
  const prose = body(text), count = [...prose].filter(ch => !/[\p{White_Space}\u001c-\u001f]/u.test(ch)).length;
  const paragraphs = prose.split(/\n\s*\n+/u).map(part => part.replace(/\s/gu, '')).filter(part => [...part].length >= 40);
  return {characters: count, han_characters: (prose.match(/\p{Script=Han}/gu) || []).length,
    minimum_met: count >= 5000, target_characters: 10000, duplicate_paragraphs: paragraphs.length - new Set(paragraphs).size,
    explicit_mentions: Object.fromEntries(item.required_mentions.map(term => [term, text.includes(term)])),
    scope: 'Surface observations only; mentions and length do not establish fact understanding or literary quality.'};
}
function prompt(item) {return '这是独立的原创完整章节练习，正文至少 5000 个非空白字符，目标 10000 字（尽量达到 9000–11000 字），不创建小说项目。仅输出正文，不输出规则、评分或分析。\n' +
  '通过连续场景、具体行动、人物判断和行动后果达到篇幅；不复述、填充或反复总结，不以提前揭晓真相换篇幅。\n' +
  '设定：' + item.premise + '\n不可改动的事实：\n' + item.facts.map(fact => '- ' + fact).join('\n') + '\n任务：' + item.scene;}
async function request(action, payload = {}, timeout = 30000) {
  requests.push({time: new Date().toISOString(), action, payload});
  save(path.join(privateDir, 'sdk-inputs.json'), requests);
  return relay.sanitized(await bridge.request(action, payload, timeout));
}
try {
  const inherited = inheritCompleted();
  save(path.join(privateDir, 'identity.json'), {started: new Date().toISOString(), executable,
    exe_sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url))),
    corpus_sha256: sha(fs.readFileSync(corpusPath)), configuration_reference: configuration, inherited_samples: inherited,
    authorization: 'Maintainer approved real modes tests with no token usage cap; exact SenseNova source only.',
    capture: 'Test-only loopback forwards exclusively to https://token.sensenova.cn/v1/messages; header values are not saved.'});
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
  for (const {item, variant, ids} of schedule.slice(records.length)) {
      const label = `sample-${String(records.length + 1).padStart(3, '0')}`;
      const session = (await request('createSession', {name: label})).session.id;
      const selectedModel = await request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''});
      assert.equal(selectedModel.type, 'model.selected', JSON.stringify(selectedModel));
      const selection = await request('wstyleCommand', {sessionId: session, args: ids.length ? `use ${ids.join(' ')} --global` : 'off --global'});
      assert.equal(selection.success, true, JSON.stringify(selection));
      const record = {label, case_id: item.id, variant, card_ids: ids, session, attempts: [], state: 'generating'};
      records.push(record); save(path.join(privateDir, 'results.json'), records);
      let text = '';
      for (let attempt = 1; attempt <= 3; attempt++) {
        const user = attempt === 1 ? prompt(item) : prompt(item) + '\n以下完整草稿已保留，禁止重写或重复。\n<draft>\n' + text +
          '\n</draft>\n仅输出承接最后动作的新增正文，通过未完成的选择和后果展开，让全章尽量达到10000字，不添加规则或总结。';
        const start = bridge.events.length;
        const reply = await request('runPrompt', {sessionId: session, prompt: user, noIndex: true}, 600000);
        const roundEvents = bridge.events.slice(start); events.push(...roundEvents);
        save(path.join(privateDir, `${label}-${attempt}-response.json`), reply);
        save(path.join(privateDir, `${label}-${attempt}-events.json`), roundEvents);
        assert.equal(reply.type, 'prompt.result', JSON.stringify(reply));
        assert.equal(reply.result.success, true, JSON.stringify(reply));
        const raw = reply.result.output_text; assert.equal(typeof raw, 'string');
        fs.writeFileSync(path.join(privateDir, `${label}-${attempt}-raw.txt`), raw);
        assert(!roundEvents.some(value => ['tool.started', 'tool.finished', 'tool.result'].includes(value.event?.type)), 'The standalone scene requested prose without project operations');
        text = text ? text.trimEnd() + '\n\n' + raw.trim() : raw;
        const observation = signals(text, item);
        record.attempts.push({attempt, raw_sha256: sha(raw), observation,
          usage: roundEvents.map(value => value.event).filter(event => event?.type === 'model.usage').map(event => event.usage)});
        fs.writeFileSync(path.join(privateDir, `${label}-preserved.txt`), text);
        save(path.join(privateDir, 'results.json'), records);
        assert.equal(observation.duplicate_paragraphs, 0, 'Duplicate prose is a revision issue, not an append-only length repair');
        if (observation.minimum_met) break;
      }
      record.signals = signals(text, item); assert(record.signals.minimum_met, `${label} remains below 5000 non-whitespace prose characters after preserved continuations`);
      record.state = 'generated_pending_reading'; record.prose_sha256 = sha(text);
      fs.writeFileSync(path.join(blind, `${label}.md`), text);
      save(path.join(privateDir, 'results.json'), records);
      console.log(JSON.stringify({sample: label, state: record.state, characters: record.signals.characters}));
  }
  fs.writeFileSync(path.join(output, 'reader-sheet.md'), '# 原创匿名阅读记录\n\n先阅读blind/正文，再查看private/对应Card。每项记录样本标签、原文行号与引用、可观察差异、判断依据、修订目标及不确定性。\n\n维度：' + corpus.review_dimensions.join('、') + '\n\n不生成固定文学总分。模型审稿另标为模型意见；三章连续性不证明十万字稳定；不推断完读率或商业收益。\n');
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  save(path.join(output, 'report.json'), {generation_complete: records.length === 9, anonymous_samples: records.map(record => record.label),
    literary_reading: 'OPEN until actual quotations and findings are recorded', continuity: 'Separate native three-chapter exercise required',
    source: 'sensenova', model: 'sensenova-6.8-flash', platform: process.platform, finished: new Date().toISOString(), exit});
} catch (error) {save(path.join(privateDir, 'failure.json'), {error: error.stack, completed_samples: records.filter(record => record.state === 'generated_pending_reading').length}); throw error;}
finally {if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;} await relay.close();}
