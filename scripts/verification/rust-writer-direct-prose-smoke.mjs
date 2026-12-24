import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-writer-direct-prose-smoke.mjs <Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true}); const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const prose = Array.from({length: 60}, (_, index) => `${index} 林岚核对这一处刻度，随后将独立的测量结果交给下一班检修员。`).join('\n');
const requests = [], replies = []; let bridge, fixtureFailure;
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const server = http.createServer(async (request, response) => {
  try {
    let bytes = ''; for await (const part of request) bytes += part;
    const body = JSON.parse(bytes); requests.push(body); save('requests.json', requests);
    const prompt = JSON.parse(body.messages.findLast(item => item.role === 'user').content);
    let message;
    if (body.messages.at(-1).role === 'tool') message = {role: 'assistant', content: body.messages.at(-1).content};
    else if (prompt.kind === 'direct') message = {role: 'assistant', content: prose};
    else message = {role: 'assistant', content: null, tool_calls: [{id: `writer-${requests.length}`, type: 'function',
      function: {name: 'serial_novel', arguments: JSON.stringify(prompt)}}]};
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'writer', auto_index: false,
  stream_responses: false, api_max_retries: 0, active_model_source: 'standard', active_model_index: 0,
  models: [{profile_id: 'writer-direct-fixture', model: 'writer-direct-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`}], security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
async function request(action, payload = {}) {const reply = await bridge.request(action, payload, 30000); assert.ifError(fixtureFailure); replies.push({action, reply}); save('sdk.json', replies); return reply;}
try {
  save('identity.json', {executable, exe_sha256: sha(executable), script_sha256: sha(new URL(import.meta.url)), time: new Date().toISOString()});
  bridge = startBridge(executable, project, app); await bridge.ready;
  await request('initialize', {projectRoot: project}); const session = (await request('createSession', {name: 'Direct prose disk recovery'})).session.id;
  const run = async (args, expectedSuccess = true) => {
    const reply = await request('runPrompt', {sessionId: session, prompt: JSON.stringify(args), noIndex: true});
    assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true, JSON.stringify(reply));
    if (args.kind !== 'direct') assert.equal(JSON.parse(reply.result.output_text).success, expectedSuccess, reply.result.output_text);
    return reply.result;
  };
  const id = 'direct-prose';
  await run({action: 'bootstrap', novel_id: id, title: '交班之前', brief: '明确1000字短篇', target_chars: 1000, chapter_target_chars: 1000});
  const blocked = await run({action: 'complete', novel_id: id}, false);
  const rejected = JSON.parse(blocked.output_text);
  assert.match(rejected.error, /Writer completion gates remain/);
  assert.deepEqual(rejected.data.writer_receipt, {version: 1, action: 'complete', draft: 'unknown', chapter_commit: 'unknown',
    delivery: 'incomplete', reason: 'completion_blocked'});
  const resultFor = result => {
    const events = result.ui_events.filter(event => event.event === 'tool_result' && event.tool_name === 'serial_novel');
    assert.equal(events.length, 1);
    assert.ok(events[0].tool_call_id);
    return events[0];
  };
  const failure = resultFor(blocked);
  assert.equal(failure.success, false);
  assert.equal(failure.status, 'error');
  assert.equal(failure.error, rejected.error);
  assert.deepEqual(failure.data.writer_receipt, rejected.data.writer_receipt);
  await run({action: 'configure', novel_id: id, data: Object.fromEntries(['world_bible', 'cast_bible', 'story_architecture', 'style_guide', 'roadmap'].map(key => [key, `Explicit ${key} facts`]))});
  await run({action: 'prepare_chapter', novel_id: id, chapter: 1, title: '原文', data: {outline: '核对刻度后交班', scene_beats: ['核对', '记录', '交接']}});
  const direct = await run({kind: 'direct', request: 'Write the prepared chapter as complete plain prose. The client must preserve and commit it through the native gates.'});
  const state = JSON.parse(fs.readFileSync(path.join(project, `novels/${id}/tracking/state.json`)));
  save('state-readback.json', state);
  assert.equal(state.completed_chapters, 1, 'A prepared complete direct-prose response must pass the same native commit path, rather than ending as chat-only success');
  const manuscript = fs.readFileSync(path.join(project, `novel/${id}/manuscript.txt`), 'utf8'); assert(manuscript.includes(prose));
  assert.equal(requests.filter(body => JSON.parse(body.messages.findLast(item => item.role === 'user').content).kind === 'direct').length, 2,
    'The direct prose and native tool result must stay in the same run without regenerating the full chapter');
  const chapter = resultFor(direct);
  assert.equal(chapter.data.writer_receipt.chapter_commit, 'committed');
  assert.equal(chapter.data.writer_receipt.delivery, 'unknown');
  const complete = resultFor(await run({action: 'complete', novel_id: id}));
  assert.equal(complete.data.writer_receipt.delivery, 'complete');
  const beforeRestart = requests.length;
  save('first-events.json', bridge.events);
  await request('shutdown'); assert.equal((await bridge.closed).code, 0);
  bridge = startBridge(executable, project, app); await bridge.ready;
  await request('initialize', {projectRoot: project});
  const history = (await request('getSession', {sessionId: session, select: false})).session.messages;
  for (const event of [failure, chapter, complete]) {
    const matches = history.filter(item => item.role === 'tool' && item.tool_call_id === event.tool_call_id);
    assert.equal(matches.length, 1);
    const saved = JSON.parse(matches[0].content);
    assert.equal(saved.success, event.success);
    assert.equal(saved.status, event.status);
    assert.equal(saved.error, event.error);
    assert.deepEqual(saved.data.writer_receipt, event.data.writer_receipt);
  }
  assert.equal(requests.length, beforeRestart, 'Reading saved receipts must not replay model requests');
  await request('shutdown'); assert.equal((await bridge.closed).code, 0);
  save('report.json', {passed: true, root, exe_sha256: sha(executable), scope: 'Real Rust/loopback direct prose → same native commit gates → disk export. Synthetic body tests mechanics only.'});
  console.log(JSON.stringify({passed: true, root}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: fixtureFailure?.stack}); throw error;}
finally {
  if (bridge) {save('events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
