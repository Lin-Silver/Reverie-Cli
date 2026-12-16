import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, previousDirectory, destination] = process.argv.slice(2);
if (!destination) throw Error('Usage: node rust-atlas-live-resume.mjs <Rust-exe> <prior-research-output> <new-evidence>');
const executable = path.resolve(binary), prior = path.resolve(previousDirectory), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(prior, '资料研究 😀'), app = path.join(prior, 'app');
const session = JSON.parse(fs.readFileSync(path.join(prior, 'research-result.json'))).session_id;
const configPath = path.join(app, '.reverie/config.json'), originalConfig = fs.readFileSync(configPath);
const config = JSON.parse(originalConfig), sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const originalIdentity = JSON.parse(fs.readFileSync(path.join(prior, 'identity.json')));
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
config.sensenova.api_url = relay.origin;
const runtimeConfig = Buffer.from(JSON.stringify(config));
fs.writeFileSync(configPath, runtimeConfig);
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const preserved = ['artifacts/Master Document.md', 'artifacts/Research Appendix.md', 'artifacts/atlas/atlas_state.json',
  'artifacts/atlas/document_manifest.json', 'artifacts/atlas/handoff_summary.md', 'artifacts/atlas/resume_index.md'];
for (const relative of preserved) {
  const copy = path.join(output, 'before', relative); fs.mkdirSync(path.dirname(copy), {recursive: true});
  fs.copyFileSync(path.join(project, relative), copy, fs.constants.COPYFILE_EXCL);
}
let bridge; const exits = [], events = [];
async function start() {
  const calls = relay.records.length; bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state');
  assert.equal(relay.records.length, calls, 'Restart must not call Provider');
}
async function close() {
  events.push(...bridge.events); await bridge.request('shutdown'); const exit = await bridge.closed;
  exits.push(exit); assert.equal(exit.code, 0); bridge = undefined;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    driver_sha256: sha(fs.readFileSync(new URL(import.meta.url))), prior, session, original_sources: originalIdentity.sources,
    cause: 'Actual reading found an empty checkpoint and an unregistered appendix; prior files and receipts are preserved.'});
  await start();
  const prompt = '显式继续既有Atlas本地研究。先读取artifacts/atlas/resume_index.md、atlas_state.json、两个已有研究文档和inputs三个原始文件。' +
    '原始资料和旧失败收据必须保留；只修复研究交接，不生成代码、不联网、不register_contract、不伪造用户确认。' +
    '独立阅读发现三项具体问题：checkpoint只传notes导致focus/summary/next_action/open_risks/updated_docs全空；' +
    'sync_documents不会注册appendix_paths，因此Research Appendix.md未进入manifest；附录说所有源文件按CRLF分行，但资料边界.md实际LF。' +
    '请用bootstrap_delivery更新已有登记（保留objective、delivery_mode=documentation_only、user_requested_implementation=false，' +
    'master_document_path="artifacts/Master Document.md"，appendix_paths=["artifacts/Research Appendix.md"]），不要重建或删旧checkpoints。' +
    '仅修正文档中换行表述：前两个源文件为CRLF，资料边界为LF，逻辑行号按各文件实际分隔。原文件任何字节不改，事实仍仅据来源。' +
    '再sync_documents，然后checkpoint_delivery明确传focus、summary、next_action三个非空字符串，' +
    'open_risks列断绳发生时间、停水根因、备用绳是否更换等仍未知；updated_docs列两个实际文档路径。' +
    '将本次修正与下次需要核查的内容写清楚。不能将资料研究称为软件实施完成或独立验收通过。';
  save('prompt.json', {prompt});
  const reply = relay.sanitized(await bridge.request('runPrompt', {projectRoot: project, sessionId: session, prompt, noIndex: true}, 600000));
  save('result.json', reply); assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true);
  await close(); await start();
  const script = 'import fs from "node:fs";import crypto from "node:crypto";const root=process.argv[1];const read=p=>fs.readFileSync(root+"/"+p);' +
    'console.log(JSON.stringify({state:JSON.parse(read("artifacts/atlas/atlas_state.json")),appendix:read("artifacts/Research Appendix.md").toString(),' +
    'master:read("artifacts/Master Document.md").toString(),handoff:read("artifacts/atlas/handoff_summary.md").toString(),' +
    'sources:["inputs/原始记录.tsv","inputs/更正说明.md","inputs/资料边界.md"].map(relative=>({relative,sha256:crypto.createHash("sha256").update(read(relative)).digest("hex")}))}));';
  const actual = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, project], {encoding: 'utf8'}));
  save('independent-readback.json', actual);
  for (const source of originalIdentity.sources) assert.equal(actual.sources.find(item => item.relative === source.relative).sha256, source.sha256);
  assert.equal(actual.state.contract_confirmation, null); assert.equal(actual.state.contract_confirmed, false);
  assert.equal(actual.state.user_requested_implementation, false); assert.equal(actual.state.delivery_mode, 'documentation_only');
  assert(actual.state.document_manifest.some(item => item.path === 'artifacts/Research Appendix.md' && item.nonempty && item.sha256 === sha(Buffer.from(actual.appendix))));
  const beforeState = JSON.parse(fs.readFileSync(path.join(output, 'before/artifacts/atlas/atlas_state.json')));
  assert.deepEqual(actual.state.checkpoints.slice(0, beforeState.checkpoints.length), beforeState.checkpoints);
  const checkpoint = actual.state.checkpoints.at(-1);
  for (const field of ['focus', 'summary', 'next_action']) assert(checkpoint[field]?.trim());
  assert(checkpoint.open_risks.length > 0); assert(checkpoint.updated_docs.includes('artifacts/Research Appendix.md'));
  assert(actual.handoff.includes(checkpoint.next_action));
  await close();
  save('report.json', {passed_native_resume_and_manifest: true, preserved_old_checkpoints: true, original_sources_unchanged: true,
    live_requests: relay.records.length, exits, literary_or_research_accuracy: 'New documents require independent reading', finished: new Date().toISOString()});
  console.log(JSON.stringify({native_resume: true, live_requests: relay.records.length, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  save('events.json', [...events, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  if (fs.readFileSync(configPath).equals(runtimeConfig)) fs.writeFileSync(configPath, originalConfig);
  else save('config-restore-conflict.json', {restored: false});
  await relay.close();
}
