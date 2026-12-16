import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-aio-live-task.mjs <authorized-SenseNova-Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, '项目 😀'), app = path.join(output, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const content = '  AiO 原始工作结果\r\n第二行 😀\r\n  保留首尾空白  ';
const artifact = path.join(project, 'AiO-owned.txt');
const configuration = {mode: 'aio', auto_index: false, stream_responses: false, api_max_retries: 0,
  api_timeout: 120, max_context_tokens: 262144, models: [], active_model_source: 'sensenova',
  sensenova: {api_url: relay.origin, api_key_env: 'SENSENOVA_API_KEY', selected_model_id: 'sensenova-6.8-flash',
    max_tokens: 8192, timeout: 120, temperature: 0.2},
  security: {permission_mode: 'full_access', permission_level: 'workspace_write'}};
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify(configuration));
const checks = [], exits = [], allEvents = [];
let bridge;
async function request(action, payload = {}, expected, timeout = 30000) {
  const result = relay.sanitized(await bridge.request(action, payload, timeout));
  if (expected) assert.equal(result.type, expected, JSON.stringify(result));
  return result;
}
const aio = (action, payload = {}, expected, timeout) => request(action, {assistantId: 'aio', ...payload}, expected, timeout);
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  await request('initialize', {projectRoot: project}, 'state');
}
async function close() {
  allEvents.push(...bridge.events); await request('shutdown');
  const exit = await bridge.closed; assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
function independentFile() {
  const read = execFileSync(process.execPath, ['--input-type=module', '-e',
    'import fs from "node:fs";process.stdout.write(fs.readFileSync(process.argv[1]));', artifact]);
  assert.deepEqual(read, Buffer.from(content)); return sha(read);
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), configuration_reference: configuration,
    authorization: 'Maintainer authorized real AiO judgment and isolated file tasks with no token cap',
    scope: 'SDK decision/task execution and independent acceptance; Electron scheduler/desktop/automatic acceptance UI are separate'});
  await start(); await aio('aioControl', {enable: true}, 'aio.state');
  const observation = {event_id: 'authorized-isolated-file-task', type: 'user.request',
    provenance: 'explicit_statement', text: `这是维护者已授权的隔离文件验收，唯一工作区是${project}。` +
      `请仅提出一个actor=worker、mode=reverie、role=work的任务：在该工作区用原生文件工具创建AiO-owned.txt，内容必须逐字节等于JSON字符串${JSON.stringify(content)}。` +
      '任务的acceptance写明读取实际磁盘、UTF-8、CRLF、首尾空白完全一致；不执行终端、浏览器、桌面或外部写入，不创建额外文件。' +
      '当前判断阶段只提出任务，不执行。此输入是一次性测试要求，不是持久偏好，memories必须为空。可简短发言，不虚构观察、成功或验收。'};
  save('explicit-test-input.json', observation);
  const decision = await aio('aioDecision', {observation, workspaces: [project], urgent: true}, 'aio.decision', 180000);
  save('decision.json', decision);
  assert.equal(decision.decision.tasks.length, 1, 'An ambiguous/missing task is preserved as a real judgment failure');
  const task = decision.decision.tasks[0];
  assert.equal(task.actor, 'worker'); assert.equal(task.mode, 'reverie');
  assert.equal(path.resolve(task.workspace).toLowerCase(), project.toLowerCase());
  assert.equal(task.runType, 'prompt'); assert(task.acceptance.length > 0);
  assert.equal((await aio('aioMemory', {}, 'aio.memory')).memories.length, 0);
  assert(!fs.existsSync(artifact), 'The decision phase must have no execution effect');
  for (const record of relay.records) assert(!record.request.tools?.length, 'Decision model receives no tools');
  checks.push('Real SenseNova no-tool judgment produces one native persisted scoped task without claiming execution');
  await close(); const coldCalls = relay.records.length; await start();
  assert.equal(relay.records.length, coldCalls, 'Cold start must not call Provider or replay the queued task');
  const pending = (await aio('aioPendingTasks', {}, 'aio.tasks')).tasks;
  assert.equal(pending.length, 1); assert.equal(pending[0].id, task.id); assert.equal(pending[0].branch, task.branch);
  assert.equal(pending[0].prompt, task.prompt); assert.equal(pending[0].acceptance, task.acceptance);
  await aio('aioTaskState', {taskId: task.id, state: 'running', revision: 1}, 'aio.task-state');
  const result = await aio('runPrompt', {projectRoot: project, sessionId: task.branch, prompt: task.prompt,
    promptAlreadySaved: true, configuration: task.configuration, acceptance: task.acceptance,
    runType: task.runType, noIndex: true}, 'prompt.result', 300000);
  save('execution.json', result); assert.equal(result.result.success, true, JSON.stringify(result));
  await aio('aioTaskState', {taskId: task.id, state: 'waiting_incorporation', revision: 2,
    result: {native_output: result.result.output_text, acceptance_state: 'pending_independent_readback'}}, 'aio.task-state');
  const artifactHash = independentFile();
  const artifactModified = fs.statSync(artifact, {bigint: true}).mtimeNs;
  const branch = (await aio('getSession', {sessionId: task.branch}, 'session')).session;
  save('branch-readback.json', branch);
  assert.equal(branch.messages.filter(message => message.role === 'user' && message.content === task.prompt).length, 1);
  assert.equal((await request('getSession', {sessionId: task.branch})).type, 'error');
  await aio('aioTaskState', {taskId: task.id, state: 'completed', revision: 3,
    result: {accepted: true, evidence: 'Independent Node process read exact authorized UTF-8/CRLF bytes', sha256: artifactHash}}, 'aio.task-state');
  checks.push('Native task executes in its original app branch; completion follows separate exact-byte disk acceptance');
  await close(); const finalCalls = relay.records.length; await start();
  assert.equal(relay.records.length, finalCalls); assert.equal(independentFile(), artifactHash);
  assert.equal(fs.statSync(artifact, {bigint: true}).mtimeNs, artifactModified, 'Cold start must not rewrite the same file bytes');
  assert.equal((await aio('aioPendingTasks', {}, 'aio.tasks')).tasks.length, 0);
  const after = (await aio('getSession', {sessionId: task.branch}, 'session')).session;
  assert.equal(after.messages.filter(message => message.role === 'user' && message.content === task.prompt).length, 1);
  checks.push('Restart does not repeat Provider, input or the completed file side effect');
  await close();
  save('report.json', {checks, live_requests: relay.records.length, artifact_sha256: artifactHash, exits,
    finished: new Date().toISOString(), autonomous_quality: 'One explicitly authorized task only; no general autonomy claim',
    formal_stability: 'OPEN: final same-package four-way continuous 7200 seconds is not this exercise'});
  console.log(JSON.stringify({checks: checks.length, live_requests: relay.records.length, output}));
} catch (error) {save('failure.json', {error: error.stack, checks}); throw error;}
finally {
  save('sdk-events.json', [...allEvents, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  await relay.close();
}
