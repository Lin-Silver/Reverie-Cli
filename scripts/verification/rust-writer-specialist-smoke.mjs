import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import http from 'node:http';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
assert(binary && destination, 'Pass a Rust executable and an isolated evidence directory.');
const executable = path.resolve(binary), directory = path.resolve(destination);
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '原稿与记忆 😀'), app = path.join(root, 'application');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const checks = [], requests = [];
let bridge, failure, sequence = 0;
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw);
    assert.equal(request.url, '/v1/chat/completions');
    assert.equal(body.model, 'writer-specialist-fixture');
    assert.equal(body.stream, false);
    requests.push({url: request.url, body});
    const last = body.messages.at(-1);
    let message;
    if (!body.tools?.length) {
      assert(body.messages.some(item => String(item.content).includes('Consolidate the following context')),
        'Only the native compaction path may omit the Writer tools in this fixture');
      message = {role: 'assistant', content: 'The native Writer project retains the complete manuscript and explicit story facts on disk. Resume the bound project and inspect its actual state.'};
    } else if (last.role === 'tool') message = {role: 'assistant', content: last.content};
    else {
      const input = JSON.parse(body.messages.findLast(item => item.role === 'user').content);
      const canonical = {writer_memory: 'novel_context_manager', story_context: 'novel_context_manager', story_consistency: 'consistency_checker', story_analyzer: 'plot_analyzer'}[input.name] || input.name;
      assert(body.tools.some(tool => tool.function.name === canonical), 'The native mode must declare the called specialist.');
      for (const name of ['novel_context_manager', 'consistency_checker']) {
        const definition = body.tools.find(tool => tool.function.name === name);
        assert.equal(definition?.function.parameters.properties.output_dir?.type, 'string',
          `${name} must expose the same custom output root that its native dispatcher accepts`);
      }
      assert(!body.tools.some(tool => ['command_exec', 'create_file', 'browser', 'file_ops'].includes(tool.function.name)));
      message = {role: 'assistant', content: null, tool_calls: [{id: 'specialist-' + ++sequence, type: 'function', function: {name: input.name, arguments: JSON.stringify(input.args)}}]};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {
    failure = error;
    response.writeHead(400, {'content-type': 'application/json'});
    response.end(JSON.stringify({error: {message: error.message}}));
  }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'writer', active_model_source: 'standard', active_model_index: 0,
  models: [{profile_id: 'writer-specialist-fixture', model: 'writer-specialist-fixture', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`}],
  auto_index: false, stream_responses: false, security: {permission_level: 'workspace_write', permission_mode: 'default'}}));
async function request(action, payload = {}, type) {
  const reply = await bridge.request(action, payload, 30000);
  if (failure) throw failure;
  if (type) assert.equal(reply.type, type, JSON.stringify(reply));
  return reply;
}
async function start() {
  bridge = startBridge(executable, project, app);
  await bridge.ready; await request('initialize', {projectRoot: project}, 'state');
}
async function close() {
  if (!bridge) return;
  await request('shutdown', {}, 'shutdown'); assert.equal((await bridge.closed).code, 0); bridge = undefined;
}
let session;
async function tool(name, args, success = true) {
  const reply = await request('runPrompt', {sessionId: session, projectRoot: project, noIndex: true, prompt: JSON.stringify({name, args})}, 'prompt.result');
  assert.equal(reply.result.success, true, JSON.stringify(reply));
  const result = JSON.parse(reply.result.output_text);
  assert.equal(result.success, success, JSON.stringify(result));
  return result;
}
const id = '原生故事';
const statePath = path.join(project, 'novels', id, 'tracking/state.json');
try {
  await start(); session = (await request('createSession', {name: 'Writer specialist native fixture'}, 'session.created')).session.id;
  const catalog = await request('listTools', {sessionId: session}, 'tools');
  for (const name of ['serial_novel', 'novel_context_manager', 'consistency_checker', 'plot_analyzer']) assert(catalog.tools.some(tool => tool.name === name));
  checks.push('Four native Writer specialist declarations preserve the restricted tool set');
  await tool('serial_novel', {action: 'bootstrap', novel_id: id, title: '保存原文', brief: '明确1000字短篇', target_chars: 1000, chapter_target_chars: 1000});
  const originalState = fs.readFileSync(statePath);
  await tool('novel_context_manager', {action: 'get_memory_stats', novel_id: id});
  assert(fs.readFileSync(statePath).equals(originalState), 'Reading a legacy project must not inject story_memory.');
  await tool('writer_memory', {action: 'add_character', novel_id: id, chapter: 1, data: {name: '林岚', description: '检修员\r\n逐字保留 😀', relationships: {周遥: '同行'}, unknown: {original: true}}});
  await tool('story_context', {action: 'add_location', novel_id: id, chapter: 1, data: {name: '泵站', description: '清晨的供水站', connections: ['河岸']}});
  const event = {action: 'add_plot_event', novel_id: id, chapter: 1, data: {summary: '复核原始日志', participants: ['林岚'], location: '泵站', consequences: ['决定复测']}};
  await tool('novel_context_manager', event); await tool('novel_context_manager', event);
  assert.equal(JSON.parse(fs.readFileSync(statePath)).story_memory.plot_events.length, 1);
  checks.push('Canonical and legacy aliases persist exact CJK/Emoji/CRLF, unknown fields and idempotent event retries');
  await tool('novel_context_manager', {action: 'start_chapter', novel_id: id, data: {title: '晨检', outline: '核对日志再做决定'}}, false);
  await tool('novel_context_manager', {action: 'finalize_chapter', novel_id: id, data: {content: '不能绕过控制卡与长度'}}, false);
  await tool('serial_novel', {action: 'configure', novel_id: id, data: Object.fromEntries(['world_bible', 'cast_bible', 'story_architecture', 'style_guide', 'roadmap'].map(key => [key, 'Explicit original facts for ' + key]))});
  await tool('novel_context_manager', {action: 'start_chapter', novel_id: id, chapter: 1, data: {title: '晨检', outline: '核对各条日志并明确下一步行动', scene_beats: ['观察水位', '比较记录', '决定复测']}});
  const prose = Array.from({length: 100}, (_, index) => `${index} 林岚记录这一格刻度，并把不同的测量结果留给下一班检修员。`).join('\n');
  await tool('novel_context_manager', {action: 'finalize_chapter', novel_id: id, chapter: 1, data: {content: prose, summary: '记录真实变化', key_events: ['核对日志'], characters_involved: ['林岚']}});
  assert(fs.readFileSync(path.join(project, 'novel', id, 'manuscript.txt'), 'utf8').includes(prose));
  checks.push('start/finalize reuse the actual native controls, quality gates, transaction and reader exports');
  for (const action of ['check_full', 'check_repetitions', 'check_contradictions', 'check_timeline', 'check_character', 'check_context']) {
    const result = await tool(action === 'check_repetitions' ? 'story_consistency' : 'consistency_checker', {action, content: '林岚今天核对日志。林岚今天核对日志。', novel_id: id, chapter: 1});
    assert.equal(result.data.semantic_consistency_verified, false);
    assert.equal(result.data.consistency_score, null);
    assert.equal(result.data.source_sha256, sha(Buffer.from('林岚今天核对日志。林岚今天核对日志。')));
  }
  for (const action of ['analyze_tone', 'detect_repetitions', 'check_character_voice', 'analyze_flow', 'summarize_arc']) {
    const result = await tool(action === 'check_character_voice' ? 'story_analyzer' : 'plot_analyzer', {action, content: 'Hope and fear. Hope and fear.', character: '林岚', dialogues: ['你带钥匙了吗？', '我检查过了。'], chapters: [[1, prose], [2, 'A quiet original ending.']]});
    if (action === 'check_character_voice') {assert.equal(result.data.consistency_score, null); assert.equal(result.data.dialogue_count, 2);}
  }
  checks.push('All six consistency actions and five plot actions run through actual Rust dispatch and retain evidence limits');
  const before = fs.readFileSync(statePath); await close(); await start();
  const loaded = await tool('novel_context_manager', {action: 'get_context', novel_id: id, chapter: 2});
  assert.equal(loaded.data.active_characters[0].description, '检修员\r\n逐字保留 😀');
  assert.equal(loaded.data.active_characters[0].unknown.original, true);
  assert.equal(loaded.data.active_locations[0].name, '泵站');
  assert(fs.readFileSync(statePath).equals(before));
  const stats = await tool('novel_context_manager', {action: 'get_memory_stats', novel_id: id});
  assert.equal(stats.data.memory.total_characters, 1); assert.equal(stats.data.memory.total_locations, 1); assert.equal(stats.data.memory.total_plot_events, 1);
  const disk = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', 'import fs from "node:fs"; const s=JSON.parse(fs.readFileSync(process.argv[1],"utf8")); console.log(JSON.stringify({memory:s.story_memory,chapters:s.completed_chapters}));', statePath], {encoding: 'utf8'}));
  assert.equal(disk.memory.characters.林岚.description, '检修员\r\n逐字保留 😀'); assert.equal(disk.chapters, 1);
  await tool('serial_novel', {action: 'complete', novel_id: id});
  const customId = 'custom-root-project', customOutput = '创作稿 😀';
  await tool('serial_novel', {action: 'bootstrap', novel_id: customId, title: 'Custom root', brief: 'Explicit short story',
    output_dir: customOutput, target_chars: 1000, chapter_target_chars: 1000});
  await tool('story_context', {action: 'add_character', novel_id: customId, output_dir: customOutput,
    data: {name: '谢雨迟', description: 'Only the explicitly bound custom-root novel'}});
  const customStats = await tool('novel_context_manager', {action: 'get_memory_stats', novel_id: customId, output_dir: customOutput});
  assert.equal(customStats.data.memory.total_characters, 1);
  await tool('consistency_checker', {action: 'check_full', novel_id: customId, output_dir: customOutput, content: '谢雨迟核对记录。'});
  const customState = JSON.parse(fs.readFileSync(path.join(project, customOutput, customId, 'tracking/state.json')));
  assert.equal(customState.story_memory.characters.谢雨迟.description, 'Only the explicitly bound custom-root novel');
  assert(!fs.existsSync(path.join(project, 'novels', customId)), 'Specialists must not silently use a default-root copy');
  checks.push('Public specialist declarations and actual aliases follow an explicit Unicode custom project output root');
  await close(); checks.push('New Rust process and independent file reader recover original story facts, prose and disk completion');
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({passed: true, checks, modelCalls: requests.length, root, project, appRoot: app, executable, exeSha256: sha(fs.readFileSync(executable)), scriptSha256: sha(fs.readFileSync(new URL(import.meta.url))), time: new Date().toISOString(), limitation: 'Loopback proves dispatch, permission scope and persistence; it does not prove model literary quality.'}, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, modelCalls: requests.length, root}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, error: error.stack, fixture_failure: failure?.stack,
    checks, executable, exeSha256: sha(fs.readFileSync(executable)), time: new Date().toISOString()}, null, 2));
  throw error;
} finally {
  fs.writeFileSync(path.join(root, 'requests.json'), JSON.stringify(requests, null, 2));
  if (bridge) {try {await close();} catch {bridge.child.kill();}}
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
