import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-writer-live-continuity.mjs <authorized-SenseNova-Rust-exe> <new-output>');
if (!process.env.SENSENOVA_API_KEY) throw Error('The named environment reference must be available; no key value is logged.');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: false});
const project = path.join(output, 'project'), app = path.join(output, 'app'), evidence = path.join(output, 'evidence');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true}); fs.mkdirSync(evidence);
const relay = await startSenseNovaRelay(path.join(evidence, 'live-wire.json'));
const corpusPath = new URL('./wstyle_corpus.json', import.meta.url), corpus = JSON.parse(fs.readFileSync(corpusPath));
const item = corpus.cases.find(item => item.chapters), id = 'water-station-native';
const sha = value => crypto.createHash('sha256').update(value).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(evidence, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const statePath = path.join(project, `novels/${id}/tracking/state.json`), chapterHashes = [];
const config = {mode: 'writer', auto_index: false, stream_responses: false, api_timeout: 300, api_max_retries: 0,
  max_context_tokens: 262144, models: [], active_model_source: 'sensenova', active_model_index: 0,
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 65536, timeout: 300, temperature: 0.6}, security: {permission_mode: 'full_access', permission_level: 'workspace_write'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(config));
let bridge, session;
async function request(action, payload = {}, timeout = 30000) {return relay.sanitized(await bridge.request(action, payload, timeout));}
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready; await request('initialize', {projectRoot: project});
  if (!session) {
    session = (await request('createSession', {name: 'Original three-chapter continuity'})).session.id;
    assert.equal((await request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''})).type, 'model.selected');
  }
}
async function close(label) {
  if (!bridge) return; save(`events-${label}.json`, bridge.events);
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0); bridge = undefined;
}
function readback(chapter) {
  const raw = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e',
    'import fs from "node:fs";const s=JSON.parse(fs.readFileSync(process.argv[1],"utf8"));console.log(JSON.stringify(s));', statePath], {encoding: 'utf8'}));
  assert.equal(raw.novel_id, id); assert.equal(raw.completed_chapters, chapter);
  assert.equal(raw.chapter_target_chars, 10000); assert.equal(raw.chapter_minimum_chars, 3000);
  assert.equal(raw.chapter_maximum_chars, 20000);
  const reader = path.join(project, `novel/${id}`), managed = path.join(project, `novels/${id}`);
  for (let index = 1; index <= chapter; index++) {
    const suffix = String(index).padStart(4, '0'), md = fs.readFileSync(path.join(managed, `chapters/chapter-${suffix}.md`));
    const record = raw.chapters[String(index)]; assert.equal(record.sha256, sha(md));
    assert(record.chars >= 5000); assert(record.chars <= 20000); // Literary sample contract.
    assert.equal(typeof record.han_chars, 'number');
    if (chapterHashes[index - 1]) assert.equal(sha(md), chapterHashes[index - 1], 'A later style change must not rewrite earlier chapters');
    else chapterHashes.push(sha(md));
    const prose = md.toString('utf8').split('\n').slice(2).join('\n').trimEnd();
    assert(fs.readFileSync(path.join(reader, `chapter-${suffix}.txt`), 'utf8').includes(prose));
    assert(fs.readFileSync(path.join(reader, 'manuscript.txt'), 'utf8').includes(prose));
    const card = JSON.parse(fs.readFileSync(path.join(managed, `control-cards/chapter-${suffix}.json`)));
    assert.equal(card.chapter, index); assert(Array.isArray(record.wstyle_segments));
  }
  save(`chapter-${chapter}-independent-state.json`, raw); return raw;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), corpus_sha256: sha(fs.readFileSync(corpusPath)), config});
  await start();
  for (let index = 1; index <= item.chapters.length; index++) {
    const chapter = item.chapters[index - 1], cards = index < 3 ? item.multi : ['commercial-serial-engagement'];
    const selection = await request('wstyleCommand', {sessionId: session, args: `use ${cards.join(' ')} --global`}); assert.equal(selection.success, true, JSON.stringify(selection));
    const prompt = (index === 1 ? `这是获授权的隔离创作验收。创建原生小说项目 novel_id=${id}，标题“复课之前”，明确为30000字中篇练习，共3章，每章目标10000非空白字符，原生提交硬下限3000、上限20000；本次文学验收每章至少5000字。保留原始brief并配置完整五份设定文档。` : `继续原生项目 ${id}，从磁盘context/status恢复，不重建或覆盖先前原文。`) +
      `\n原始设定：${item.premise}\n不可变事实：\n${item.facts.map(fact => '- ' + fact).join('\n')}\n` +
      `全三章规划：${JSON.stringify(item.chapters)}\n本轮仅完成第${index}章“${chapter.title}”。章节大纲：${chapter.outline}\n关系推进：${chapter.relationship}\n` +
      '先通过serial_novel准备合法完整控制卡，再写完整原创正文并通过原生commit_chapter提交；长度不足仅append_content，其他缺陷完整修订，三次失败后实质重整控制卡。不要填充或复制前文，不提前写下一章。不要用自述、Token预算或工具成功代替磁盘正文。当前轮结束于本章实际提交并审计，未满足总目标时不complete。';
    const reply = await request('runPrompt', {sessionId: session, prompt, noIndex: true}, 900000);
    save(`chapter-${index}-reply.json`, reply); save(`chapter-${index}-events.json`, bridge.events);
    assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true, JSON.stringify(reply));
    readback(index);
    console.log(JSON.stringify({chapter: index, state: 'disk_committed_pending_literary_reading'}));
    await close(`chapter-${index}`); await start();
    readback(index);
  }
  const auditReply = await request('runPrompt', {sessionId: session, noIndex: true,
    prompt: `只调用serial_novel audit检查项目${id}，按原始数据返回实际mismatches和blocking_issues；不生成、修改或补章，不用自述代替工具。`}, 300000);
  save('audit-reply.json', auditReply); assert.equal(auditReply.result.success, true, JSON.stringify(auditReply));
  const stored = await request('getSession', {sessionId: session}); save('session-readback.json', stored);
  const tools = stored.session.messages.filter(message => message.role === 'tool' && message.name === 'serial_novel');
  const audit = tools.map(message => {try {return JSON.parse(message.content);} catch {return null;}}).filter(result => result?.data?.mismatches).at(-1);
  assert(audit, 'An actual native audit result must be present'); assert.equal(audit.data.mismatches.length, 0);
  save('actual-native-audit.json', audit);
  await close('final');
  fs.writeFileSync(path.join(output, 'reading-required.md'), '# 三章实际原文待阅读\n\n按novel/中的逐章TXT核对语言、人物目标、因果、情绪、节奏与既定事实；逐条引用真实行号。第三章切换Card，前两章哈希不变。机械审计通过不代表语义连续性。三章不证明十万字稳定，不推断商业效果。\n');
  save('report.json', {native_chapters: 3, restart_readbacks: 3, source: 'sensenova', model: 'sensenova-6.8-flash',
    hashes: chapterHashes, literary_reading: 'OPEN', long_novel_stability: 'Not established by three chapters', finished: new Date().toISOString()});
} catch (error) {save('failure.json', {error: error.stack, verified_chapters: chapterHashes.length}); throw error;}
finally {if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;} await relay.close();}
