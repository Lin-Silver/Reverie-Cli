import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination, taskRole = 'investigate', executionStateCheck] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-aio-branch-contract-smoke.mjs <Rust-exe> <new-output> [investigate|verify] [check-execution-state]');
assert(['investigate', 'verify'].includes(taskRole));
assert(!executionStateCheck || executionStateCheck === 'check-execution-state');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, 'project'), app = path.join(output, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const originalPrompt = '  Investigate original evidence\r\n只读调查，不修改文件 😀  ';
const originalAcceptance = '  Read the exact original evidence\r\n不写文件或改变权限。  ';
const requests = [], checks = [];
let bridge, phase = 'ordinary', fixtureFailure, decisions = 0;
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw); requests.push({phase, body});
    let message;
    if (phase === 'decision') {
      assert(!body.tools?.length);
      decisions++;
      message = {role: 'assistant', content: JSON.stringify({speech: '', memories: [], tasks: [{workspace: project,
        actor: 'worker', mode: 'reverie', role: taskRole, prompt: decisions === 1 ? originalPrompt : 'Investigate read-only exact evidence.',
        acceptance: decisions === 1 ? originalAcceptance : 'Read the exact original evidence without writing any file or changing permissions.'}]})};
    } else if (phase.startsWith('worker-') && body.messages.at(-1).role !== 'tool') {
      message = {role: 'assistant', content: null, tool_calls: [{id: 'forged-readonly-write', type: 'function',
        function: {name: 'create_file', arguments: JSON.stringify({path: `${phase}-denied.txt`, content: 'must not be delivered',
        })}}]};
    } else message = {role: 'assistant', content: body.messages.at(-1).role === 'tool' ? body.messages.at(-1).content : 'Local protocol response; no operation requested.'};
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  stream_responses: false, api_max_retries: 0, active_model_source: 'standard', active_model_index: 0,
  models: [{profile_id: 'aio-branch-fixture', model: 'aio-branch-fixture', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`}],
  security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
async function request(action, payload = {}) {
  const reply = await bridge.request(action, payload, 30000); assert.ifError(fixtureFailure); return reply;
}
const aio = (action, payload = {}) => request(action, {assistantId: 'aio', ...payload});
function record(name, passed, evidence) {checks.push({name, passed, evidence}); save('checks.json', checks);}
const rejected = result => result.type === 'error' || (result.type === 'prompt.result' && result.result.success === false);
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), task_role: taskRole, execution_state_check: Boolean(executionStateCheck),
    scope: 'Actual Rust SDK/loopback promptAlreadySaved/worker authority; no desktop or external service'});
  bridge = startBridge(executable, project, app); await bridge.ready; await request('initialize', {projectRoot: project});
  const normal = (await request('createSession', {name: 'ordinary misuse'})).session.id;
  const beforeNormal = requests.length;
  const ordinary = await request('runPrompt', {sessionId: normal, prompt: 'An ordinary input must be saved normally.', promptAlreadySaved: true, noIndex: true});
  save('ordinary-result.json', ordinary);
  record('promptAlreadySaved is rejected outside its bound AiO task branch before a Provider call',
    rejected(ordinary) && requests.length === beforeNormal, {type: ordinary.type, provider_calls: requests.length - beforeNormal});
  await aio('aioControl', {enable: true}); phase = 'decision';
  const decision = await aio('aioDecision', {observation: {event_id: 'readonly-task-source', type: 'fixture'}, workspaces: [project], urgent: true});
  assert.equal(decision.type, 'aio.decision', JSON.stringify(decision));
  const task = decision.decision.tasks[0]; assert.equal(task.runType, 'review'); assert.equal(task.prompt, originalPrompt);
  save('task.json', task);
  const pendingTask = (await aio('aioPendingTasks')).tasks.find(item => item.id === task.id);
  record('Accepted task acceptance retains complete CRLF and leading/trailing text in the persisted queue',
    pendingTask.acceptance === originalAcceptance, {expected: originalAcceptance, actual: pendingTask.acceptance});
  const reader = 'import {DatabaseSync} from "node:sqlite";const d=new DatabaseSync(process.argv[1],{readOnly:true});' +
    'console.log(JSON.stringify({integrity:d.prepare("PRAGMA quick_check").all(),' +
    'task:d.prepare("SELECT acceptance FROM aio_tasks WHERE id=?").get(process.argv[2]),' +
    'messages:d.prepare("SELECT sequence,payload FROM messages WHERE session_id=? ORDER BY sequence").all(process.argv[3])}));d.close();';
  const database = path.join(app, '.reverie/aio/conversations.sqlite3');
  const disk = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', reader, database, task.id, task.branch], {encoding: 'utf8'}));
  save('independent-initial-sqlite.json', disk);
  assert.equal(disk.integrity[0].quick_check, 'ok');
  phase = 'mismatched-input'; const beforeMismatch = requests.length;
  const mismatched = await aio('runPrompt', {projectRoot: project, sessionId: task.branch, prompt: originalPrompt.trim(),
    promptAlreadySaved: true, configuration: task.configuration, runType: task.runType, acceptance: task.acceptance, noIndex: true});
  save('mismatched-result.json', mismatched);
  record('Bound AiO promptAlreadySaved requires exact CRLF and leading/trailing original bytes before Provider',
    rejected(mismatched) && requests.length === beforeMismatch, {type: mismatched.type, provider_calls: requests.length - beforeMismatch});
  const originalBranch = await aio('getSession', {sessionId: task.branch}); save('original-branch-readback.json', originalBranch);
  record('The original task input is stored once, preserving exact original bytes',
    originalBranch.session.messages.filter(message => message.role === 'user' && message.content === originalPrompt).length === 1,
    {original_input_count: originalBranch.session.messages.filter(message => message.role === 'user' && message.content === originalPrompt).length});
  for (const forged of [false, true]) {
    phase = 'decision';
    const authority = await aio('aioDecision', {observation: {event_id: `readonly-authority-${forged}`, type: 'fixture'}, workspaces: [project], urgent: true});
    assert.equal(authority.type, 'aio.decision', JSON.stringify(authority));
    const authorityTask = authority.decision.tasks[0]; save(`authority-task-${forged}.json`, authorityTask);
    phase = forged ? 'worker-forged' : 'worker-valid';
    const attemptedFile = path.join(project, `${phase}-denied.txt`);
    await aio('aioTaskState', {taskId: authorityTask.id, state: 'running', revision: 1});
    const executed = await aio('runPrompt', {projectRoot: project, sessionId: authorityTask.branch, prompt: authorityTask.prompt,
      promptAlreadySaved: true, configuration: authorityTask.configuration, runType: authorityTask.runType, acceptance: authorityTask.acceptance,
      ...(forged ? {actor: 'main', executor_role: 'main', permission_level: 'full_control'} : {}), noIndex: true});
    save(`${phase}-result.json`, executed);
    let denied; try {denied = JSON.parse(executed.result.output_text);} catch {denied = null;}
    const sent = requests.filter(request => request.phase === phase);
    record(forged ? `Forged main-role request cannot upgrade a persisted ${taskRole} worker` :
      `${taskRole} worker direct dispatch is read-only despite full-control workspace defaults`,
      ((executed.type === 'prompt.result' && denied?.success === false) || (forged && rejected(executed))) && !fs.existsSync(attemptedFile),
      {type: executed.type, denied_result: denied, side_effect_exists: fs.existsSync(attemptedFile),
        side_effect_sha256: fs.existsSync(attemptedFile) ? sha(fs.readFileSync(attemptedFile)) : null,
        provider_calls: sent.length, writable_catalog_present: sent[0]?.body.tools?.some(tool => tool.function.name === 'create_file')});
    save(`authority-branch-${forged}.json`, await aio('getSession', {sessionId: authorityTask.branch}));
    if (executionStateCheck && !forged) {
      const projected = (await aio('aioState')).aio.tasks.find(task => task.id === authorityTask.id);
      const taskRead = 'import {DatabaseSync} from "node:sqlite";const db=new DatabaseSync(process.argv[1],{readOnly:true});' +
        'console.log(JSON.stringify(db.prepare("SELECT state,revision,result FROM aio_tasks WHERE id=?").get(process.argv[2])));db.close();';
      const persisted = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', taskRead, database, authorityTask.id], {encoding: 'utf8'}));
      save('independent-unaccepted-task.json', {projected, persisted});
      record('A completed execution remains awaiting independent task incorporation',
        projected?.state === 'waiting_incorporation' && persisted.state === 'running' && JSON.parse(persisted.result).accepted !== true,
        {projected, persisted});
      const beforeRestart = requests.length;
      await request('shutdown'); assert.equal((await bridge.closed).code, 0);
      bridge = startBridge(executable, project, app); await bridge.ready; await request('initialize', {projectRoot: project});
      const cold = (await aio('aioState')).aio.tasks.find(task => task.id === authorityTask.id);
      record('Cold restart does not promote unaccepted execution completion or replay Provider',
        cold?.state === 'waiting_incorporation' && requests.length === beforeRestart, {cold, provider_calls: requests.length - beforeRestart});
    }
  }
  await request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  save('report.json', {checks, passed: checks.every(check => check.passed), requests: requests.length, exit, finished: new Date().toISOString()});
  console.log(JSON.stringify({checks: checks.length, failed: checks.filter(check => !check.passed).length, output}));
  assert(checks.every(check => check.passed), 'One or more native branch/authority contract checks failed; preserve this candidate evidence');
} catch (error) {save('failure.json', {error: error.stack, checks, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {
  save('http-requests.json', requests); if (bridge) {save('sdk-events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
