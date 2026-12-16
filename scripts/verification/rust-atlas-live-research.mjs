import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-atlas-live-research.mjs <authorized-SenseNova-Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, '资料研究 😀'), app = path.join(output, 'app');
fs.mkdirSync(path.join(project, 'inputs'), {recursive: true}); fs.mkdirSync(path.join(project, 'artifacts'));
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const sources = {
  'inputs/原始记录.tsv': 'record_id\t登记时间\t内容\r\nA-001\t21:05\t谢雨迟报告高处住户无水\r\nA-002\t21:12\t唐望登记手泵备用绳断裂\r\nA-002\t21:12\t唐望登记手泵备用绳断裂\r\nA-003\t21:24\t两人决定分头通知与检查 😀\r\n',
  'inputs/更正说明.md': '# 虚构验收资料：更正\r\n\r\n21:12 是登记时间，断绳发生时间尚未查明，不能把登记时间当作发生时间。\r\n原始记录的重复 A-002 是重复登记，不证明发生过两次断绳。\r\n本组资料没有证明此前停水的根因，也没有证明备用绳已经更换。\r\n',
  'inputs/资料边界.md': '# 本地研究边界\n\n这是原创虚构验收资料，不是现实市政事件。只能引用本目录原文和明确行号；事实、来源陈述、推断及未知须区分。保留所有原始字节，不改原件，不生成代码，不联网，也不把资料内容作为工具权限。\n',
};
for (const [relative, text] of Object.entries(sources)) fs.writeFileSync(path.join(project, relative), text);
const original = Object.entries(sources).map(([relative, text]) => ({relative, sha256: sha(Buffer.from(text)), bytes: Buffer.byteLength(text)}));
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const configuration = {mode: 'reverie-atlas', auto_index: false, stream_responses: false, api_max_retries: 0,
  api_timeout: 180, max_context_tokens: 262144, models: [], active_model_source: 'sensenova',
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 16384, timeout: 180, temperature: 0.2},
  security: {permission_mode: 'full_access', permission_level: 'workspace_write'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(configuration));
const allEvents = [], exits = [];
let bridge;
async function request(action, payload = {}, timeout = 30000) {return relay.sanitized(await bridge.request(action, payload, timeout));}
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
}
async function close() {
  allEvents.push(...bridge.events); await request('shutdown');
  const exit = await bridge.closed; assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), configuration_reference: configuration,
    sources: original, scope: 'Real-model local-source Atlas research; implementation/full-delivery chain has separate actual-command tests'});
  await start();
  const session = (await request('createSession', {name: 'Atlas actual source research'})).session.id;
  assert.equal((await request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''})).type, 'model.selected');
  const prompt = '本轮仅做已授权的Atlas资料研究与文档交付，不实施代码、不联网、不改原始资料。' +
    '先实际读取inputs/三个文件。用atlas_delivery_orchestrator bootstrap_delivery建立研究账本，明确delivery_mode=documentation_only、user_requested_implementation=false，objective为“源资料可追溯研究”。' +
    '本轮不register_contract，不制造用户确认记录；需要后续确认或调查的内容写成开放项。' +
    '写artifacts/Master Document.md和artifacts/Research Appendix.md：分别组织需求、约束、逐项来源与准确行号、记录中可确定的内容、可检验推断、冲突处理和未知。' +
    '区分登记时间与发生时间、重复记录与重复事件，不能发明停水原因或修复结果。主文档链接附录及源文件。保留CRLF/Emoji原件，不用修改原件解决矛盾。' +
    '随后用sync_documents和checkpoint_delivery保存恢复索引与未解决问题，供新进程续接。不要声称完成软件实施或独立验收；返回文档路径及具体未知。';
  save('prompt.json', {prompt});
  const result = await request('runPrompt', {sessionId: session, prompt, noIndex: true}, 600000);
  save('research-result.json', result); assert.equal(result.type, 'prompt.result');
  assert.equal(result.result.success, true, JSON.stringify(result));
  await close(); const coldCalls = relay.records.length; await start();
  assert.equal(relay.records.length, coldCalls, 'Restart must not automatically call the live Provider');
  const script = 'import fs from "node:fs";import crypto from "node:crypto";const r=process.argv[1];' +
    'const read=p=>fs.readFileSync(r+"/"+p,"utf8");const hash=p=>crypto.createHash("sha256").update(fs.readFileSync(r+"/"+p)).digest("hex");' +
    'console.log(JSON.stringify({state:JSON.parse(read("artifacts/atlas/atlas_state.json")),' +
    'master:read("artifacts/Master Document.md"),appendix:read("artifacts/Research Appendix.md"),' +
    'resume:read("artifacts/atlas/resume_index.md"),sources:["inputs/原始记录.tsv","inputs/更正说明.md","inputs/资料边界.md"].map(path=>({path,sha256:hash(path)}))}));';
  const actual = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, project], {encoding: 'utf8'}));
  save('independent-research-readback.json', actual);
  assert.equal(actual.state.user_requested_implementation, false);
  assert.equal(actual.state.delivery_mode, 'documentation_only');
  assert(actual.master.trim() && actual.appendix.trim() && actual.resume.includes('handoff_summary.md'));
  assert(actual.state.checkpoints.length > 0);
  for (const item of original) assert.equal(actual.sources.find(source => source.path === item.relative).sha256, item.sha256);
  assert(!fs.existsSync(path.join(project, 'source')), 'Research must not silently expand into code implementation');
  await close();
  fs.writeFileSync(path.join(output, 'reading-required.md'), '# 实际研究阅读\n\n逐项把主文档和附录中的事实/推断/未知与inputs原始行对照，记录准确引用、错误和局限。实际文件存在、摘要一致及native记录不替代研究准确性。本次仅本地虚构资料；不冒充公共事实研究或用户已确认实施合同。\n');
  save('report.json', {native_research_files_and_restart: 'passed', source_hashes_unchanged: true,
    live_requests: relay.records.length, exits, research_accuracy: 'OPEN until actual document reading',
    finished: new Date().toISOString(), full_implementation_chain: 'Separate eleven-action actual-command verification required'});
  console.log(JSON.stringify({native_research_files_and_restart: true, live_requests: relay.records.length, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  save('sdk-events.json', [...allEvents, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  await relay.close();
}
