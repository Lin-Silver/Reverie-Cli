import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, previousDirectory, destination, contractPath, firstChapter = '1'] = process.argv.slice(2);
if (!destination) throw Error('Usage: node rust-writer-live-revision.mjs <Rust-exe> <three-chapter-output> <new-evidence> [explicit-revision-contract.json] [first-chapter]');
const startChapter = Number(firstChapter);
assert(Number.isInteger(startChapter) && startChapter >= 1 && startChapter <= 3);
const executable = path.resolve(binary), prior = path.resolve(previousDirectory), output = path.resolve(destination);
const revisionContract = contractPath ? JSON.parse(fs.readFileSync(path.resolve(contractPath), 'utf8')) : null;
if (revisionContract) {
  assert.equal(revisionContract.novel_id, 'water-station-native');
  assert.equal(revisionContract.chapters.length, 3);
  assert.equal(typeof revisionContract.shared, 'string');
  for (const chapter of revisionContract.chapters) assert.equal(typeof chapter, 'string');
}
fs.mkdirSync(output);
const project = path.join(prior, 'project'), app = path.join(prior, 'app'), novel = 'water-station-native';
const managed = path.join(project, 'novels', novel), reader = path.join(project, 'novel', novel);
const originalSession = JSON.parse(fs.readFileSync(path.join(prior, 'evidence/session-readback.json'))).session.id;
let session = originalSession;
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const originalConfig = fs.readFileSync(path.join(app, '.reverie/config.json')), configuration = JSON.parse(originalConfig);
const before = [];
for (const sourceRoot of [managed, reader]) {
  for (const name of fs.readdirSync(sourceRoot, {recursive: true})) {
    const source = path.join(sourceRoot, name); if (!fs.lstatSync(source).isFile()) continue;
    const relative = path.relative(project, source), target = path.join(output, 'before', relative);
    fs.mkdirSync(path.dirname(target), {recursive: true}); fs.copyFileSync(source, target, fs.constants.COPYFILE_EXCL);
    before.push({relative, sha256: sha(fs.readFileSync(source))});
  }
}
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
configuration.sensenova.api_url = relay.origin;
const runtimeConfig = Buffer.from(JSON.stringify(configuration)); fs.writeFileSync(path.join(app, '.reverie/config.json'), runtimeConfig);
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const notes = [
  'D0暴雨傍晚停。19:40两人在站开始核名单，19:50区域停电，手泵由唐望实际操作，19:55备用传动绳在她们面前确实断裂，停止供水；19:55之后只可用电池手电照明。两人决定先通知高处住户：谢雨迟19:58出门、20:35回站，唐望留站停机检查，不一人同时取远处绳。唐望发现来历不明焊补痕迹，只是待查线索；谢雨迟离站期间不知道，20:40她回来后唐望实际展示解释一次，双方此后才共享该知识。今晚不恢复手泵，不把临时铁丝当正常承压修复。新绳D2上午才到。夜校D2晚19:00复课；谢雨迟次日上午带回住户时间记录。以明确后果结束本夜分工，不急告白、不证明旧停水根因。',
  'D1上午08:00至10:00，谢雨迟带回的是D0本次停水住户原记录，标明发生/登记时间，不能叫“前天/三个月前同一夜”。玻璃柜中三个月前维修记录是另一历史事件，原件始终留柜，仅隔玻璃核读可见页，不能搬到桌上再一会儿说锁好。另写一份有日期、证据来源和两人签名的说明，留在独立资料夹，不改原件。D0已展示过焊补线索，因此她们可讨论，但仍不能证明旧根因或焊接者。手泵在D0断绳后全章停止，没人操作不能自己发泵声；电力恢复前只用日光/电池灯。夜校仍D2晚19:00，今天只做复课准备，不开复课课堂。结尾新绳仍未到，计划D2晨检验安装。',
  'D2上午09:00新绳到站，唐望检验/安装并实际操作手泵，谢雨迟记操作和出水观察；只有手在操作时才有抽水声，停手则停。D2下午17:00分送有限的七桶水，明确每户份额/签收，不能说足够全高区饮用，不把17时用水拖到“明早”却称“今晚够用”。谢雨迟18时去夜校准备、19时正式复课，此前两章未上过本次复课课。唐望继续调查旧停水未解原因，不能凭一片焊痕证明身份。原件仍在玻璃柜，说明在独立资料夹，两者不互换位置。可在21时后通过明确场景转场共同核对名单，约定保留一晚继续；两个职业目标保持独立，不突然告白。',
];
const exits = [], rounds = [], sessions = []; let bridge;
async function start() {
  const calls = relay.records.length; bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state'); assert.equal(relay.records.length, calls);
}
async function close(label) {
  save(`events-${label}.json`, bridge.events); await bridge.request('shutdown'); const exit = await bridge.closed;
  assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
function independentRead() {
  const script = 'import fs from "node:fs";import crypto from "node:crypto";const r=process.argv[1];' +
    'const s=JSON.parse(fs.readFileSync(r+"/novels/water-station-native/tracking/state.json"));' +
    'console.log(JSON.stringify({state:s,chapters:[1,2,3].map(chapter=>{const n=String(chapter).padStart(4,"0"),' +
    'md=fs.readFileSync(r+"/novels/water-station-native/chapters/chapter-"+n+".md"),txt=fs.readFileSync(r+"/novel/water-station-native/chapter-"+n+".txt","utf8");' +
    'return {chapter,sha256:crypto.createHash("sha256").update(md).digest("hex"),export_contains_prose:txt.includes(md.toString().split("\\n").slice(2).join("\\n").trimEnd())};})}));';
  return JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, project], {encoding: 'utf8'}));
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    driver_sha256: sha(fs.readFileSync(new URL(import.meta.url))), prior, session, before,
    reason: 'Full independent reading found semantic inconsistencies. Explicit full revision through native prepare/commit; original artifacts preserved.',
    revision_contract: revisionContract,
    revision_contract_path: contractPath ? path.resolve(contractPath) : null,
    revision_contract_sha256: contractPath ? sha(fs.readFileSync(path.resolve(contractPath))) : null, start_chapter: startChapter});
  await start();
  for (let chapter = startChapter; chapter <= 3; chapter++) {
    const baseline = independentRead();
    assert.equal(baseline.state.chapter_target_chars, 10000);
    if (baseline.state.chapter_maximum_chars === undefined) assert.equal(baseline.state.chapter_minimum_chars, 5000);
    else { assert.equal(baseline.state.chapter_minimum_chars, 3000); assert.equal(baseline.state.chapter_maximum_chars, 20000); }
    const savedPolicy = '原生硬下限' + baseline.state.chapter_minimum_chars + (baseline.state.chapter_maximum_chars === undefined ? '' : '、上限' + baseline.state.chapter_maximum_chars);
    if (revisionContract?.fresh_session_per_chapter) {
      session = (await bridge.request('createSession', {name: `Explicit complete revision chapter ${chapter}`})).session.id;
      sessions.push(session);
      assert.equal((await bridge.request('selectModel', {sessionId: session, source: 'sensenova',
        modelId: 'sensenova-6.8-flash', profileId: ''})).type, 'model.selected');
    }
    const ids = chapter < 3 ? ['delicate-prose', 'dual-heroines', 'gl-romance-beats'] : ['commercial-serial-engagement'];
    assert.equal((await bridge.request('wstyleCommand', {sessionId: session, args: `use ${ids.join(' ')} --global`})).success, true);
    const prompt = revisionContract
      ? `这是依据全文阅读后新事实合同，对既有原生项目${novel}第${chapter}章的明确完整修订授权。只整章修订本章，其他章字节不变，保留所有旧稿及native revisions。` +
        '\n先用status/context恢复并读取五份设定。上一轮三章有新证据证明不合格；以下合同替代旧稿冲突事实，可用原生configure更正五份设定和roadmap，不bootstrap、不降低总目标30000、章目标10000、' + savedPolicy + '。' +
        '\n先实质prepare新的outline/scene_beats/continuity_requirements，再写完整data.content经原生commit，不用append遮盖语义错误，不用shell/通用编辑/任意插件。长度不足才遵循native append_only，三次失败必须实质更新控制卡。' +
        `\n全三章固定事实与边界：\n${revisionContract.shared}\n本章执行合同：\n${revisionContract.chapters[chapter - 1]}` +
        '\ncommit_chapter的数据对象必须实际包含data.summary（概括完整章而非开头两句）、data.key_events、data.character_updates、data.relationship_updates、data.timeline_updates以及实际新增/推进/回收的伏笔列表。连续性记录必须来自本次正文已发生事实，未发生计划和未知不能写成完成。提交后status核对summary_source=model且key_events/timeline_updates非空；不得仅声称保存。' +
        '\ndata.append_content的类型必须是新增正文字符串，不是true/false；完整稿用data.content并省略append_content，长度不足的恢复用data.append_content放实际新增正文，禁止用data.content加布尔标志代替。成功提交后立即status/audit并结束，不为追章目标重新prepare已经提交的本章。' +
        '\n目标10000、至少5000非空白字符，以完整场景中的动作、不同住户反应、实际障碍和带代价的决定支撑；不复制前章，不反复总结同一主题，不写D0/D1/第几章等创作标签到正文，不越过本章明确结束时刻。实际audit后结束，本轮不complete、不写下一章。'
      : `这是对既有原生小说${novel}第${chapter}章的明确完整修订授权。先用context/status实际恢复，不bootstrap新项目、不删除原稿。` +
      '旧三章已经独立全文阅读，语义不合格，不能append修复，也不能只改摘要。保留原brief、总目标30000、章目标10000、' + savedPolicy + '；不要complete。' +
      '请prepare_chapter指定原chapter编号，实质更新outline、scene_beats、continuity_requirements，完整重写本章data.content，通过原生commit_chapter替换已提交章并保留native revisions。' +
      '五份设定如有冲突，使用原生configure更正相应设定，保留完整文档。仅用Writer白名单工具，禁止shell/通用编辑。' +
      '所有章节共同时间线：D0第一夜断绳与通知；D1上午对账；D2上午换绳、下午有限供水、19时复课。以下是全三章必须同时一致的合同：\n' +
      notes.map((note, index) => `第${index + 1}章：${note}`).join('\n') +
      `\n本轮只改第${chapter}章，其他已提交章节不动。第三人称限知，每个连续场景固定一位人物认知，切换用明确场景分隔。不要用反复“看着她/嗯/你不用我得去”和主题复述凑字。` +
      '通过具体行动、居民反应、劳动和带后果的选择展开完整章节，目标10000、至少5000非空白字符。语义问题必须整章重写，长度不足才按native rejected draft规则append，最多三次后实质重整卡。提交后实际audit，结束并交独立读回，不提前生成下一章。';
    save(`chapter-${chapter}-prompt.json`, {prompt});
    const reply = relay.sanitized(await bridge.request('runPrompt', {sessionId: session, prompt, noIndex: true}, 900000));
    save(`chapter-${chapter}-reply.json`, reply); assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true);
    const actual = independentRead(); save(`chapter-${chapter}-independent.json`, actual);
    assert.equal(actual.state.completed_chapters, 3);
    assert.equal(actual.state.chapter_minimum_chars, baseline.state.chapter_minimum_chars);
    assert.equal(actual.state.chapter_maximum_chars, baseline.state.chapter_maximum_chars);
    if (revisionContract) {
      const record = actual.state.chapters[String(chapter)];
      assert.equal(record.summary_source, 'model', 'The actual native record must contain a full-chapter model summary');
      assert(record.key_events?.length > 0, 'Native key events must not silently remain empty');
      assert(record.timeline_updates?.length > 0, 'Native timeline updates must not silently remain empty');
    }
    assert.notEqual(actual.chapters[chapter - 1].sha256, baseline.chapters[chapter - 1].sha256);
    for (const item of actual.chapters) {
      assert.equal(actual.state.chapters[String(item.chapter)].sha256, item.sha256); assert(item.export_contains_prose);
      assert(actual.state.chapters[String(item.chapter)].chars >= 5000); // Literary sample contract.
      if (actual.state.chapter_maximum_chars !== undefined) assert(actual.state.chapters[String(item.chapter)].chars <= actual.state.chapter_maximum_chars);
      if (item.chapter !== chapter) assert.equal(item.sha256, baseline.chapters[item.chapter - 1].sha256);
    }
    const oldHash = baseline.chapters[chapter - 1].sha256;
    const revisions = path.join(managed, 'chapters/revisions');
    assert(fs.readdirSync(revisions).some(name => name.endsWith('.md') && sha(fs.readFileSync(path.join(revisions, name))) === oldHash), 'Native revision archive must preserve prior full prose');
    rounds.push({chapter, before_sha256: oldHash, after_sha256: actual.chapters[chapter - 1].sha256}); save('rounds.json', rounds);
    await close(`chapter-${chapter}`); await start(); assert.deepEqual(independentRead().chapters, actual.chapters);
    console.log(JSON.stringify({chapter, native_full_revision: true, literary_reading: 'pending'}));
  }
  await close('final');
  save('report.json', {native_revision: true, independent_readbacks: rounds.length, original_archives_verified: true, rounds, exits,
    original_session: originalSession, revision_sessions: sessions,
    literary_reading: 'OPEN until complete revised prose is actually read', finished: new Date().toISOString()});
} catch (error) {save('failure.json', {error: error.stack, completed_revisions: rounds}); throw error;}
finally {
  if (bridge) {save('events-last.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  const configPath = path.join(app, '.reverie/config.json');
  if (fs.readFileSync(configPath).equals(runtimeConfig)) fs.writeFileSync(configPath, originalConfig);
  else save('config-restore-conflict.json', {restored: false});
  await relay.close();
}
