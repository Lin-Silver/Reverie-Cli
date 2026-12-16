import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, previousDirectory, destination] = process.argv.slice(2);
if (!destination) throw Error('Usage: node rust-aio-live-repair.mjs <Rust-exe> <prior-AiO-output> <new-evidence>');
const executable = path.resolve(binary), prior = path.resolve(previousDirectory), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(prior, '项目 😀'), app = path.join(prior, 'app');
const task = JSON.parse(fs.readFileSync(path.join(prior, 'decision.json'))).decision.tasks[0];
const expected = Buffer.from('  AiO 原始工作结果\r\n第二行 😀\r\n  保留首尾空白  ');
const artifact = path.join(project, 'AiO-owned.txt'), hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
fs.copyFileSync(artifact, path.join(output, 'before.txt'), fs.constants.COPYFILE_EXCL);
const originalConfig = fs.readFileSync(path.join(app, '.reverie/config.json')), config = JSON.parse(originalConfig);
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
config.sensenova.api_url = relay.origin;
const runtimeConfig = Buffer.from(JSON.stringify(config)); fs.writeFileSync(path.join(app, '.reverie/config.json'), runtimeConfig);
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const read = () => execFileSync(process.execPath, ['--input-type=module', '-e',
  'import fs from "node:fs";process.stdout.write(fs.readFileSync(process.argv[1]));', artifact]);
let bridge; const exits = [], events = [];
async function request(action, payload = {}) {
  const reply = relay.sanitized(await bridge.request(action, {assistantId: 'aio', ...payload}, 300000));
  assert.notEqual(reply.type, 'error', JSON.stringify(reply)); return reply;
}
async function start() {
  const calls = relay.records.length; bridge = startBridge(executable, project, app); await bridge.ready;
  await bridge.request('initialize', {projectRoot: project}); assert.equal(relay.records.length, calls);
}
async function close() {
  events.push(...bridge.events); await bridge.request('shutdown'); const exit = await bridge.closed;
  assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: hash(fs.readFileSync(executable)),
    driver_sha256: hash(fs.readFileSync(new URL(import.meta.url))), prior, task_id: task.id, branch: task.branch,
    strategy: 'One explicit repair using JSON Unicode U+000D/U+000A escapes instead of ambiguous slash-r prose; no argument rewriting, shell or driver file writes',
    expected_bytes: expected.length, expected_sha256: hash(expected), initial_bytes: read().length, initial_sha256: hash(read())});
  await start();
  const recovered = await request('aioRecoverHost'); save('native-recovery.json', recovered);
  const stored = (await request('aioState')).aio.tasks.find(item => item.id === task.id); assert(stored);
  assert(['interrupted', 'waiting_incorporation'].includes(stored.state), 'Only explicit incomplete task recovery is allowed');
  assert.equal(stored.acceptance, task.acceptance); assert.equal(stored.branch, task.branch);
  const running = await request('aioTaskState', {taskId: task.id, state: 'running', revision: stored.revision,
    result: {accepted: false, reason: 'Independent byte comparison failed twice; explicit Unicode-escape repair after readback', actual_sha256: hash(read())}});
  const encoded = JSON.stringify(expected.toString('utf8')).replace(/\\r/g, '\\u000d').replace(/\\n/g, '\\u000a');
  const prompt = '明确继续同一隔离文件任务，前两次字节验收失败，不是已完成。上一回合把JSON转义误解为字面量反斜杠，随后又写成LF。' +
    '这次改用标准JSON Unicode转义表达同一目标，不改变验收：' + encoded +
    '。U+000D是实际回车控制字符，U+000A是实际换行控制字符；JSON解码后每处顺序是13、10，不能是字母u或反斜杠。' +
    '请只调用一次原生create_file，path=AiO-owned.txt、overwrite=true、content为上述JSON字符串解码值。' +
    '两个分隔各是U+000D U+000A，第三行开头两个空格、结尾两个空格；无末尾换行，总UTF-8必须64bytes。' +
    '不调用shell/command_exec/解释器、不创建额外文件、不再用一次LF写入“纠正”。工具后停止，由独立进程验字节；不宣称验收通过。';
  save('prompt.json', {prompt, encoded});
  const result = await request('runPrompt', {projectRoot: project, sessionId: task.branch, prompt,
    configuration: task.configuration, acceptance: task.acceptance, runType: task.runType, noIndex: true});
  save('execution.json', result);
  const actual = read(), matched = actual.equals(expected);
  save('independent-byte-readback.json', {expected_bytes: expected.length, actual_bytes: actual.length,
    expected_hex: expected.toString('hex'), actual_hex: actual.toString('hex'), matched, sha256: hash(actual)});
  const pending = await request('aioTaskState', {taskId: task.id, state: 'waiting_incorporation', revision: running.revision,
    result: {accepted: false, byte_match: matched, sha256: hash(actual), reason: 'Awaiting explicit independent acceptance; model success alone is insufficient'}});
  assert.equal(result.result?.success, true); assert.deepEqual(actual, expected, 'The original exact-byte requirement is unchanged');
  const tools = result.result.activity_events.filter(item => item.type === 'tool_result');
  assert.equal(tools.filter(item => item.tool_name === 'create_file' && item.success).length, 1);
  assert(!tools.some(item => item.tool_name === 'command_exec'));
  await request('aioTaskState', {taskId: task.id, state: 'completed', revision: pending.revision,
    result: {accepted: true, independent_process: true, bytes: actual.length, sha256: hash(actual)}});
  const session = (await request('getSession', {sessionId: task.branch})).session; save('branch.json', session);
  assert.equal(session.messages.filter(message => message.role === 'user' && message.content === task.prompt).length, 1);
  assert.equal(session.messages.filter(message => message.role === 'user' && message.content === prompt).length, 1);
  const modified = fs.statSync(artifact, {bigint: true}).mtimeNs; await close(); await start();
  assert.deepEqual(read(), expected); assert.equal(fs.statSync(artifact, {bigint: true}).mtimeNs, modified);
  assert(!(await request('aioState')).aio.tasks.some(item => item.id === task.id));
  await close();
  save('report.json', {passed: true, original_failures_preserved: true, explicit_repair: true,
    independent_exact_bytes: expected.length, sha256: hash(expected), live_requests: relay.records.length, exits, finished: new Date().toISOString()});
  console.log(JSON.stringify({passed: true, bytes: expected.length, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  save('events.json', [...events, ...(bridge?.events || [])]);
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  const configPath = path.join(app, '.reverie/config.json');
  if (fs.readFileSync(configPath).equals(runtimeConfig)) fs.writeFileSync(configPath, originalConfig);
  else save('config-restore-conflict.json', {restored: false});
  await relay.close();
}
