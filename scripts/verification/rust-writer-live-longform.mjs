import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination, previousDirectory] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-writer-live-longform.mjs <authorized-SenseNova-Rust-exe> <new-output> [explicit-previous-output]');
if (!process.env.SENSENOVA_API_KEY) throw Error('The authorized named environment reference is required.');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const prior = previousDirectory ? path.resolve(previousDirectory) : null;
const previousIdentity = prior ? JSON.parse(fs.readFileSync(path.join(prior, 'evidence/identity.json'))) : null;
const project = previousIdentity?.project || path.join(prior || output, 'project');
const app = previousIdentity?.app || path.join(prior || output, 'app'), evidence = path.join(output, 'evidence');
if (!prior) {fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});}
fs.mkdirSync(evidence);
const id = 'water-station-longform', statePath = path.join(project, `novels/${id}/tracking/state.json`);
const corpusPath = new URL('./wstyle_corpus.json', import.meta.url);
const setting = JSON.parse(fs.readFileSync(corpusPath)).cases.find(item => item.id === 'gl-water-station');
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
if (previousIdentity) assert.equal(previousIdentity.exe_sha256, sha(fs.readFileSync(executable)), 'Resume must use the exact original candidate');
const originalConfig = prior ? fs.readFileSync(path.join(app, '.reverie/config.json')) : null;
const baseline = prior ? JSON.parse(fs.readFileSync(statePath)) : null;
const preserved = [];
if (prior) {
  assert.equal(baseline.novel_id, id); assert.equal(baseline.target_chars, 100000);
  assert.equal(baseline.chapter_target_chars, 10000);
  if (baseline.chapter_maximum_chars === undefined) assert.equal(baseline.chapter_minimum_chars, 5000);
  else { assert.equal(baseline.chapter_minimum_chars, 3000); assert.equal(baseline.chapter_maximum_chars, 20000); }
  for (const relativeRoot of [`novels/${id}`, `novel/${id}`]) {
    for (const name of fs.readdirSync(path.join(project, relativeRoot), {recursive: true})) {
      const relative = path.join(relativeRoot, name), source = path.join(project, relative);
      if (!fs.lstatSync(source).isFile()) continue;
      const target = path.join(output, 'before', relative); fs.mkdirSync(path.dirname(target), {recursive: true});
      fs.copyFileSync(source, target, fs.constants.COPYFILE_EXCL); preserved.push({relative, sha256: sha(fs.readFileSync(source))});
    }
  }
}
const relay = await startSenseNovaRelay(path.join(evidence, 'live-wire.json'));
const save = (name, value) => fs.writeFileSync(path.join(evidence, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const config = {mode: 'writer', auto_index: false, stream_responses: false, api_timeout: 300, api_max_retries: 0,
  max_context_tokens: 262144, models: [], active_model_source: 'sensenova', active_model_index: 0,
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 32768, timeout: 300, temperature: 0.6},
  security: {permission_mode: 'full_access', permission_level: 'workspace_write'}};
const runtimeConfig = Buffer.from(JSON.stringify(config)); fs.writeFileSync(path.join(app, '.reverie/config.json'), runtimeConfig);
const arc = [
  '夜班核对停水名单，备用绳断。两人先通知高处住户，再分工保住剩余供水；决定须有当夜的实际代价。',
  '住户时间记录与玻璃柜原件对照，纠正登记顺序造成的误会；只另写说明，不能改原件。',
  '新绳恢复手泵，夜校在临时供水安排下尝试复课；建立可以执行的共同核对制度。',
  '夜校的实际排课与泵站轮值发生资源冲突；双方各自争取职业目标，不能让一人无条件牺牲。',
  '沿供水路线逐点核对，发现名单外的具体需求；解决眼前问题，新的记录仍须可追溯。',
  '早前说明被第三人误读，两人分别承担解释与修正的成本；不能凭空安排全知恶人。',
  '根据已有线索设计一次有边界的复测，先区分假设与结果；失败或有限成功应真实改变后续行动。',
  '夜校的一次具体课堂与泵站的新轮值互相影响，人物在不同关系中显露能力与局限。',
  '旧故障的证据逐步闭合。人物面对自身先前判断的责任，提供有来处的证明与补救。',
  '在一场可以执行的协调中争取长期方案；承诺需要人员、时间、物资与能承担的例外。',
  '实际试行长期方案，出现从前面选择自然产生的困难；保留已获得的信任，不重复制造同一误会。',
  '回收供水与复课两条职业主线，以已铺垫的行动解决主要冲突；情感承诺应有互相选择的依据。',
];
const hashes = [], rounds = [], exits = [], sessions = [];
if (baseline) for (const record of Object.values(baseline.chapters).sort((a, b) => a.chapter - b.chapter)) hashes.push(record.sha256);
let bridge, session;
async function request(action, payload = {}, timeout = 30000) {
  return relay.sanitized(await bridge.request(action, payload, timeout));
}
async function start() {
  const calls = relay.records.length;
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
  assert.equal(relay.records.length, calls, 'Cold start must not invoke Provider or replay a chapter');
  if (!session) {
    session = (await request('createSession', {name: 'Original full-length pumping-station novel'})).session.id;
    sessions.push(session);
    assert.equal((await request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''})).type, 'model.selected');
  }
}
async function close(label) {
  if (!bridge) return;
  save(`events-${label}.json`, bridge.events);
  await request('shutdown'); const exit = await bridge.closed; exits.push(exit);
  assert.equal(exit.code, 0); bridge = undefined;
}
function readback(label) {
  const script = 'import fs from "node:fs";import crypto from "node:crypto";const r=process.argv[1],s=JSON.parse(fs.readFileSync(r+"/tracking/state.json","utf8"));' +
    'const h=b=>crypto.createHash("sha256").update(b).digest("hex");const c=Object.values(s.chapters).sort((a,b)=>a.chapter-b.chapter).map(x=>{' +
    'const b=fs.readFileSync(r+"/"+x.path);const prose=b.toString("utf8").split("\\n").slice(2).join("\\n").trimEnd();' +
    'return {chapter:x.chapter,sha256:h(b),prose,chars:[...prose].filter(c=>!/[\\p{White_Space}\\u001c-\\u001f]/u.test(c)).length};});console.log(JSON.stringify({state:s,chapters:c}));';
  const actual = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, path.join(project, 'novels', id)], {encoding: 'utf8', maxBuffer: 16 * 1024 * 1024}));
  assert.equal(actual.state.novel_id, id); assert(actual.state.target_chars >= 100000);
  assert.equal(actual.state.chapter_target_chars, 10000);
  assert.equal(actual.state.chapter_minimum_chars, baseline ? baseline.chapter_minimum_chars : 3000);
  assert.equal(actual.state.chapter_maximum_chars, baseline ? baseline.chapter_maximum_chars : 20000);
  let total = 0;
  for (const [index, chapter] of actual.chapters.entries()) {
    assert.equal(chapter.chapter, index + 1); assert(chapter.chars >= 5000); // Literary sample contract.
    if (actual.state.chapter_maximum_chars !== undefined) assert(chapter.chars <= actual.state.chapter_maximum_chars);
    const record = actual.state.chapters[String(chapter.chapter)];
    assert.equal(record.sha256, chapter.sha256); assert.equal(record.chars, chapter.chars);
    if (hashes[index]) assert.equal(chapter.sha256, hashes[index], 'Later chapters and Card changes must preserve earlier prose');
    else hashes.push(chapter.sha256);
    const suffix = String(chapter.chapter).padStart(4, '0');
    assert(fs.readFileSync(path.join(project, `novel/${id}/chapter-${suffix}.txt`), 'utf8').includes(chapter.prose));
    assert(fs.readFileSync(path.join(project, `novel/${id}/manuscript.txt`), 'utf8').includes(chapter.prose));
    total += chapter.chars;
  }
  assert.equal(actual.state.total_chars, total); assert.equal(actual.state.completed_chapters, actual.chapters.length);
  save(`readback-${label}.json`, {state: actual.state, chapters: actual.chapters.map(({prose, ...record}) => record), independent_process: true});
  return actual.state;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), corpus_sha256: sha(fs.readFileSync(corpusPath)), config,
    project, app, previous_output: prior, preserved,
    continuation_strategy: prior ? 'Explicit fresh session per chapter after observed context-capacity failure; native project, old sessions, rejected drafts and original targets preserved' : 'Initial authorized native long-form run',
    authorization: 'Maintainer authorized original long-form SenseNova acceptance with no token cap',
    original_arc: arc, setting, original_user_reference_uploaded: false});
  await start();
  let previous = baseline ? readback('resume-baseline') : undefined;
  for (let chapter = (baseline?.completed_chapters || 0) + 1; chapter <= 24; chapter++) {
    const remaining = previous ? Math.max(0, previous.target_chars - previous.total_chars) : 100000;
    const ending = chapter >= 10 && remaining <= 12000;
    const continuationBeats = [
      '学校帮助者与备用值班人的实际培训；明确同意、工作时段、报酬和不能到场时的替代，不能把旧复盘场面再演一遍。',
      '按已经写好的名单执行一次新的联合演练；由培训后的人员实际承担责任，主角须交出一部分控制并观察一个具体错误如何被独立发现。',
      '一份实际报酬或材料账目出现不一致；分别核查原始签收与数量，不把当前证据外推为旧事件真相，解决新问题而不再次疏远。',
      '新一轮成人课程中的具体学习困难与供水轮值交叉；展示学生自主解题和维修员培养接班人的成本，让主角有各自可选择的生活。',
    ];
    const beat = ending ? arc.at(-1) + '本章须提供完整、可信的结局，不以悬而未决的主要冲突结束验收作品。'
      : prior ? continuationBeats[Math.min(chapter - baseline.completed_chapters - 1, continuationBeats.length - 1)]
        : arc[Math.min(chapter - 1, arc.length - 2)];
    const cards = chapter < 3 ? setting.multi : ['delicate-prose', 'commercial-serial-engagement'];
    assert.equal((await request('wstyleCommand', {sessionId: session, args: `use ${cards.join(' ')} --global`})).success, true);
    for (let attempt = 1; attempt <= 3; attempt++) {
      const setup = chapter === 1 && attempt === 1
        ? `创建原生长篇项目novel_id=${id}，标题“复课之前：水线”，总交付至少100000非空白字符，chapter_target_chars=10000，原生硬下限3000、上限20000；本次文学验收每章至少5000字。完整保存brief并配置五份设定文档。`
        : `从磁盘status/context恢复原生项目${id}，保留全部已提交正文、失败稿与恢复记录，不重建项目。`;
      const prompt = setup + `\n原创设定：${setting.premise}\n不可变事实：${setting.facts.join('\n')}\n全书方向：${arc.join('\n')}` +
        `\n本轮仅完成第${chapter}章，章节方向：${beat}。上次独立读回总字数${previous?.total_chars || 0}，全书尚缺${remaining}个非空白字符。` +
        `本章目标10000字${ending ? `，结局正文也必须使全书达到100000，当前至少需要${baseline && baseline.chapter_maximum_chars === undefined ? Math.max(5000, remaining) : Math.min(20000, Math.max(5000, remaining))}个非空白字符` : ''}。` +
        '\n先读取已提交章节记录与五份设定，准备合法控制卡，具体场景、人物选择和行动后果支撑篇幅，禁止重复填充、抄前章或提前消费后续高潮。' +
        '用serial_novel原生prepare/commit，保留summary、key_events、character_updates、relationship_updates、timeline_updates和伏笔回收。长度不足仅append_content，其他失败完整重写，三次失败必须实质重整控制卡，不能重置计数或重复同一卡。' +
        (prior ? '这是已知上下文容量失败后的明确续接，不删除旧session。先读pending_draft实际recovery_mode；第14章已因跨章64字符重复与长度不足要求full_rewrite，不能append。每次提交data.summary必须概括完整章，data.key_events和data.timeline_updates必须非空，记录实际事件而非计划，正文和标题不能带章节大纲或“第N章”创作指代。改变已经证明重复的结尾段落，不复制任何前章的承诺或主题总结。' : '') +
        '若此前尝试已有该章草稿，按实际native recovery_mode处理；不得写下一章。data.append_content必须是实际新增正文字符串，例如{"append_content":"新的场景正文"}，绝不是true/false；完整提交用{"content":"完整正文"}且省略append_content。不要写字面反斜杠n或转义引号到原文。' +
        '本章commit一旦成功，status核对实际chars/active_chapter及本章摘要等字段后立即结束；10000是章目标，不能在成功提交后又为补目标重新prepare或append。全书未达100000由后续新章承担；本次计划为结局时，应先写足明确所缺总量再提交。正文需实际落盘并audit，未达总目标不得complete。不得调用通用编辑、shell、浏览器、媒体或任意插件。';
      save(`chapter-${chapter}-attempt-${attempt}-prompt.json`, {prompt});
      const reply = await request('runPrompt', {sessionId: session, prompt, noIndex: true}, 1200000);
      save(`chapter-${chapter}-attempt-${attempt}-reply.json`, reply); save(`chapter-${chapter}-attempt-${attempt}-events.json`, bridge.events);
      rounds.push({chapter, attempt, type: reply.type, success: reply.result?.success, finished: new Date().toISOString()}); save('rounds.json', rounds);
      assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true, JSON.stringify(reply));
      const actual = readback(`chapter-${chapter}-attempt-${attempt}`);
      assert(actual.completed_chapters <= chapter, 'A chapter-only turn must not silently draft later chapters');
      if (actual.completed_chapters === chapter) {previous = actual; break;}
      assert(attempt < 3, 'Three bounded product turns did not commit the chapter; preserve failure for diagnosis');
    }
    console.log(JSON.stringify({chapter, total_chars: previous.total_chars, state: 'native_committed_reading_pending'}));
    await close(`chapter-${chapter}`); if (prior) session = undefined; await start(); readback(`restart-${chapter}`);
    if (previous.total_chars >= 100000 && previous.completed_chapters >= previous.planned_chapters) break;
    assert(chapter < 24, 'Bounded original novel run did not reach the unchanged delivery target');
  }
  const reply = await request('runPrompt', {sessionId: session, noIndex: true,
    prompt: `只对原生项目${id}依次执行audit与complete，核对实际磁盘正文、TXT、合并稿、总量和草稿。不得补写或改稿；任何blocking_issues必须如实返回，不能声称已完结。`}, 300000);
  save('completion-reply.json', reply); assert.equal(reply.result?.success, true, JSON.stringify(reply));
  const final = readback('final'); assert.equal(final.status, 'complete'); assert(final.total_chars >= 100000);
  save('session-readback.json', await request('getSession', {sessionId: session}));
  await close('final');
  save('report.json', {native_complete: true, chapters: final.completed_chapters, non_whitespace_characters: final.total_chars,
    chapter_hashes: hashes, restarts: exits.length, exits, live_requests: relay.records.length,
    sessions, previous_output: prior,
    literary_reading: 'OPEN until complete original text is read with continuity and quality findings', finished: new Date().toISOString()});
} catch (error) {save('failure.json', {error: error.stack, committed_chapter_hashes: hashes, rounds}); throw error;}
finally {
  if (bridge) {save('events-last.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  if (originalConfig) {
    const configPath = path.join(app, '.reverie/config.json');
    if (fs.readFileSync(configPath).equals(runtimeConfig)) fs.writeFileSync(configPath, originalConfig);
    else save('config-restore-conflict.json', {restored: false});
  }
  await relay.close();
}
