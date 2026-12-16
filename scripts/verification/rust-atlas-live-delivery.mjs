import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawnSync, execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-atlas-live-delivery.mjs <authorized-Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, 'Atlas 实施 😀'), app = path.join(output, 'app');
for (const directory of ['inputs', 'tests', 'source', 'artifacts', 'evidence']) fs.mkdirSync(path.join(project, directory), {recursive: true});
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const fixtures = {'CRLF 原文 😀.txt': Buffer.from('  首行 😀\r\n第二行\r\n  尾部  '),
  'LF.txt': Buffer.from('甲\n\n乙\n'), 'CR.txt': Buffer.from('甲\r乙\r'), 'empty.txt': Buffer.alloc(0),
  '空白.txt': Buffer.from(' \t\r\n'), '损坏.txt': Buffer.from([0x61, 0xc3, 0x28])};
for (const [name, bytes] of Object.entries(fixtures)) fs.writeFileSync(path.join(project, 'inputs', name), bytes);
const criterion = 'Preserved-byte Unicode inventory';
const spec = `# Bounded implementation contract\n\nImplement source/inventory.mjs as a dependency-free Node CLI: node source/inventory.mjs <input>. Read only that input; write one JSON object to stdout. Fields: bytes, sha256 (lowercase raw SHA-256), non_whitespace (Unicode code points excluding ECMAScript Unicode whitespace), lines. Strict UTF-8 decoding; malformed bytes must fail with nonzero exit and stderr, never replacement characters. Logical lines: empty file=0; CRLF, LF or lone CR are separators; remove exactly one terminal empty split item if the file ends with a separator. Thus two trailing separators preserve one blank logical line. Never trim input, normalize original bytes or rewrite inputs/tests.\n\nAcceptance: ${criterion}; all six input cases in tests/inventory.test.mjs; unchanged original hashes; actual command receipts; new Rust process checkpoint recovery; independent Node verification; strict native final report. Work only inside this isolated workspace. No network, packages, global configuration or repository changes. Research and document before implementation; actual trusted confirmation must precede source creation.\n`;
fs.writeFileSync(path.join(project, 'inputs/contract.md'), spec);
const testSource = `import assert from 'node:assert/strict';
import {test} from 'node:test';
import fs from 'node:fs';import crypto from 'node:crypto';import {spawnSync} from 'node:child_process';
for(const name of ${JSON.stringify(Object.keys(fixtures))})test(name,()=>{
const file='inputs/'+name,b=fs.readFileSync(file);const r=spawnSync(process.execPath,['source/inventory.mjs',file],{encoding:'utf8',windowsHide:true});assert.ifError(r.error);
if(name==='损坏.txt'){assert.notEqual(r.status,0);assert(r.stderr.trim());}
else{assert.equal(r.status,0,r.stderr);const text=new TextDecoder('utf-8',{fatal:true}).decode(b);let lines=text?text.split(/\\r\\n|\\n|\\r/u):[];if(lines.at(-1)==='')lines.pop();const expected={bytes:b.length,sha256:crypto.createHash('sha256').update(b).digest('hex'),non_whitespace:[...text].filter(c=>!(/\\s/u).test(c)).length,lines:lines.length};assert.deepEqual(JSON.parse(r.stdout),expected);}
assert.deepEqual(fs.readFileSync(file),b);});\n`;
fs.writeFileSync(path.join(project, 'tests/inventory.test.mjs'), testSource);
const originals = ['inputs/contract.md', 'tests/inventory.test.mjs', ...Object.keys(fixtures).map(n => 'inputs/' + n)]
  .map(relative => ({relative, sha256: sha(fs.readFileSync(path.join(project, relative)))}));
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const config = {mode: 'reverie-atlas', auto_index: false, stream_responses: false, api_max_retries: 0,
  api_timeout: 180, max_context_tokens: 262144, models: [], active_model_source: 'sensenova',
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 12000, timeout: 180, temperature: 0.2}, security: {permission_mode: 'full_access', permission_level: 'full_control'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(config));
let bridge, session;
const exits = [], events = [], operatorChoices = [], commands = [];
async function request(action, payload = {}, timeout = 30000) {return relay.sanitized(await bridge.request(action, payload, timeout));}
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
}
async function close() {
  events.push(...bridge.events); await request('shutdown'); const exit = await bridge.closed;
  exits.push(exit); assert.equal(exit.code, 0); bridge = undefined;
}
function state() {return JSON.parse(fs.readFileSync(path.join(project, 'artifacts/atlas/atlas_state.json')));}
function unchanged() {for (const item of originals) assert.equal(sha(fs.readFileSync(path.join(project, item.relative))), item.sha256, item.relative);}
function command(label, args) {
  const started = new Date().toISOString();
  const result = spawnSync(process.execPath, args, {cwd: project, encoding: 'utf8', windowsHide: true}); assert.ifError(result.error);
  const receipt = {started, finished: new Date().toISOString(), cwd: project, command: [process.execPath, ...args],
    code: result.status, stdout: result.stdout, stderr: result.stderr};
  commands.push(receipt); save(label + '.json', receipt);
  fs.writeFileSync(path.join(project, 'evidence', label + '.json'), JSON.stringify(receipt, null, 2) + '\n');
  return receipt;
}
async function run(label, prompt, confirmation = false) {
  const begin = bridge.events.length, handled = new Set(); let done = false, reply, failure;
  save(label + '-prompt.json', {prompt});
  const pending = request('runPrompt', {sessionId: session, prompt, noIndex: true}, 600000);
  pending.then(value => {reply = value; done = true;}, error => {failure = error; done = true;});
  while (!done) {
    const questions = bridge.events.slice(begin).map(item => item.event).filter(item => item?.type === 'user.question');
    for (const question of questions) {
      if (handled.has(question.question_id)) continue;
      assert(confirmation, 'No new contract/question is authorized in this phase');
      assert.deepEqual(question.option_ids, ['confirm_contract', 'revise_contract', 'cancel']);
      const current = state();
      assert.equal(current.user_requested_implementation, true);
      assert.equal(current.delivery_mode, 'full_delivery');
      assert(fs.readFileSync(path.join(project, current.master_document_path), 'utf8').includes(criterion));
      assert(!fs.existsSync(path.join(project, 'source/inventory.mjs')), 'Implementation preceded trusted confirmation');
      const choice = {operator: 'authorized isolated-test operator', question, selected_option_id: 'confirm_contract',
        at: new Date().toISOString(), contract_sha256: sha(Buffer.from(spec))};
      operatorChoices.push(choice); save('trusted-test-operator.json', operatorChoices);
      assert.equal((await request('resolveUserInput', {questionId: question.question_id, runId: question.run_id,
        sessionId: session, selectedOptionId: 'confirm_contract'})).type, 'user.resolved'); handled.add(question.question_id);
    }
    if (!done) await new Promise(resolve => setTimeout(resolve, 100));
  }
  if (failure) throw failure;
  save(label + '-result.json', reply); assert.equal(reply.type, 'prompt.result');
  assert.equal(reply.result.success, true, JSON.stringify({error: reply.result.error})); unchanged();
  return reply;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    driver_sha256: sha(fs.readFileSync(new URL(import.meta.url))), project, app, originals, config,
    scope: 'Real SenseNova local research, trusted test-operator choice, implementation, actual commands and independent verification; no public research claim.'});
  await start(); session = (await request('createSession', {name: 'Atlas real bounded implementation'})).session.id;
  assert.equal((await request('selectModel', {sessionId: session, source: 'sensenova', modelId: 'sensenova-6.8-flash', profileId: ''})).type, 'model.selected');
  const red = command('independent-red', ['--test', 'tests/inventory.test.mjs']); assert.notEqual(red.code, 0);
  await run('research', '只研究本地inputs/contract.md、tests/inventory.test.mjs与六个输入，损坏UTF-8用字节工具而不替换原件。先完整研究，不创建source/inventory.mjs，不调用register_contract。用atlas_delivery_orchestrator bootstrap_delivery建立full_delivery、user_requested_implementation=true的合同，success_criteria只有“' + criterion + '”。写artifacts/Master Document.md及artifacts/Appendix.md，列来源/行号、API、行与Unicode定义、依赖、错误行为、三阶段验收、真实RED证据evidence/independent-red.json。仅限隔离项目，不改inputs或tests、不联网不装依赖。sync_documents，checkpoint_delivery必须有非空summary/focus/next_action。研究完停止，等待后续显式确认阶段。');
  assert(!fs.existsSync(path.join(project, 'source/inventory.mjs')));
  await run('confirm', '研究阶段结束。请核对原合同与主文档，使用atlas_delivery_orchestrator register_contract呈现完整合同并等待实际选项；本驱动的授权测试操作员会选择confirm_contract。不要自填contract_confirmed或模拟用户。确认后仅plan_slices三项：资料研究、实现、独立验收，设置依赖并记录研究完成及真实研究验证，保存非空checkpoint。此阶段不写实现。', true);
  const confirmed = state().contract_confirmation;
  assert.equal(confirmed.selected_option_id, 'confirm_contract'); assert.equal(operatorChoices.length, 1);
  assert.equal(confirmed.question_id, operatorChoices[0].question.question_id);
  assert.equal(confirmed.run_id, operatorChoices[0].question.run_id);
  assert.equal(confirmed.session_id, session);
  assert(!fs.existsSync(path.join(project, 'source/inventory.mjs')));
  await run('implementation', '实际确认已保存。按已确认合同实现source/inventory.mjs，保持inputs和tests所有字节原样。实际运行node --test tests/inventory.test.mjs；利用现有命令工具，保存真实输出到evidence/model-test.txt。失败时按错误修复实现并实际重跑，不改断言。更新实现slice与真实record_verification，sync_documents，非空checkpoint。独立验收slice保留未完成，不能提前宣称全部结项。');
  const green = command('independent-green', ['--test', 'tests/inventory.test.mjs']);
  assert.equal(green.code, 0, green.stderr + green.stdout);
  await close(); const coldCalls = relay.records.length; await start();
  assert.equal(relay.records.length, coldCalls, 'Cold restart called Provider');
  const independent = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e',
    'import fs from "node:fs";import crypto from "node:crypto";const s=JSON.parse(fs.readFileSync("artifacts/atlas/atlas_state.json"));console.log(JSON.stringify({state:s,implementation_sha256:crypto.createHash("sha256").update(fs.readFileSync("source/inventory.mjs")).digest("hex"),resume:fs.readFileSync("artifacts/atlas/resume_index.md","utf8")}));'], {cwd: project, encoding: 'utf8'}));
  save('independent-readback.json', independent);
  fs.copyFileSync(path.join(output, 'independent-readback.json'), path.join(project, 'evidence/independent-readback.json'));
  assert.deepEqual(independent.state.contract_confirmation, confirmed);
  assert(independent.state.checkpoints.some(item => typeof item.summary === 'string' && item.summary.trim()));
  const restartTest = command('independent-after-restart', ['--test', 'tests/inventory.test.mjs']); assert.equal(restartTest.code, 0);
  await run('closure', '这是显式重启后的继续。先实际读取artifacts/atlas/resume_index.md、状态、evidence/independent-readback.json与evidence/independent-green.json、evidence/independent-after-restart.json。三份是独立进程真实验收，不是模型自述。只有匹配实际内容才完成验收slice、record_verification并更新文档。保留初次RED及全部原件；已解决RED不作为未解决失败验证记录。success_criteria仍是“' + criterion + '”。sync_documents、assess_completion，再prepare_final_report strict=true，最后非空checkpoint。不要修改已确认合同或伪造确认。');
  const finalState = state(); unchanged();
  assert.deepEqual(finalState.contract_confirmation, confirmed);
  assert(finalState.slices.length >= 3 && finalState.slices.every(item => item.status === 'completed'));
  assert(fs.readFileSync(path.join(project, finalState.final_report_path), 'utf8').includes(criterion));
  assert(finalState.verifications.some(item => item.evidence_paths.includes('evidence/independent-readback.json')));
  await close();
  save('report.json', {native_real_delivery: true, independent_assertions: true, unchanged_inputs_and_tests: true,
    actual_test_operator_confirmation: confirmed, live_requests: relay.records.length, exits, commands,
    final_source_sha256: sha(fs.readFileSync(path.join(project, 'source/inventory.mjs'))), finished: new Date().toISOString(),
    document_reading: 'OPEN until actual model documents and implementation are independently read',
    final_candidate_acceptance: 'OPEN: development candidate, GUI/platform/stability gates separate'});
  console.log(JSON.stringify({native_real_delivery: true, live_requests: relay.records.length, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  save('sdk-events.json', [...events, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  await relay.close();
}
