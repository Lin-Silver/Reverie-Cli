import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
assert(fs.statSync(executable).isFile(), 'Build the actual Rust executable before this smoke run');
const digest = value => crypto.createHash('sha256').update(value).digest('hex');
const executableHash = digest(fs.readFileSync(executable));
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/mcp-media-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, 'workspace');
const appRoot = path.join(root, 'application');
for (const folder of [project, path.join(appRoot, '.reverie')]) fs.mkdirSync(folder, {recursive: true});
const imageBase64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=';
const audioBase64 = Buffer.from('RIFFfixture-audio-WAVEfmt-data').toString('base64');
const blobBase64 = Buffer.from('embedded-binary-do-not-persist').toString('base64');
const privateMetadata = 'mcp-private-metadata-must-not-escape';
// Only the top-level structuredContent is arbitrary business data (including
// fields named _meta). Use a different canary for private protocol metadata.
const audioBusiness = {kind: 'audio', nested: {_meta: {business: 'public-audio-field'}, retained: true}};
const transports = ['openai-chat', 'openai-responses', 'anthropic', 'gemini'];
const checks = [];
const requests = [];
const mcpCalls = [];
const sessions = [];
const eventBatches = [];
const deliveredContents = new Map();
let bridge;
let dbPath;
let phase;
let serverFailure;
process.env.NO_PROXY = [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',');

function modelMessages(body, transport) {
  return transport === 'openai-responses' ? body.input : transport === 'gemini' ? body.contents : body.messages;
}

function modelTools(body, transport) {
  if (transport === 'gemini') return (body.tools || []).flatMap(tool => tool.functionDeclarations || []).map(tool => tool.name);
  return (body.tools || []).map(tool => transport === 'openai-chat' ? tool.function?.name : tool.name);
}

function responseValue(transport, calls = []) {
  const text = 'MCP media relay fixture completed.';
  if (transport === 'openai-chat') return {choices: [{message: calls.length ? {role: 'assistant', content: null, tool_calls: calls.map(call => ({id: call.id, type: 'function', function: {name: call.name, arguments: '{}'}}))} : {role: 'assistant', content: text}, finish_reason: calls.length ? 'tool_calls' : 'stop'}]};
  if (transport === 'openai-responses') return {type: 'response', status: 'completed', output: calls.length ? calls.map((call, index) => ({type: 'function_call', id: `function-${index}`, call_id: call.id, name: call.name, arguments: '{}', status: 'completed'})) : [{type: 'message', id: 'message', role: 'assistant', status: 'completed', content: [{type: 'output_text', text, annotations: []}]}]};
  if (transport === 'anthropic') return {type: 'message', role: 'assistant', stop_reason: calls.length ? 'tool_use' : 'end_turn', content: calls.length ? calls.map(call => ({type: 'tool_use', id: call.id, name: call.name, input: {}})) : [{type: 'text', text}]};
  return {candidates: [{content: {role: 'model', parts: calls.length ? calls.map(call => ({functionCall: {id: call.id, name: call.name, args: {}}})) : [{text}]}, finishReason: 'STOP'}]};
}

function toolDeliveries(body, transport) {
  const messages = modelMessages(body, transport);
  if (transport === 'openai-chat') return messages.filter(item => item.role === 'tool').map(item => ({id: item.tool_call_id, content: item.content}));
  if (transport === 'openai-responses') return messages.filter(item => item.type === 'function_call_output').map(item => ({id: item.call_id, content: item.output}));
  if (transport === 'anthropic') return messages.flatMap(item => (Array.isArray(item.content) ? item.content : []).filter(block => block.type === 'tool_result').map(block => ({id: block.tool_use_id,
    content: typeof block.content === 'string' ? block.content : block.content.find(part => part.type === 'text')?.text})));
  return messages.flatMap(item => (item.parts || []).filter(part => part.functionResponse).map(part => ({id: part.functionResponse.id, content: part.functionResponse.response.result})));
}

function mediaParts(value, images = [], audio = []) {
  if (!value || typeof value !== 'object') return {images, audio};
  if (value.type === 'image_url') images.push({mime: 'image/png', data: value.image_url?.url?.split(';base64,')[1]});
  if (value.type === 'input_image') images.push({mime: 'image/png', data: value.image_url?.split(';base64,')[1]});
  if (value.type === 'image' && value.source) images.push({mime: value.source.media_type, data: value.source.data});
  if (value.type === 'input_audio') audio.push({format: value.input_audio?.format, data: value.input_audio?.data});
  if (value.inlineData?.mimeType?.startsWith('image/')) images.push({mime: value.inlineData.mimeType, data: value.inlineData.data});
  if (value.inlineData?.mimeType?.startsWith('audio/')) audio.push({format: 'wav', data: value.inlineData.data});
  for (const child of Object.values(value)) if (child && typeof child === 'object') mediaParts(child, images, audio);
  return {images, audio};
}

function deliveryOrder(body, transport) {
  const order = [];
  for (const message of modelMessages(body, transport)) {
    if (transport === 'openai-chat' && message.role === 'tool') order.push('tool:' + message.tool_call_id);
    if (transport === 'openai-responses' && message.type === 'function_call_output') order.push('tool:' + message.call_id);
    const parts = transport === 'gemini' ? message.parts || [] : Array.isArray(message.content) ? message.content : [];
    for (const part of parts) {
      if (part.functionResponse) order.push('tool:' + part.functionResponse.id);
      if (['image_url', 'input_image'].includes(part.type) || part.inlineData?.mimeType?.startsWith('image/')) order.push('image');
      if (part.type === 'input_audio' || part.inlineData?.mimeType?.startsWith('audio/')) order.push('audio');
      if (typeof part.text === 'string' && part.text.startsWith('Media returned by tool ')) order.push('relay:' + part.text);
    }
  }
  return order;
}

function assertPublic(value) {
  const serialized = typeof value === 'string' ? value : JSON.stringify(value);
  for (const forbidden of [imageBase64, audioBase64, blobBase64, privateMetadata, 'mcp_message_content']) assert(!serialized.includes(forbidden), `Persistent/SDK data exposed ${forbidden.slice(0, 24)}`);
  assert(!serialized.includes('data:image/'));
}

const server = http.createServer(async (request, response) => {
  try {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const bytes = Buffer.concat(chunks).toString('utf8');
    const body = JSON.parse(bytes);
    if (request.url === '/mcp') {
      if (body.method.startsWith('notifications/')) { response.writeHead(202); response.end(); return; }
      let result;
      if (body.method === 'initialize') result = {protocolVersion: body.params.protocolVersion, serverInfo: {name: 'Media relay fixture', version: '1'}, capabilities: {tools: {}}};
      else if (body.method === 'tools/list') result = {tools: ['image', 'audio', 'error'].map(name => ({name, description: 'MCP media verification ' + name, inputSchema: {type: 'object', properties: {}, additionalProperties: false}, annotations: {readOnlyHint: true}}))};
      else if (body.method === 'tools/call') {
        const name = body.params.name;
        mcpCalls.push({case: phase?.name, name});
        if (name === 'image') {
          await delay(30);
          result = {content: [{type: 'text', text: 'Image result text😀'}, {type: 'image', mimeType: 'image/png', data: imageBase64, _meta: {private: privateMetadata}},
            {type: 'resource', resource: {uri: 'fixture://embedded', mimeType: 'application/octet-stream', blob: blobBase64}}], structuredContent: {kind: 'image', retained: true}, _meta: {private: privateMetadata}};
        } else if (name === 'audio') result = {
          content: [
            {type: 'text', text: 'Audio result text😀', _meta: {private: privateMetadata}},
            {type: 'audio', mimeType: 'audio/wav', data: audioBase64, _meta: {private: privateMetadata}},
          ],
          structuredContent: audioBusiness,
          _meta: {private: privateMetadata},
          future: {structuredContent: {_meta: {private: privateMetadata}}},
        };
        else if (name === 'error') result = {isError: true, content: [{type: 'text', text: 'Fixture tool refused its operation.'}, {type: 'image', mimeType: 'image/png', data: imageBase64}, {type: 'audio', mimeType: 'audio/wav', data: audioBase64}], _meta: {private: privateMetadata}};
        else throw new Error('Unexpected MCP tool ' + name);
      } else throw new Error('Unexpected MCP method ' + body.method);
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify({jsonrpc: '2.0', id: body.id, result}));
      return;
    }
    assert(phase, 'A model phase must be selected');
    const transport = phase.transport;
    const expectedUrl = {'openai-chat': '/v1/chat/completions', 'openai-responses': '/v1/responses', anthropic: '/v1/messages', gemini: '/v1beta/models/gemini-fixture:generateContent'}[transport];
    assert.equal(request.url, expectedUrl);
    const deliveries = toolDeliveries(body, transport);
    const current = deliveries.filter(item => item.id.startsWith(phase.name + '-'));
    const media = mediaParts(modelMessages(body, transport));
    const final = phase.clean || current.length > 0;
    requests.push({case: phase.name, transport, final, tool_ids: current.map(item => item.id), images: media.images.length, audio: media.audio.length, request_sha256: digest(bytes)});
    assert(!bytes.includes(privateMetadata));
    assert(!bytes.includes(blobBase64));
    assert(!bytes.includes('mcp_message_content'), 'Request-only projection field must be consumed before provider delivery');
    if (!final) {
      assert.equal(media.images.length, 0);
      assert.equal(media.audio.length, 0);
      const suffixes = phase.error ? ['error'] : ['image', 'audio'];
      const names = modelTools(body, transport);
      const calls = suffixes.map(suffix => {
        const name = names.find(name => name?.endsWith('_' + suffix));
        assert(name, `MCP ${suffix} must be in the real provider tool catalog`);
        return {id: phase.name + '-' + suffix, name};
      });
      phase.ids = calls.map(call => call.id);
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify(responseValue(transport, calls)));
      return;
    }
    if (phase.clean || phase.error) {
      assert.equal(media.images.length, 0, 'Old/failed MCP image content must not be relayed');
      assert.equal(media.audio.length, 0, 'Old/failed MCP audio content must not be relayed');
    } else {
      assert.deepEqual(current.map(item => item.id), phase.ids, 'A group of tool results must retain the model call order');
      assert.deepEqual(media.images, [{mime: 'image/png', data: imageBase64}]);
      if (['openai-chat', 'gemini'].includes(transport)) assert.deepEqual(media.audio, [{format: 'wav', data: audioBase64}]);
      else {
        assert.equal(media.audio.length, 0);
        assert(bytes.includes(transport === 'anthropic' ? 'MCP audio was returned; this provider does not accept audio input.' : 'MCP audio was returned; this Responses transport does not accept audio input.'));
      }
      if (transport === 'anthropic') {
        const blocks = body.messages.flatMap(message => Array.isArray(message.content) ? message.content : []);
        const imageResult = blocks.find(block => block.type === 'tool_result' && block.tool_use_id === phase.ids[0]);
        assert(imageResult.content.some(block => block.type === 'image'), 'Anthropic must receive the image inside its native tool_result');
        const audioResult = blocks.find(block => block.type === 'tool_result' && block.tool_use_id === phase.ids[1]);
        assert(audioResult.content.some(block => block.text === 'MCP audio was returned; this provider does not accept audio input.'));
      } else {
        const order = deliveryOrder(body, transport);
        const lastTool = order.indexOf('tool:' + phase.ids.at(-1));
        assert(lastTool > order.indexOf('tool:' + phase.ids[0]));
        assert(order.indexOf('image') > lastTool, 'Transient media must be appended after the complete adjacent tool-result group');
        if (['openai-chat', 'gemini'].includes(transport)) assert(order.indexOf('audio') > order.indexOf('image'));
      }
    }
    for (const delivery of current) {
      assert.equal(typeof delivery.content, 'string', 'The original tool-result JSON must remain a string');
      assertPublic(delivery.content);
      const result = JSON.parse(delivery.content);
      assert.equal(result.success, !phase.error);
      if (!phase.error) {
        assert.equal(result.data.mcp.structuredContent.retained || result.data.mcp.structuredContent.nested?.retained, true);
        if (delivery.id.endsWith('-audio')) {
          assert.deepEqual(result.data.mcp.structuredContent, audioBusiness);
          assert.deepEqual(result.data.mcp.future.structuredContent, {});
        }
        assert(result.data.mcp.content.every(part => !('data' in part) && !(part.resource && 'blob' in part.resource)));
      }
      deliveredContents.set(delivery.id, delivery.content);
    }
    if (phase.clean) for (const delivery of deliveries) {
      if (deliveredContents.has(delivery.id)) assert.equal(delivery.content, deliveredContents.get(delivery.id), 'Later provider turns must preserve the exact original tool-result strings');
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify(responseValue(transport)));
  } catch (error) { serverFailure = error; response.destroy(error); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const base = `http://127.0.0.1:${server.address().port}`;
fs.writeFileSync(path.join(appRoot, '.reverie', 'config.json'), JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false,
  models: transports.map(provider => ({model: provider + '-fixture', profile_id: provider, provider, base_url: provider === 'gemini' ? base : base + '/v1'})),
  active_model_source: 'standard', active_model_index: 0, max_context_tokens: 128000, api_max_retries: 0, api_timeout: 10,
  security: {permission_level: 'full_control', permission_mode: 'full_access'}}));

async function request(action, payload = {}, expected) {
  const reply = await bridge.request(action, {projectRoot: project, ...payload}, 30_000);
  if (serverFailure) throw serverFailure;
  if (expected) assert.equal(reply.type, expected, JSON.stringify(reply));
  return reply;
}

async function start() {
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  const initialized = await request('initialize', {}, 'state');
  dbPath = path.join(initialized.state.workspace.project_data_dir, 'conversations.sqlite3');
}

async function stop() {
  if (bridge.child.exitCode === null) await request('shutdown', {}, 'shutdown');
  assert.equal((await bridge.closed).code, 0);
  eventBatches.push(bridge.events);
}

function persisted(id) {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    return {
      messages: db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => ({...row})),
      tasks: db.prepare('SELECT id,configuration,request,result FROM task_runs WHERE session_id=? ORDER BY created_at,id').all(id).map(row => ({...row})),
      streams: db.prepare('SELECT content FROM stream_chunks WHERE session_id=?').all(id).map(row => ({...row})),
    };
  } finally { db.close(); }
}

async function run(name, id, transport, extra = {}) {
  phase = {name, transport, ...extra};
  const beforeCalls = mcpCalls.length;
  let finished = false;
  const pending = request('runPrompt', {sessionId: id, runId: name, prompt: name, noIndex: true, stream: false}, 'prompt.result');
  pending.then(() => { finished = true; }, () => { finished = true; });
  const resolved = new Set();
  while (!finished) {
    if (serverFailure) throw serverFailure;
    for (const event of bridge.events.map(item => item.event).filter(event => event?.type === 'approval.request' && event.run_id === name)) {
      if (resolved.has(event.approval_id)) continue;
      resolved.add(event.approval_id);
      await request('resolveApproval', {approvalId: event.approval_id, decision: 'session'}, 'approval.resolved');
    }
    await delay(15);
  }
  const reply = await pending;
  assert.equal(reply.result.success, true, JSON.stringify(reply.result));
  assert.equal(reply.result.state, 'completed');
  assert.equal(mcpCalls.length - beforeCalls, extra.clean ? 0 : extra.error ? 1 : 2);
  const state = persisted(id);
  assertPublic(state);
  for (const row of state.messages) {
    const message = JSON.parse(row.payload);
    if (deliveredContents.has(message.tool_call_id)) assert.equal(message.content, deliveredContents.get(message.tool_call_id));
  }
  assertPublic(reply);
}

try {
  await start();
  const configured = await request('configureMcp', {name: 'media-fixture', configuration: {type: 'http', url: base + '/mcp', enabled: true, trust: false}}, 'mcp.updated');
  const mcp = configured.servers.find(item => item.name === 'media-fixture');
  assert(mcp && mcp.fingerprint.length === 64);
  await request('setMcpTrust', {name: mcp.name, trusted: true, fingerprint: mcp.fingerprint}, 'mcp.updated');
  await request('refreshMcp', {}, 'mcp.result');
  for (const transport of transports) {
    const id = (await request('createSession', {name: transport + ' media relay'}, 'session.created')).session.id;
    sessions.push({id, transport});
    await request('selectModel', {sessionId: id, source: 'standard', modelId: transport + '-fixture', profileId: transport}, 'model.selected');
    await run(transport + '-media', id, transport);
    await run(transport + '-clean', id, transport, {clean: true});
    await run(transport + '-error', id, transport, {error: true});
    checks.push(`${transport}: ordered two-tool group, same-turn image/audio or explicit audio notice, exact compact tool strings, no failed-result relay and no next-turn media replay`);
  }
  const original = persisted(sessions[0].id);
  await stop();
  await start();
  await run('restart-clean', sessions[0].id, sessions[0].transport, {clean: true});
  const restored = persisted(sessions[0].id);
  assert.deepEqual(restored.messages.slice(0, original.messages.length), original.messages, 'Restart must retain original raw tool records byte-for-byte');
  checks.push('A new native process retains compact tool history without persisting or replaying media bytes');
  for (const {id} of sessions) assertPublic(persisted(id));
  assert.equal(digest(fs.readFileSync(executable)), executableHash);
  await stop();
  assertPublic(eventBatches);
  const report = {schema: 'reverie.rust-mcp-media-smoke.v1', passed: true, verified_at: new Date().toISOString(), executable, executable_sha256: executableHash,
    root, checks, requests, mcp_calls: mcpCalls, scope: 'Actual native JSONL, trusted HTTP MCP discovery/calls, four provider wire formats, multiple tool-result ordering, transient media relay, SQLite/task/stream/SDK payload sanitation, error suppression and restart.',
    unverified: ['Real provider audio/image interpretation and billing.', 'Remote MCP transport interoperability beyond the loopback JSON-RPC fixture.']};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, report: path.join(root, 'report.json')}));
} finally {
  if (bridge?.child.exitCode === null) { bridge.child.stdin.end(); await bridge.closed; }
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
