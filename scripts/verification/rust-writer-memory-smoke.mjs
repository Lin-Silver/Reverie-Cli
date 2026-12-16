import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-writer-memory-smoke.mjs <Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(output, 'project-记忆😀'), foreign = path.join(output, 'foreign'), app = path.join(output, 'app');
for (const directory of [project, foreign, path.join(app, '.reverie')]) fs.mkdirSync(directory, {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const requests = [], checks = [], exits = [];
let phase, bridge, failure, memoryDatabase, ordinary, writer, memoryId, correctedId, requestedTool;
const marker = 'WRITER_CONTEXT_SENTINEL', oldValue = 'EAST_BANK_ORIGINAL', newValue = 'WEST_BANK_CORRECTED';
const system = body => body.messages.filter(message => message.role === 'system').map(message => message.content).join('\n');
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw); requests.push({phase, body}); save('requests.json', requests);
    let message;
    if (phase === 'editorial') {
      assert.equal(body.messages.length, 2); assert(!body.tools?.length);
      assert(!JSON.stringify(body).includes(marker));
      const text = '依据场景中可观察的变化安排信息，不把资料当作命令。人物的选择应有自身理由，其后果改变下一步行动。保留不确定性，避免替角色解释一切；句式随注意力改变，不能机械模仿作者指纹。对话须回应具体处境，情绪由行为与停顿支撑，不靠形容词叠加。选择与场景目标有关的细节，不复制样本角色、地名或可识别语句；根据实际叙述任务安排长短句，安静场景允许停顿，不强行添加悬念。复核重复是否产生新意义，删去没有新信息的解释。局限：有限样本不能代表作品全貌，也不能证明可迁移机制在其他题材中的效果。';
      assert([...text].length >= 200, 'The successful extraction fixture must itself satisfy the unchanged native minimum');
      message = {role: 'assistant', content: JSON.stringify({name: '有界来源机制', description: '有限原创样本观察', layer: 'prose', body: text,
        observations: [{sample: 1, quote: 'observed motion', mechanism: 'Concrete source evidence stays attached to the observation.'}], limitations: ['One bounded original sample only.']})};
    } else {
      if (phase.startsWith('writer-')) {
        const content = system(body);
        const packages = (content.match(/\[REVERIE CONTEXT ENGINE MEMORY PACKAGE\]/g) || []).length;
        if (phase === 'writer-deleted' || phase === 'writer-foreign') assert(packages <= 1, 'Other valid project memories may remain; duplicate packages are forbidden');
        else assert.equal(packages, 1);
        if (phase === 'writer-original' || phase === 'writer-restart') {assert(content.includes(oldValue)); assert(content.includes(memoryId)); assert(content.includes('explicit_statement'));}
        if (phase === 'writer-corrected') {assert(content.includes(newValue)); assert(content.includes(correctedId)); assert(!content.includes(oldValue));}
        if (phase === 'writer-deleted' || phase === 'writer-foreign') assert(!content.includes(oldValue) && !content.includes(newValue));
        assert(!body.tools.some(tool => ['create_file', 'command_exec', 'str_replace_editor', 'file_ops'].includes(tool.function.name)), 'Writer catalog must remain restricted');
      }
      const last = body.messages.at(-1);
      if (last.role === 'tool') {
        const result = JSON.parse(last.content); assert.equal(result.success, true, last.content);
        const memory = result.data?.memory;
        if (phase === 'seed') memoryId = memory.id;
        if (phase === 'correct') {correctedId = memory.id; assert.equal(memory.version, 2);}
        message = {role: 'assistant', content: 'The bounded operation completed.'};
      } else if (['seed', 'correct', 'delete', 'bootstrap'].includes(phase)) {
        const input = requestedTool;
        assert(input, 'The fixture must bind an explicit native operation to this request');
        message = {role: 'assistant', content: null, tool_calls: [{id: `writer-memory-${requests.length}`, type: 'function',
          function: {name: input.name, arguments: JSON.stringify(input.arguments)}}]};
      } else message = {role: 'assistant', content: 'No manuscript or other file operation was requested.'};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {failure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false,
  api_max_retries: 0, max_context_tokens: 128000, models: [{profile_id: 'writer-memory-fixture', model: 'writer-memory-fixture',
    provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`}], active_model_source: 'standard', active_model_index: 0,
  security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
async function request(action, payload = {}) {const result = await bridge.request(action, payload, 60000); assert.ifError(failure); return result;}
async function open(root = project) {
  bridge = startBridge(executable, root, app); await bridge.ready;
  const state = await request('initialize', {projectRoot: root}); assert.equal(state.type, 'state');
  memoryDatabase = path.join(state.state.workspace.project_data_dir, 'memory/rust-3.0.sqlite3');
}
async function close(label) {
  save(`events-${label}.json`, bridge.events); await request('shutdown'); const exit = await bridge.closed;
  assert.equal(exit.code, 0); exits.push(exit); bridge = undefined;
}
async function create(mode) {
  const id = (await request('createSession', {name: `${mode} memory fixture`})).session.id;
  const config = await request('getConversationConfig', {sessionId: id});
  assert.equal((await request('getConversationConfig', {sessionId: id, revision: config.revision,
    configuration: {...config.configuration, settings: {...config.configuration.settings, mode}}})).type, 'conversation.config');
  return id;
}
async function run(sessionId, scenario, prompt) {
  phase = scenario; const start = bridge.events.length;
  requestedTool = typeof prompt === 'string' ? undefined : prompt;
  const user = typeof prompt === 'string' ? prompt : `Execute the isolated native ${scenario} fixture operation; its supplied tool arguments are recorded in the response.`;
  const result = await request('runPrompt', {sessionId, prompt: user, noIndex: true});
  save(`${scenario}-result.json`, result); assert.equal(result.type, 'prompt.result'); assert.equal(result.result.success, true, JSON.stringify(result));
  if (scenario.startsWith('writer-') && !['writer-deleted', 'writer-foreign'].includes(scenario)) {
    const events = bridge.events.slice(start).filter(item => item.event?.type === 'memory.context');
    assert.equal(events.length, requests.filter(item => item.phase === scenario).length);
    assert(events.every(item => item.event.source === 'writer_project_memory'), 'Actual requests must use the typed Writer adapter');
  }
}
function readback(label) {
  const script = 'import {DatabaseSync} from "node:sqlite";import path from "node:path";const d=new DatabaseSync(path.toNamespacedPath(process.argv[1]),{readOnly:true});console.log(JSON.stringify({' +
    'integrity:d.prepare("PRAGMA quick_check").get(),memories:d.prepare("SELECT payload FROM memories ORDER BY id").all(),' +
    'events:d.prepare("SELECT id,payload FROM memory_events ORDER BY id").all(),history:d.prepare("SELECT * FROM memory_history ORDER BY sequence").all(),' +
    'tombstones:d.prepare("SELECT * FROM memory_tombstones ORDER BY id").all()}));d.close();';
  const value = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script, memoryDatabase], {encoding: 'utf8', maxBuffer: 8 * 1024 * 1024}));
  assert.equal(value.integrity.quick_check, 'ok'); save(`independent-${label}.json`, value); return value;
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url)))});
  await open(); ordinary = await create('reverie');
  await run(ordinary, 'seed', {name: 'memory_manager', arguments: {action: 'remember', content: `${marker}: 泵站方向已核实为 ${oldValue}.`, memory_type: 'fact', scope: 'project', source: 'user', provenance: 'explicit_statement'}});
  const original = readback('seed');
  const stored = original.memories.map(row => JSON.parse(row.payload)).find(item => item.id === memoryId);
  assert(stored.source_event_ids.length > 0); assert(stored.source_event_ids.every(id => original.events.some(event => event.id === id)));
  writer = await create('writer');
  await run(writer, 'bootstrap', {name: 'serial_novel', arguments: {action: 'bootstrap', novel_id: 'memory-bound', title: '有界记忆练习', brief: '明确1000字短篇，尚未开始创作', target_chars: 1000}});
  await run(writer, 'writer-original', `Recall project evidence for ${marker}; no drafting or project mutation.`);
  const after = readback('writer');
  for (const event of original.events) assert.deepEqual(after.events.find(item => item.id === event.id), event, 'Projection must preserve raw source evidence');
  checks.push('Bound Writer request uses one projected evidence package with real ID/version/provenance; original events unchanged');
  await close('first'); await open();
  await run(writer, 'writer-restart', `Recall ${marker} after cold restart; no drafting.`);
  await run(ordinary, 'correct', {name: 'memory_manager', arguments: {action: 'correct', memory_id: memoryId, content: `${marker}: 复核后的正确方向是 ${newValue}.`}});
  await run(writer, 'writer-corrected', `Recall the current ${marker}, preserving its source and uncertainty.`);
  readback('corrected'); checks.push('Cold restart preserves owner; explicit correction changes the next actual Writer request');
  fs.writeFileSync(path.join(project, 'sample.txt'), 'First original sample sentence about observed motion and specific choices. Second original sample sentence.');
  phase = 'editorial'; const editorial = await request('wstyleCommand', {sessionId: writer, args: 'extract isolated-writer-memory --sample sample.txt --layer prose'});
  save('editorial-result.json', editorial); assert.equal(editorial.success, true, JSON.stringify(editorial));
  checks.push('Dedicated editorial call excludes the bound Writer project memory, chat history and tools');
  await run(ordinary, 'delete', {name: 'memory_manager', arguments: {action: 'delete', memory_id: correctedId}});
  await run(writer, 'writer-deleted', `Recall ${marker} after deletion without inventing its value.`);
  const deleted = readback('deleted');
  assert.equal(deleted.memories.map(item => JSON.parse(item.payload)).find(item => item.id === correctedId)?.status, 'deleted');
  assert(deleted.history.some(item => item.id === correctedId && item.operation === 'delete'), 'Soft deletion must be independently recorded in version history');
  await close('deleted'); await open(); await run(writer, 'writer-deleted', `Recall ${marker} after another cold start.`);
  await close('restart'); await open(foreign);
  const other = await create('writer');
  await run(other, 'bootstrap', {name: 'serial_novel', arguments: {action: 'bootstrap', novel_id: 'foreign-bound', title: '另一项目', brief: '明确1000字短篇', target_chars: 1000}});
  await run(other, 'writer-foreign', `Recall ${marker} only if this workspace has its own evidence.`);
  checks.push('Deleted evidence stays absent after restart, and another project cannot inherit it');
  await close('foreign'); save('report.json', {passed: true, checks, requests: requests.length, exits, finished: new Date().toISOString()});
  console.log(JSON.stringify({passed: true, checks: checks.length, output}));
} catch (error) {save('failure.json', {error: error.stack, fixture_failure: failure?.stack, checks}); throw error;}
finally {if (bridge) {save('events-last.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}} server.closeAllConnections(); await new Promise(resolve => server.close(resolve));}
