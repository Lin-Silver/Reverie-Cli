import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const assistant = process.argv.includes('--aio');
const [binary, destination] = process.argv.slice(2).filter(argument => argument !== '--aio');
const executable = path.resolve(binary || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(destination || '.runtime/rust-3.0/question-shutdown');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, 'project'), application = path.join(root, 'application');
fs.mkdirSync(project); fs.mkdirSync(path.join(application, '.reverie'), {recursive: true});
const executionRoot = assistant ? path.join(root, 'retained-execution') : project;
if (assistant) fs.mkdirSync(executionRoot);
fs.writeFileSync(path.join(executionRoot, 'effect.cjs'), "require('node:fs').appendFileSync('effect.txt','once\\n'); console.log('EFFECT_DONE');\n");
const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const identity = {executable, sha256: digest(executable), runner_sha256: digest(new URL(import.meta.url)), assistant, project, executionRoot};
const requests = [], transcript = [], processes = [], checks = [];
let bridge, fixtureFailure;
const save = (file, value) => fs.writeFileSync(path.join(root, file), JSON.stringify(value, null, 2));
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.method, 'POST'); assert.equal(request.url, '/v1/chat/completions');
    let bytes = ''; for await (const chunk of request) bytes += chunk;
    const body = JSON.parse(bytes), prompt = body.messages.findLast(message => message.role === 'user').content;
    assert.equal(request.headers.authorization, 'Bearer question-shutdown-fixture');
    assert.equal(body.model, 'question-shutdown-fixture');
    requests.push({utc: new Date().toISOString(), body}); save('http-requests.json', requests);
    const last = body.messages.at(-1);
    let delta;
    if (last.role === 'tool' && last.name === 'userInput') delta = {content: `DONE ${last.content}`};
    else {
      const command = prompt === 'PENDING' && last.role !== 'tool';
      delta = {tool_calls: [{index: 0, id: `fixture-${requests.length}`, type: 'function', function: {
        name: command ? 'command_exec' : 'userInput',
        arguments: JSON.stringify(command ? {command: `"${process.execPath}" effect.cjs`, timeout: 10}
          : {question: `Question ${prompt}`, options: ['A', 'B', 'C'], reason: 'Preserve this exact question 😀'}),
      }}]};
    }
    response.writeHead(200, {'content-type': 'text/event-stream'});
    response.end(`data: ${JSON.stringify({choices: [{index: 0, delta, finish_reason: delta.tool_calls ? 'tool_calls' : 'stop'}]})}\n\ndata: [DONE]\n\n`);
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(application, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  stream_responses: true, models: [{model: 'question-shutdown-fixture', profile_id: 'question-shutdown-profile',
    provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'question-shutdown-fixture', max_context_tokens: 65536}],
  active_model_source: 'standard', active_model_index: 0, security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
async function request(action, payload = {}, expected) {
  const reply = await bridge.request(action, {projectRoot: project, ...(assistant ? {assistantId: 'aio'} : {}),
    ...(assistant && action === 'runPrompt' ? {executionRoot} : {}), ...payload}, 30_000);
  transcript.push({action, payload, reply}); save('sdk-transcript.json', transcript);
  if (expected) assert.equal(reply.type, expected, JSON.stringify(reply));
  return reply;
}
async function start() {
  bridge = startBridge(executable, project, application);
  await bridge.ready; processes.push({pid: bridge.child.pid});
  await request('initialize', {}, 'state');
  if (assistant) await request('aioControl', {enable: true}, 'aio.state');
}
async function close() {
  if (!bridge) return;
  const current = bridge; await request('shutdown', {}, 'shutdown');
  const exit = await current.closed; processes.at(-1).exit = exit; save('processes.json', processes);
  assert.equal(exit.code, 0, JSON.stringify(exit)); bridge = undefined;
}
async function question(after) {
  for (let i = 0; i < 600; i++) {
    const item = bridge.events.slice(after).find(value => value.event?.type === 'user.question');
    if (item) return item.event;
    if (fixtureFailure) throw fixtureFailure;
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('No fresh user.question event.');
}
try {
  save('identity.json', identity);
  await start();
  const stopped = (await request('createSession', {name: 'Explicit Stop'}, 'session.created')).session.id;
  let after = bridge.events.length;
  const stopRun = request('runPrompt', {sessionId: stopped, prompt: 'STOP', noIndex: true}, 'prompt.result');
  const stopQuestion = await question(after);
  await request('stopPrompt', {sessionId: stopped, runId: stopQuestion.run_id}, 'run.control');
  assert.equal((await stopRun).result.state, 'cancelled');
  assert.equal((await request('resolveUserInput', {sessionId: stopped, runId: stopQuestion.run_id, questionId: stopQuestion.question_id, answer: 'stale'})).type, 'error');
  checks.push('Explicit Stop while waiting cancels the run and rejects its question.');
  const session = (await request('createSession', {name: 'Normal exit'}, 'session.created')).session.id;
  after = bridge.events.length;
  const running = request('runPrompt', {sessionId: session, prompt: 'PENDING', noIndex: true}, 'prompt.result');
  const pending = await question(after);
  if (assistant) {
    assert.equal((await request('pausePrompt', {sessionId: session, assistantId: undefined})).type, 'error');
    assert.equal((await request('pausePrompt', {sessionId: session}, 'run.control')).state, 'waiting_pause');
    assert.equal((await request('continuePrompt', {sessionId: session}, 'run.control')).state, 'running');
    const controls = bridge.events.filter(item => item.event?.type === 'run.control' && item.event.session_id === session);
    save('actual-control-owner-events.json', controls);
    assert(controls.some(item => item.event.state === 'waiting_pause'));
    assert(controls.some(item => item.event.state === 'running'));
    for (const item of controls) assert.equal(item.event.assistant_id, 'aio', 'Native manual control event lost its AiO owner.');
    checks.push('Native manual AiO controls reject a missing assistant owner and accept the owned pause/continue payload.');
  }
  const before = (await request('getSession', {sessionId: session}, 'session')).session;
  save('before-shutdown.json', {session: before, question: pending});
  assert.equal(fs.readFileSync(path.join(executionRoot, 'effect.txt'), 'utf8'), 'once\n');
  await close();
  const result = await running; save('shutdown-result.json', result);
  assert.equal(result.result.state, 'interrupted', 'Normal shutdown must preserve a resumable interruption.');
  await start();
  const count = requests.length;
  const recovered = (await request('getSession', {sessionId: session}, 'session')).session;
  save('after-restart.json', recovered);
  for (const message of before.messages) assert(recovered.messages.some(item => JSON.stringify(item) === JSON.stringify(message)), 'Historical message changed on restart.');
  assert.equal((await request('resolveUserInput', {sessionId: session, runId: pending.run_id, questionId: pending.question_id, answer: 'stale'})).type, 'error');
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(requests.length, count, 'Restart automatically replayed Provider work.');
  checks.push('Normal shutdown interrupts the pending run; cold restart preserves history and invalidates the old question without replay.');
  if (assistant) {
    const originalRuns = (await request('listConversationRuns', {sessionId: session})).runs;
    const originalSession = (await request('getSession', {sessionId: session}, 'session')).session;
    const foreign = path.join(root, 'foreign-execution'); fs.mkdirSync(foreign);
    fs.writeFileSync(path.join(foreign, 'sentinel.txt'), 'do not modify');
    for (const invalid of [{}, {executionRoot: foreign}]) {
      const rejected = await request('resumePrompt', {sessionId: session, noIndex: true, ...invalid});
      assert.equal(rejected.type, 'error'); assert.match(rejected.error, /execution root differs/i);
      assert.deepEqual((await request('listConversationRuns', {sessionId: session})).runs, originalRuns);
      assert.deepEqual((await request('getSession', {sessionId: session}, 'session')).session, originalSession);
      assert.equal(requests.length, count);
      assert.deepEqual(fs.readdirSync(foreign), ['sentinel.txt']);
      assert.equal(fs.readFileSync(path.join(foreign, 'sentinel.txt'), 'utf8'), 'do not modify');
    }
    assert(!fs.existsSync(path.join(project, 'effect.txt')));
    checks.push('Direct AiO SDK resume rejects omitted or foreign execution roots before Provider/tools, preserves original runs/session bytes and leaves foreign files untouched.');
  }
  after = bridge.events.length;
  let resumed = request('resumePrompt', {sessionId: session, noIndex: true, ...(assistant ? {executionRoot} : {})}, 'prompt.result');
  resumed.catch(() => {});
  let fresh = await question(after);
  assert.notEqual(fresh.question_id, pending.question_id); assert.notEqual(fresh.run_id, pending.run_id);
  assert.equal(fresh.question, pending.question); assert.deepEqual(fresh.options, pending.options); assert.equal(fresh.reason, pending.reason);
  assert.equal(requests.length, count, 'Re-asking must not replay prior Provider/tool work.');
  const reasked = fresh;
  await close();
  assert.equal((await resumed).result.state, 'interrupted', 'A second normal exit must keep the unanswered question resumable.');
  await start();
  assert.equal((await request('resolveUserInput', {sessionId: session, runId: reasked.run_id, questionId: reasked.question_id, answer: 'stale'})).type, 'error');
  after = bridge.events.length;
  resumed = request('resumePrompt', {sessionId: session, noIndex: true, ...(assistant ? {executionRoot} : {})}, 'prompt.result');
  resumed.catch(() => {});
  fresh = await question(after);
  assert.notEqual(fresh.question_id, reasked.question_id); assert.notEqual(fresh.run_id, reasked.run_id);
  assert.equal(fresh.question, pending.question); assert.deepEqual(fresh.options, pending.options); assert.equal(fresh.reason, pending.reason);
  assert.equal(requests.length, count, 'Repeated interruption replayed Provider/tool work.');
  checks.push('Exiting again during a re-asked question preserves the original unfinished call and invalidates the second question.');
  await request('resolveUserInput', {sessionId: session, runId: fresh.run_id, questionId: fresh.question_id, answer: 'B'}, 'user.resolved');
  const completed = await resumed; save('resume-result.json', completed);
  assert.equal(completed.result.state, 'completed');
  const delivered = JSON.parse(requests.at(-1).body.messages.at(-1).content);
  assert.equal(delivered.success, true); assert.equal(delivered.output, 'B');
  assert.equal(fs.readFileSync(path.join(executionRoot, 'effect.txt'), 'utf8'), 'once\n');
  const final = (await request('getSession', {sessionId: session}, 'session')).session; save('final-session.json', final);
  assert.equal(final.messages.filter(item => item.role === 'user').length, 1);
  checks.push('Explicit resume re-asks the exact unfinished question with fresh IDs, delivers the new answer and does not repeat the prior command or user turn.');
  await close();
  for (const cancelled of [false, true]) {
    await start();
    const acceptedSession = (await request('createSession', {name: `Accepted ${cancelled ? 'cancellation' : 'answer'}`}, 'session.created')).session.id;
    after = bridge.events.length;
    const acceptedRun = request('runPrompt', {sessionId: acceptedSession, prompt: `ACCEPTED_${cancelled}`, noIndex: true}, 'prompt.result');
    const acceptedQuestion = await question(after);
    await request('resolveUserInput', {sessionId: acceptedSession, runId: acceptedQuestion.run_id, questionId: acceptedQuestion.question_id, answer: 'B', cancelled}, 'user.resolved');
    await close();
    const acceptedResult = await acceptedRun;
    assert.notEqual(acceptedResult.result.state, 'interrupted', 'Shutdown reclassified an already accepted decision as unanswered.');
    const acceptedCount = requests.length;
    await start();
    const acceptedHistory = (await request('getSession', {sessionId: acceptedSession}, 'session')).session;
    save(`accepted-${cancelled}-restart.json`, {result: acceptedResult, session: acceptedHistory});
    const decision = JSON.parse(acceptedHistory.messages.findLast(message => message.role === 'tool' && message.name === 'userInput').content);
    assert.equal(decision.success, !cancelled);
    if (cancelled) assert.match(decision.error, /User cancelled the question/);
    else assert.equal(decision.output, 'B');
    assert.equal(decision.data?.interrupted_question, undefined);
    await new Promise(resolve => setTimeout(resolve, 150));
    assert.equal(requests.length, acceptedCount, 'Restart replayed an accepted decision.');
    await close();
    checks.push(`An accepted ${cancelled ? 'cancellation' : 'answer'} survives immediate normal shutdown and restart without becoming an unanswered question.`);
  }
  save('report.json', {passed: true, checks, identity, processes, provider_requests: requests.length,
    scope: 'Real Rust SDK and persistent sessions with a loopback protocol fixture; optional --aio covers native AiO ownership and retained execution-root restart. Not model-quality, Electron isolation, abnormal-exit or full-product acceptance.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  save('failure.json', {passed: false, error: String(error.stack || error), checks, identity, processes, provider_requests: requests.length});
  console.error(error); process.exitCode = 1;
} finally {
  if (bridge) await close().catch(error => save('cleanup-failure.json', {error: String(error)}));
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
