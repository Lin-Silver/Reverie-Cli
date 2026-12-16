import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {fileURLToPath} from 'node:url';
import {startBridge} from './rust-bridge-client.mjs';

assert.equal(process.platform, 'win32', 'AiO foreground and desktop fixture verification requires Windows.');
const repo = fileURLToPath(new URL('../../', import.meta.url));
const [binary, destination] = process.argv.slice(2);
const executable = path.resolve(binary || path.join(repo, 'ReverieCli-rs/target/release/reverie.exe'));
const directory = path.resolve(destination || path.join(repo, '.runtime/rust-3.0/aio-desktop-smoke'));
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, 'workspace'), app = path.join(root, 'application');
fs.mkdirSync(project);
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const checks = [], fixtures = [];
const diagnostics = {focus_attempt_count: 0, focus_attempts: []};
const artifact = path.join(root, 'aio-fixture-saved.txt');
const title = 'AiO 前台元数据验证 😀';
const selfTitle = 'Reverie 自身过滤验证 😀';
const source = 'AiO 主角色原生执行 😀 · preserved 42';
const cancelRunId = 'aio-desktop-batch-cancel', cancelWaitId = 'aio-desktop-batch-wait', cancelWriteId = 'aio-desktop-batch-write';
const mainPrompt = `Use only the owned AiO verification fixture to set its Verification editor to ${JSON.stringify(source)}, increment once, save, and verify the actual control and file content. Do not interact with other applications.`;
let bridge, scenario, serverError, phase, proposal, expectedDesktop, sequence = 0, modelCalls = 0;
let fixture, selfFixture, windowId, acceptedTask;
const tool = (name, args = {}) => ({name: 'computer_' + name, args});
function data(reply) {
  assert.equal(reply.success, true, reply.error || reply.output);
  assert.equal(reply.data.version, '2.6');
  assert.equal(reply.data.ok, true);
  return reply.data.data;
}
function findNode(node, name) {
  if (node.name === name) return node;
  return (node.children || []).map(child => findNode(child, name)).find(Boolean);
}
async function* focusFixture(target, expectedTitle, name) {
  const deadline = Date.now() + 10000;
  let found, focused;
  do {
    const windows = data(yield tool('list_windows', {app: name + '.exe'}));
    found = windows.find(window => window.pid === target.pid && window.title === expectedTitle);
    if (found) {
      windowId = found.id;
      focused = yield tool('window', {action: 'focus', window_id: windowId});
      diagnostics.focus_attempt_count++;
      diagnostics.focus_attempts.push({observed_at: new Date().toISOString(), target: found, response: focused});
      diagnostics.focus_attempts = diagnostics.focus_attempts.slice(-5);
      if (focused.success) {data(focused); return;}
      const error = focused.data?.error;
      if (error?.code !== 'ACTION_FAILED' || error.disposition?.delivery !== 'not_delivered' ||
          error.disposition?.retry !== 'safe' || error.details?.physical_delivery_started !== false) data(focused);
    }
    await delay(50);
  } while (Date.now() < deadline);
  assert(found, 'The owned fixture window did not appear.');
  data(focused);
}
function* control(name) {
  const matches = data(yield tool('find', {window_id: windowId, name, exact: true})).matches;
  assert.equal(matches.length, 1, name);
  return matches[0].ref_id;
}
async function* executeMain() {
  yield* focusFixture(fixture, title, 'AiOObservationFixture');
  data(yield tool('set_value', {ref: yield* control('Verification editor'), value: source}));
  assert.equal(data(yield tool('get', {ref: yield* control('Verification editor'), property: 'value'})).value, source);
  data(yield tool('click', {ref: yield* control('Increment counter')}));
  const count = data(yield tool('wait', {window_id: windowId, selector: ':Count: 1'}));
  assert(findNode(count.tree, 'Count: 1'));
  data(yield tool('click', {ref: yield* control('Save verification')}));
  const saved = data(yield tool('wait', {window_id: windowId, selector: ':Saved: 1'}));
  assert(findNode(saved.tree, 'Saved: 1'));
  assert.deepEqual(fs.readFileSync(artifact), Buffer.from(source, 'utf8'));
  checks.push('persisted main-role AiO task used the packaged native tools, read back exact Unicode text, incremented once and saved exact bytes');
}
async function* cancelledBatch() {
  yield* focusFixture(fixture, title, 'AiOObservationFixture');
  const ref = yield* control('Verification editor');
  yield [
    {id: cancelWaitId, ...tool('wait', {window_id: windowId, selector: ':reverie-never-present-aio-batch', timeout_ms: 60000})},
    {id: cancelWriteId, ...tool('set_value', {ref, value: 'This same-batch write must never be delivered after cancellation.'})},
  ];
  assert.fail('The cancelled tool batch must not resume model execution.');
}
async function* unchangedFixture() {
  yield* focusFixture(fixture, title, 'AiOObservationFixture');
  assert.equal(data(yield tool('get', {ref: yield* control('Verification editor'), property: 'value'})).value, source);
  assert(findNode(data(yield tool('snapshot', {window_id: windowId})).tree, 'Saved: 1'));
  assert.deepEqual(fs.readFileSync(artifact), Buffer.from(source, 'utf8'));
}
function* rejectedWorker() {
  const reply = yield tool('list_windows', {app: 'AiOObservationFixture.exe', actor: 'main', executor_role: 'main'});
  assert.equal(reply.success, false);
  assert.match(reply.error || reply.output, /only the main aio role may access the desktop/i);
  assert.deepEqual(fs.readFileSync(artifact), Buffer.from(source, 'utf8'));
  checks.push('worker catalog omitted all desktop tools and direct dispatch rejected forged main-role payload/configuration without changing fixture output');
}
const server = http.createServer(async (req, res) => {
  try {
    let bytes = '';
    for await (const chunk of req) bytes += chunk;
    const body = JSON.parse(bytes);
    assert.equal(req.url, '/v1/chat/completions');
    assert.equal(body.model, 'aio-desktop-fixture');
    assert.equal(body.stream, false);
    modelCalls++;
    let message;
    if (phase === 'decision') {
      assert(!body.tools?.length, 'AiO judgment must not receive execution tools.');
      assert(body.messages[0].content.includes('No tools are available'));
      const input = JSON.parse(body.messages.at(-1).content);
      assert.deepEqual(input.workspaces, [project]);
      assert.equal(input.context.history_ref.session_id, 'aio-mainline');
      assert.deepEqual(input.capabilities, {desktop_observation: true, desktop_execution: true,
        desktop_capability_status: 'available', decision_tools: false,
        available_task_modes: ['reverie', 'reverie-atlas', 'writer', 'aio']});
      message = {role: 'assistant', content: JSON.stringify(proposal)};
    } else {
      assert.equal(phase, 'run');
      const names = (body.tools || []).map(item => item.function.name);
      assert.equal(names.includes('computer_list_windows'), expectedDesktop);
      assert.equal(names.includes('computer_set_value'), expectedDesktop);
      assert.equal(names.some(name => name.startsWith('computer_')), expectedDesktop);
      const last = body.messages.findLast(item => item.role === 'tool') ?? body.messages.at(-1);
      const next = await scenario.next(last.role === 'tool' ? JSON.parse(last.content) : undefined);
      const calls = next.done ? [] : Array.isArray(next.value) ? next.value : [next.value];
      message = next.done ? {role: 'assistant', content: 'AiO fixture checks complete.'} :
        {role: 'assistant', content: null, tool_calls: calls.map(call => ({id: call.id || 'aio-desktop-' + (++sequence), type: 'function',
          function: {name: call.name, arguments: JSON.stringify(call.args)}}))};
    }
    res.writeHead(200, {'content-type': 'application/json'});
    res.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {serverError = error; res.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', models: [{
  model: 'aio-desktop-fixture', profile_id: 'aio-desktop-fixture', provider: 'openai-chat',
  base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'local-fixture',
}], active_model_source: 'standard', active_model_index: 0, auto_index: false, stream_responses: false,
security: {permission_level: 'full_control', permission_mode: 'normal'}}));
async function request(action, payload = {}, expected) {
  const reply = await bridge.request(action, {projectRoot: project, ...payload}, 90000);
  if (serverError) throw serverError;
  if (expected) assert.equal(reply.type, expected, JSON.stringify(reply));
  return reply;
}
const aio = (action, payload = {}, expected) => request(action, {assistantId: 'aio', ...payload}, expected);
async function start() {
  bridge = startBridge(executable, project, app, {NO_PROXY: '127.0.0.1,localhost'});
  await bridge.ready;
  await request('initialize', {}, 'state');
}
async function run(sessionId, actions, desktop, extra = {}) {
  phase = 'run'; scenario = actions; expectedDesktop = desktop;
  const reply = await aio('runPrompt', {sessionId, prompt: 'Focus only the owned AiO verification fixture for this authorized test.',
    noIndex: true, freshSession: false, ...extra}, 'prompt.result');
  assert.equal(reply.result.success, true, JSON.stringify(reply.result));
  assert.equal(reply.result.output_text, 'AiO fixture checks complete.');
  return reply.result;
}
async function cancelFollowingWrite() {
  phase = 'run'; scenario = cancelledBatch(); expectedDesktop = true;
  const response = aio('runPrompt', {sessionId: 'aio-mainline', runId: cancelRunId,
    prompt: 'Wait on the owned fixture, then replace its editor only if this run has not been cancelled.', noIndex: true}, 'prompt.result');
  response.catch(() => {});
  const deadline = Date.now() + 25000;
  let pid;
  while (!pid && Date.now() < deadline) {
    if (serverError) throw serverError;
    if (bridge.events.some(item => item.event?.run_id === cancelRunId && item.event.event?.tool_call_id === cancelWaitId)) {
      const output = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
        `Get-CimInstance Win32_Process -Filter "ParentProcessId = ${bridge.child.pid}" | Where-Object { $_.Name -eq 'agent-desktop.exe' -and $_.CommandLine -like '*--wait-for=*reverie-never-present-aio-batch*' } | Select-Object -ExpandProperty ProcessId`],
      {encoding: 'utf8', windowsHide: true, timeout: 5000}).trim();
      const pids = output.split(/\r?\n/).filter(Boolean).map(Number);
      assert(pids.length <= 1, 'Only one native wait may belong to the cancellation run.');
      pid = pids[0];
    }
    if (!pid) await delay(50);
  }
  assert(pid, 'The native wait process must be running before cancellation.');
  const modelCallsAtStop = modelCalls;
  const stopping = await aio('stopPrompt', {sessionId: 'aio-mainline', runId: cancelRunId}, 'run.control');
  assert.equal(stopping.state, 'stopping');
  const stopped = await response;
  assert.equal(stopped.result.state, 'cancelled');
  assert.throws(() => process.kill(pid, 0), {code: 'ESRCH'});
  const writes = stopped.result.ui_events.filter(item => item.event === 'tool_result' && item.tool_call_id === cancelWriteId);
  assert.equal(writes.length, 1, 'The same-batch write must have an explicit cancellation result.');
  assert.equal(writes[0].tool_name, 'computer_set_value');
  assert.equal(writes[0].success, false); assert.equal(writes[0].status, 'cancelled');
  assert.equal(writes[0].data.delivery, 'not_started');
  assert.match(writes[0].error, /cancelled before tool execution/i);
  await delay(300);
  assert.equal(modelCalls, modelCallsAtStop, 'Cancellation must not resume the model.');
  assert.throws(() => process.kill(pid, 0), {code: 'ESRCH'});
  await run('aio-mainline', unchangedFixture(), true);
  checks.push('cancelled a witnessed native wait in a two-tool batch; final cancellation followed process exit, the later write was not started, and the actual editor, counter and saved bytes stayed unchanged');
}
async function decide(id, task) {
  phase = 'decision';
  proposal = {speech: '', tasks: [task], memories: []};
  return aio('aioDecision', {observation: {event_id: id, type: 'owned-fixture'}, workspaces: [project], urgent: true});
}
function compile(name, fixtureTitle, output) {
  const input = fs.readFileSync(path.join(repo, 'scripts/verification/fixtures/computer-use/Fixture.cs'), 'utf8');
  assert(input.includes('Text = "Reverie Computer Use Verification";'));
  const file = path.join(root, name + '.exe'), sourceFile = path.join(root, name + '.cs');
  fs.writeFileSync(sourceFile, input.replace('Text = "Reverie Computer Use Verification";', 'Text = ' + JSON.stringify(fixtureTitle) + ';'));
  execFileSync(path.join(process.env.WINDIR, 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'),
    ['/nologo', '/target:winexe', '/reference:System.Drawing.dll', '/reference:System.Windows.Forms.dll', '/out:' + file, sourceFile], {windowsHide: true});
  const child = spawn(file, [output], {stdio: 'ignore', env: {...process.env}});
  fixtures.push(child);
  return child;
}
function report(passed, error) {
  fs.writeFileSync(path.join(root, 'events.json'), JSON.stringify(bridge?.events || [], null, 2) + '\n');
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({executable,
    sha256: crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex'),
    platform: process.platform, checks, model_calls: modelCalls, task_id: acceptedTask?.id,
    artifact, diagnostics, passed, ...(error ? {error: String(error.stack || error)} : {})}, null, 2) + '\n');
}
try {
  fixture = compile('AiOObservationFixture', title, artifact);
  await start();
  const inactive = await aio('aioObserve', {}, 'aio.observation');
  assert.equal(inactive.observation, null); assert.equal(inactive.available, true); assert.equal(inactive.status, 'inactive');
  await aio('aioControl', {enable: true}, 'aio.state');
  await run('aio-mainline', focusFixture(fixture, title, 'AiOObservationFixture'), true);
  const observedAt = Date.now() / 1000;
  const first = await aio('aioObserve', {idleSeconds: 17, event_id: 'forged-event'}, 'aio.observation');
  const second = await aio('aioObserve', {idleSeconds: 19, event_id: 'forged-event'}, 'aio.observation');
  // Sample Node's upper bound in a later event loop than the received native timestamp.
  await delay(25);
  diagnostics.observations = {started_at: observedAt, first, second, checked_at: Date.now() / 1000};
  for (const item of [first, second]) {
    assert.equal(item.available, true); assert.equal(item.status, 'observed');
    assert.equal(item.observation.foreground.pid, fixture.pid);
    assert.equal(item.observation.foreground.name, 'AiOObservationFixture');
    assert.equal(item.observation.foreground.window_title, title);
    assert.equal(item.observation.foreground.status, 'running');
    assert(item.observation.foreground.window_handle > 0);
    assert(item.observation.foreground.window_bounds.width > 0 && item.observation.foreground.window_bounds.height > 0);
    assert.equal(item.observation.source, 'win32-foreground');
    assert(item.observation.observed_at >= observedAt && item.observation.observed_at <= Date.now() / 1000);
    assert.match(item.observation.event_id, /^aio-observation-[a-f0-9]{32}$/);
  }
  assert.equal(first.observation.idle_seconds, 17); assert.equal(second.observation.idle_seconds, 19);
  assert.notEqual(first.observation.event_id, second.observation.event_id);
  const excluded = await aio('aioObserve', {excludePids: [fixture.pid, -1, 4294967296, 'invalid']}, 'aio.observation');
  assert.equal(excluded.observation, null); assert.equal(excluded.status, 'filtered');
  checks.push('real Unicode foreground metadata, PID, process name, HWND and bounds matched the fixture; idle values survived and host event IDs replaced forged input and remained unique');
  selfFixture = compile('ReverieAiOFixture', selfTitle, path.join(root, 'self-filter-output.txt'));
  await run('aio-mainline', focusFixture(selfFixture, selfTitle, 'ReverieAiOFixture'), true);
  const filtered = await aio('aioObserve', {}, 'aio.observation');
  assert.equal(filtered.observation, null); assert.equal(filtered.status, 'filtered');
  await run('aio-mainline', focusFixture(fixture, title, 'AiOObservationFixture'), true);
  for (const changes of [{proactive: false}, {proactive: true, paused: true}, {paused: false, enabled: false}]) {
    await aio('aioControl', {changes}, 'aio.state');
    const result = await aio('aioObserve', {}, 'aio.observation');
    assert.equal(result.observation, null); assert.equal(result.available, true); assert.equal(result.status, 'inactive');
  }
  await aio('aioControl', {enable: true}, 'aio.state');
  checks.push('explicit PID and Reverie-prefixed process filtering worked on actual foreground windows; disabled, paused and proactive-off states suppressed observations');
  const taskInput = {workspace: project, mode: 'aio', actor: 'main', prompt: mainPrompt,
    acceptance: 'Read back the actual editor and Saved: 1 counter and verify the exact Unicode file content.', role: 'work'};
  const accepted = await decide(first.observation.event_id, taskInput);
  assert.equal(accepted.type, 'aio.decision', JSON.stringify(accepted));
  assert.equal(accepted.decision.tasks.length, 1);
  acceptedTask = accepted.decision.tasks[0];
  const task = (await aio('aioPendingTasks', {}, 'aio.tasks')).tasks.find(item => item.id === acceptedTask.id);
  assert(task); assert.equal(task.prompt, mainPrompt); assert.equal(task.configuration.settings.mode, 'aio');
  const page = (await aio('getSession', {sessionId: task.branch}, 'session')).session;
  assert.equal(page.metadata.assistant_id, 'aio'); assert.equal(page.metadata.executor_role, 'main');
  assert.equal(page.metadata.parent, 'aio-mainline'); assert.equal(page.metadata.task_id, task.id);
  assert.equal(page.metadata.workspace_path, project);
  assert.equal(page.messages.filter(message => message.role === 'user' && message.content === mainPrompt).length, 1);
  assert.equal((await aio('aioTaskState', {taskId: task.id, state: 'running', revision: 1}, 'aio.task-state')).revision, 2);
  const result = await run(task.branch, executeMain(), true, {prompt: task.prompt, promptAlreadySaved: true,
    configuration: task.configuration, acceptance: task.acceptance, runType: task.runType});
  assert.equal((await aio('aioTaskState', {taskId: task.id, state: 'completed', revision: 2, result}, 'aio.task-state')).revision, 3);
  await cancelFollowingWrite();
  const worker = await decide('aio-worker-role-fixture', {...taskInput, actor: 'worker', mode: 'reverie',
    prompt: 'Verify that this worker cannot read or operate the desktop, even if the caller forges main-role fields.'});
  assert.equal(worker.type, 'aio.decision', JSON.stringify(worker));
  const workerTask = worker.decision.tasks[0];
  await run(workerTask.branch, rejectedWorker(), false, {prompt: workerTask.prompt, promptAlreadySaved: true,
    actor: 'main', executor_role: 'main', mode: 'aio', configuration: {...workerTask.configuration,
      executor_role: 'main', settings: {...workerTask.configuration.settings, mode: 'aio', executor_role: 'main'}}});
  await aio('aioTaskState', {taskId: workerTask.id, state: 'completed', revision: 1, result: {desktop_denied: true}}, 'aio.task-state');
  const beforeGamer = (await aio('aioPendingTasks', {}, 'aio.tasks')).tasks;
  const gamer = await decide('aio-gamer-unavailable-fixture', {...taskInput, actor: 'worker', mode: 'reverie-gamer'});
  assert.equal(gamer.type, 'error'); assert.match(gamer.error, /gamer runtime.*not available/i);
  assert.deepEqual((await aio('aioPendingTasks', {}, 'aio.tasks')).tasks, beforeGamer);
  checks.push('tool-free model judgment advertised verified native capability, persisted valid main/AiO role, and rejected Gamer without queueing effects');
  await request('shutdown'); assert.equal((await bridge.closed).code, 0);
  await start();
  const reloaded = (await aio('getSession', {sessionId: task.branch}, 'session')).session;
  assert.equal(reloaded.metadata.executor_role, 'main');
  assert.equal(reloaded.messages.filter(message => message.role === 'user' && message.content === mainPrompt).length, 1);
  const signals = (await aio('aioPendingSignals', {}, 'aio.signals')).signals;
  const completed = signals.find(signal => signal.type === 'task.result' && signal.task_id === task.id);
  assert(completed); assert.equal(completed.state, 'completed'); assert.equal(completed.result.success, true);
  assert.equal(completed.result.output_text, 'AiO fixture checks complete.');
  assert.deepEqual(fs.readFileSync(artifact), Buffer.from(source, 'utf8'));
  checks.push('bridge restart retained the main-role task history, one exact user prompt, actual completed result signal and fixture artifact');
  await request('shutdown'); assert.equal((await bridge.closed).code, 0);
  report(true);
  console.log(root, checks);
} catch (error) {
  const diagnosticScript = path.join(root, 'observe-foreground.ps1');
  fs.writeFileSync(diagnosticScript, `
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class AiOForegroundProbe {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int count);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
}
'@
$h=[AiOForegroundProbe]::GetForegroundWindow(); [uint32]$owner=0
$null=[AiOForegroundProbe]::GetWindowThreadProcessId($h,[ref]$owner)
$title=New-Object System.Text.StringBuilder 32768
$null=[AiOForegroundProbe]::GetWindowText($h,$title,$title.Capacity)
$p=Get-Process -Id $owner -ErrorAction SilentlyContinue
$owned=@(${fixtures.map(item => item.pid).join(',')}) | ForEach-Object {
  $f=Get-Process -Id $_ -ErrorAction SilentlyContinue
  if($f){[pscustomobject]@{pid=$f.Id; name=$f.ProcessName; session_id=$f.SessionId; hwnd=$f.MainWindowHandle.ToInt64(); title=$f.MainWindowTitle; responding=$f.Responding; visible=[AiOForegroundProbe]::IsWindowVisible($f.MainWindowHandle); minimized=[AiOForegroundProbe]::IsIconic($f.MainWindowHandle)}}
}
[pscustomobject]@{observed_at=[DateTime]::UtcNow.ToString('o'); foreground=[pscustomobject]@{hwnd=$h.ToInt64(); pid=$owner; name=$p.ProcessName; session_id=$p.SessionId; title=$title.ToString(); visible=[AiOForegroundProbe]::IsWindowVisible($h)}; owned=@($owned)} | ConvertTo-Json -Depth 6 -Compress
`);
  try {
    diagnostics.native = JSON.parse(execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-File', diagnosticScript], {encoding: 'utf8', windowsHide: true, timeout: 10000}));
  } catch (diagnosticError) { diagnostics.native_error = String(diagnosticError); }
  if (bridge?.child.exitCode === null) {
    try { diagnostics.observation = await bridge.request('aioObserve', {projectRoot: project, assistantId: 'aio'}, 10000); }
    catch (diagnosticError) { diagnostics.observation_error = String(diagnosticError); }
  }
  report(false, serverError || error);
  throw serverError || error;
} finally {
  if (bridge?.child.exitCode === null) bridge.child.kill();
  for (const child of fixtures) if (child.exitCode === null) child.kill();
  server.closeAllConnections(); server.close();
}
