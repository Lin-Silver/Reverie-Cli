import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, previousDirectory, destination] = process.argv.slice(2);
if (!destination) throw Error('Usage: node rust-atlas-live-delivery-resume.mjs <Rust-exe> <prior-live-delivery> <new-evidence>');
const executable = path.resolve(binary), prior = path.resolve(previousDirectory), output = path.resolve(destination);
fs.mkdirSync(output);
const identity = JSON.parse(fs.readFileSync(path.join(prior, 'identity.json'))), {project, app} = identity;
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
assert.equal(identity.exe_sha256, hash(fs.readFileSync(executable)));
const originalState = JSON.parse(fs.readFileSync(path.join(project, 'artifacts/atlas/atlas_state.json')));
const originalImplementation = fs.readFileSync(path.join(project, 'source/inventory.mjs'));
const configPath = path.join(app, '.reverie/config.json'), originalConfig = fs.readFileSync(configPath);
const config = JSON.parse(originalConfig), relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
config.sensenova.api_url = relay.origin;
const runtimeConfig = Buffer.from(JSON.stringify(config)); fs.writeFileSync(configPath, runtimeConfig);
const save = (file, value) => fs.writeFileSync(path.join(output, file), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
for (const relative of ['artifacts/Master Document.md', 'artifacts/Appendix.md', 'artifacts/atlas/atlas_state.json',
  'artifacts/atlas/final_delivery_report.md', 'source/inventory.mjs']) {
  const target = path.join(output, 'before', relative); fs.mkdirSync(path.dirname(target), {recursive: true});
  fs.copyFileSync(path.join(project, relative), target, fs.constants.COPYFILE_EXCL);
}
let bridge, session; const events = [], exits = [], choices = [];
async function start() {
  const count = relay.records.length; bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state'); assert.equal(relay.records.length, count);
}
async function close() {
  events.push(...bridge.events); await bridge.request('shutdown'); const exit = await bridge.closed;
  assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
try {
  save('identity.json', {at: new Date().toISOString(), executable, exe_sha256: hash(fs.readFileSync(executable)),
    driver_sha256: hash(fs.readFileSync(new URL(import.meta.url))), prior, project, app,
    reason: 'Independent full reading found an unregistered appendix and inaccurate explanatory wording. Native assertion success remains scoped; preserve all initial evidence.'});
  await start(); session = (await bridge.request('createSession', {name: 'Explicit Atlas document closure correction'})).session.id;
  await bridge.request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''});
  const prompt = '明确继续已完成实现的隔离Atlas项目，先读artifacts/atlas/resume_index.md、atlas_state.json、主文档、Appendix、inputs/contract.md、tests/inventory.test.mjs和真实独立收据。源码与inputs/tests逐字节不变，不重做实现、不联网、不改全局。' +
    '独立全文阅读发现：appendix_paths=[]，附录未进document_manifest，strict final report只有主文档；主文档称contract L3/L5为verbatim但实际是转述，不能冒称逐字引文；主文档line字段see§5应为§4；LF.txt是内部连续换行甲LF LF乙LF，不是两个末尾LF，结果3行本身正确。请只改这些说明并保留事实。' +
    '原合同不含附录路径，新增路径必须按合同变化真实失效并重新确认：使用bootstrap_delivery对已有state最小更新，保留原objective/full_delivery/user_requested_implementation=true/原单项success_criteria与全部slices/verifications/checkpoints，追加appendix_paths=["artifacts/Appendix.md"]；sync_documents后使用register_contract呈现完整新文档基线并等待实际选项，授权测试操作员会明确confirm_contract。不能自填布尔值或复用旧question。' +
    '实际确认后核对两份文档都在manifest且SHA正确，再新增一条真实独立验收record_verification，command明确写node --test tests/inventory.test.mjs，证据用现有evidence/independent-green.json和independent-after-restart.json，不把早先故意RED说成实现成功。assess_completion、prepare_final_report strict=true；checkpoint_delivery明确非空focus/summary/next_action，updated_docs包含两文档，保留旧checkpoint。最后结束。';
  save('prompt.json', {prompt});
  let settled = false, reply, failure;
  const pending = bridge.request('runPrompt', {sessionId: session, prompt, noIndex: true}, 600000);
  pending.then(value => {reply = value; settled = true;}, error => {failure = error; settled = true;});
  const handled = new Set();
  while (!settled) {
    for (const question of bridge.events.map(item => item.event).filter(item => item?.type === 'user.question')) {
      if (handled.has(question.question_id)) continue;
      assert.deepEqual(question.option_ids, ['confirm_contract', 'revise_contract', 'cancel']);
      const current = JSON.parse(fs.readFileSync(path.join(project, 'artifacts/atlas/atlas_state.json')));
      assert.equal(current.contract_confirmation, null, 'Changed appendix contract must invalidate old provenance');
      assert(current.appendix_paths.includes('artifacts/Appendix.md'));
      choices.push({question, operator: 'authorized isolated-test operator', selected_option_id: 'confirm_contract', at: new Date().toISOString()});
      save('operator-choices.json', choices);
      assert.equal((await bridge.request('resolveUserInput', {questionId: question.question_id, runId: question.run_id,
        sessionId: session, selectedOptionId: 'confirm_contract'})).type, 'user.resolved'); handled.add(question.question_id);
    }
    if (!settled) await new Promise(resolve => setTimeout(resolve, 100));
  }
  if (failure) throw failure;
  save('result.json', reply); assert.equal(reply.result?.success, true, JSON.stringify({error: reply.result?.error}));
  assert.equal(choices.length, 1); await close(); await start();
  const independent = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e',
    'import fs from "node:fs";import crypto from "node:crypto";const r=process.argv[1],read=p=>fs.readFileSync(r+"/"+p),h=b=>crypto.createHash("sha256").update(b).digest("hex");console.log(JSON.stringify({state:JSON.parse(read("artifacts/atlas/atlas_state.json")),master:read("artifacts/Master Document.md").toString(),appendix:read("artifacts/Appendix.md").toString(),final_report:read("artifacts/atlas/final_delivery_report.md").toString(),documents:["artifacts/Master Document.md","artifacts/Appendix.md"].map(path=>({path,sha256:h(read(path))}))}));', project], {encoding: 'utf8'}));
  save('independent-readback.json', independent);
  const s = independent.state;
  for (const document of independent.documents) assert(s.document_manifest.some(item => item.path === document.path && item.sha256 === document.sha256));
  assert.equal(s.contract_confirmation.question_id, choices[0].question.question_id);
  assert.notEqual(s.contract_confirmation.question_id, originalState.contract_confirmation.question_id);
  assert.deepEqual(s.checkpoints.slice(0, originalState.checkpoints.length), originalState.checkpoints);
  for (const item of identity.originals) assert.equal(hash(fs.readFileSync(path.join(project, item.relative))), item.sha256);
  assert.deepEqual(fs.readFileSync(path.join(project, 'source/inventory.mjs')), originalImplementation);
  const assertion = execFileSync(process.execPath, ['--test', 'tests/inventory.test.mjs'], {cwd: project, encoding: 'utf8'});
  save('independent-final-tests.json', {command: [process.execPath, '--test', 'tests/inventory.test.mjs'], cwd: project, exit: 0, stdout: assertion});
  assert(independent.final_report.includes('artifacts/Appendix.md'));
  assert(s.verifications.some(item => item.command === 'node --test tests/inventory.test.mjs'));
  await close();
  save('report.json', {native_reconfirmation: true, both_document_digests: true, old_confirmation_preserved_in_before: true,
    independent_assertions: true, preserved_sources_and_inputs: true, live_requests: relay.records.length, exits,
    document_reading: 'OPEN until corrected documents are fully read', finished: new Date().toISOString()});
  console.log(JSON.stringify({native_reconfirmation: true, live_requests: relay.records.length, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  save('events.json', [...events, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  if (fs.readFileSync(configPath).equals(runtimeConfig)) fs.writeFileSync(configPath, originalConfig);
  else save('config-restore-conflict.json', {restored: false});
  await relay.close();
}
