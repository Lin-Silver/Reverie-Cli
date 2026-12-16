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
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/attachments-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '工作区😀');
const appRoot = path.join(root, 'application');
for (const folder of [project, path.join(appRoot, '.reverie')]) fs.mkdirSync(folder, {recursive: true});
const imageBase64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=';
const imageBytes = Buffer.from(imageBase64, 'base64');
const imagePath = 'one photo.png';
const textPath = '原文.txt';
const textBody = '  First  line\r\n第二行😀\r\nLast line  \r\n';
fs.writeFileSync(path.join(project, imagePath), imageBytes);
fs.writeFileSync(path.join(project, textPath), '\uFEFF' + textBody);
fs.writeFileSync(path.join(project, 'unsupported.mp4'), Buffer.from('fixture-video'));
const skillFolder = path.join(project, '.agents', 'skills', 'fixture-pin');
fs.mkdirSync(skillFolder, {recursive: true});
fs.writeFileSync(path.join(skillFolder, 'SKILL.md'), '---\nname: fixture-pin\ndescription: Attachment verification fixture.\n---\nKeep fixture instructions.\n');
const transports = ['openai-chat', 'openai-responses', 'anthropic', 'gemini'];
const checks = [];
const requests = [];
const held = new Map();
const sessions = new Set();
const eventBatches = [];
let phase;
let bridge;
let dbPath;
let serverFailure;
process.env.NO_PROXY = [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',');

function responseValue(transport, text) {
  if (transport === 'openai-chat' || transport === 'modelscope') return {choices: [{message: {role: 'assistant', content: text}, finish_reason: 'stop'}], usage: {prompt_tokens: 9, completion_tokens: 6}};
  if (transport === 'anthropic') return {type: 'message', role: 'assistant', stop_reason: 'end_turn', usage: {input_tokens: 9, output_tokens: 6}, content: [{type: 'text', text}]};
  if (transport === 'gemini') return {candidates: [{content: {role: 'model', parts: [{text}]}, finishReason: 'STOP'}], usageMetadata: {promptTokenCount: 9, candidatesTokenCount: 6}};
  return {type: 'response', status: 'completed', usage: {input_tokens: 9, output_tokens: 6}, output: [{type: 'message', id: 'message', role: 'assistant', status: 'completed', content: [{type: 'output_text', text, annotations: []}]}]};
}

function wireMessages(body, transport) {
  if (transport === 'openai-responses') return body.input;
  if (transport === 'gemini') return body.contents;
  return body.messages;
}

function textParts(message, transport) {
  if (transport === 'gemini') return (message.parts || []).filter(part => typeof part.text === 'string').map(part => part.text);
  if (typeof message.content === 'string') return [message.content];
  return (message.content || []).filter(part => ['text', 'input_text'].includes(part.type)).map(part => part.text);
}

function wireImages(message, transport) {
  const parts = transport === 'gemini' ? message.parts || [] : message.content || [];
  if (!Array.isArray(parts)) return [];
  if (transport === 'gemini') return parts.filter(part => part.inlineData).map(part => ({mime: part.inlineData.mimeType, data: part.inlineData.data}));
  if (transport === 'anthropic') return parts.filter(part => part.type === 'image').map(part => ({mime: part.source?.media_type, data: part.source?.data}));
  return parts.filter(part => ['image_url', 'input_image'].includes(part.type)).map(part => {
    const url = transport === 'openai-responses' ? part.image_url : part.image_url?.url;
    const match = /^data:([^;]+);base64,(.*)$/.exec(url || '');
    assert(match, 'Image delivery must use an actual provider data URI');
    return {mime: match[1], data: match[2]};
  });
}

const server = http.createServer(async (request, response) => {
  try {
    assert(phase, 'A model phase must be explicitly selected');
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const bytes = Buffer.concat(chunks).toString('utf8');
    const body = JSON.parse(bytes);
    const transport = phase.transport;
    const expectedUrl = {'openai-chat': '/v1/chat/completions', 'openai-responses': '/v1/responses', anthropic: '/v1/messages', gemini: '/v1beta/models/gemini-fixture:generateContent', modelscope: '/v1/chat/completions'}[transport];
    assert.equal(request.url, expectedUrl);
    if (transport === 'modelscope') assert.equal(body.model, 'Qwen/Qwen3.8-27B');
    else if (transport !== 'gemini') assert.equal(body.model, transport + '-fixture');
    if (transport === 'openai-responses') assert.equal(body.store, false);
    if (transport !== 'gemini') assert.equal(body.stream, false);
    const messages = wireMessages(body, transport);
    assert(Array.isArray(messages));
    const users = messages.filter(message => message.role === 'user');
    const latest = users.at(-1);
    assert(latest, 'The actual provider request must contain the current user');
    const texts = textParts(latest, transport);
    if (phase.exactText !== undefined) assert.deepEqual(texts, [phase.exactText], 'Prompt whitespace and CRLF must survive request materialization');
    for (const text of phase.contains || []) assert(texts.some(value => value.includes(text)), `Provider request lost ${JSON.stringify(text)}`);
    for (const text of phase.excludes || []) assert(!JSON.stringify(messages).includes(text), `Provider request inherited ${JSON.stringify(text)}`);
    if (phase.userCount !== undefined) assert.equal(users.length, phase.userCount, 'A fresh request must not inherit conversation history');
    const images = users.flatMap(message => wireImages(message, transport));
    assert.equal(images.length, phase.images || 0);
    for (const image of images) { assert.equal(image.mime, 'image/png'); assert.equal(image.data, imageBase64); }
    assert(!bytes.includes('local_image'), 'Durable local markers must be materialized only on the request copy');
    requests.push({case: phase.name, transport, message_count: messages.length, user_count: users.length, image_count: images.length, request_sha256: digest(bytes)});
    if (phase.hold) {
      held.set(phase.name, response);
      response.once('close', () => held.delete(phase.name));
      return;
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify(responseValue(transport, 'Attachment fixture completed.')));
  } catch (error) { serverFailure = error; response.destroy(error); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const base = `http://127.0.0.1:${server.address().port}`;
const models = transports.map(provider => ({model: provider + '-fixture', profile_id: provider, provider, base_url: provider === 'gemini' ? base : base + '/v1', supports_vision: true}));
models.push({model: 'text-only-fixture', profile_id: 'text-only', provider: 'openai-chat', base_url: base + '/v1', supports_vision: false});
fs.writeFileSync(path.join(appRoot, '.reverie', 'config.json'), JSON.stringify({mode: 'reverie', models, active_model_source: 'standard', active_model_index: 0,
  modelscope: {api_key: 'fixture-modelscope-key', api_url: base + '/v1'},
  auto_index: false, stream_responses: false, max_context_tokens: 128000, api_max_retries: 0, api_timeout: 10,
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
  if (!bridge) return;
  if (bridge.child.exitCode === null) await request('shutdown', {}, 'shutdown');
  assert.equal((await bridge.closed).code, 0);
  eventBatches.push(bridge.events);
}

function raw(id) {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    db.exec('BEGIN');
    const conversation = {...db.prepare('SELECT id,name,metadata,revision,message_count FROM conversations WHERE id=?').get(id)};
    const records = db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => ({...row}));
    const configurations = db.prepare('SELECT revision,payload,created_at FROM configuration_versions WHERE session_id=? ORDER BY revision').all(id).map(row => ({...row}));
    const tasks = db.prepare('SELECT id,configuration_revision,configuration,execution_root,state,request FROM task_runs WHERE session_id=? ORDER BY created_at,id').all(id).map(row => ({...row}));
    db.exec('COMMIT');
    return {conversation, records, configurations, tasks};
  } finally { db.close(); }
}

function users(state) { return state.records.map(row => JSON.parse(row.payload)).filter(message => message.role === 'user'); }

function assertNoMediaPersistence(state) {
  const serialized = JSON.stringify(state);
  assert(!serialized.includes(imageBase64), 'SQLite messages, saved requests and configuration must not persist image base64');
  assert(!serialized.includes('data:image/'), 'SQLite must store versioned local markers, not image data URIs');
  assert(!serialized.includes('thumbnail-not-for-storage'), 'Thumbnail UI payload must not be persisted');
}

async function create(name, transport = 'openai-chat') {
  const session = (await request('createSession', {name}, 'session.created')).session;
  sessions.add(session.id);
  await request('selectModel', {sessionId: session.id, source: 'standard', modelId: transport + '-fixture', profileId: transport}, 'model.selected');
  return session.id;
}

async function createModelScope(name, modelId = 'Qwen/Qwen3.8-27B') {
  const session = (await request('createSession', {name}, 'session.created')).session;
  sessions.add(session.id);
  await request('selectModel', {sessionId: session.id, source: 'modelscope', modelId}, 'model.selected');
  return session.id;
}

function imageCard(extra = {}) {
  return {relativePath: imagePath, kind: 'reference', status: 'ready', extension: {keep: ['中文', '😀'], nested: {revision: 7}}, thumbnail: 'thumbnail-not-for-storage', ...extra};
}

async function run(name, sessionId, payload, expectation) {
  phase = {name, transport: 'openai-chat', ...expectation};
  const count = requests.length;
  const reply = await request('runPrompt', {sessionId, runId: name, noIndex: true, stream: false, ...payload}, 'prompt.result');
  assert.equal(reply.result.success, true, JSON.stringify(reply.result));
  assert.equal(reply.result.state, 'completed');
  assert.equal(requests.length, count + 1);
  const state = raw(reply.session_id);
  sessions.add(reply.session_id);
  assertNoMediaPersistence(state);
  return {reply, state};
}

async function waitHeld(name) {
  const until = Date.now() + 15_000;
  while (Date.now() < until) {
    if (serverFailure) throw serverFailure;
    if (held.has(name)) return;
    await delay(20);
  }
  throw new Error(`No actual pending model request for ${name}`);
}

async function cancelImage(name, prompt) {
  const id = await create(name);
  await request('setSetting', {sessionId: id, key: 'max_context_tokens', value: 64000}, 'setting.updated');
  phase = {name, transport: 'openai-chat', images: 1, contains: [prompt], hold: true};
  const pending = request('runPrompt', {sessionId: id, runId: name, prompt, attachments: [imageCard()], noIndex: true, stream: false}, 'prompt.result');
  await waitHeld(name);
  await request('stopPrompt', {sessionId: id, runId: name}, 'run.control');
  assert.equal((await pending).result.state, 'cancelled');
  const saved = raw(id);
  assert.equal(users(saved).length, 1);
  assert.equal(users(saved)[0].raw_prompt, prompt);
  assert.equal(users(saved)[0].attachments[0].version, digest(imageBytes));
  assert.equal(saved.tasks.find(task => task.id === name).state, 'cancelled');
  assertNoMediaPersistence(saved);
  return {id, saved};
}

async function rejected(name, sessionId, payload, errorPattern) {
  phase = {name, transport: 'openai-chat'};
  const before = raw(sessionId);
  const count = requests.length;
  const reply = await request('runPrompt', {sessionId, runId: name, prompt: 'Reject unsupported visual input', attachments: [imageCard()], noIndex: true, stream: false, ...payload});
  assert.equal(reply.type, 'error', JSON.stringify(reply));
  assert.match(reply.error, errorPattern);
  assert.equal(requests.length, count, 'Rejected attachments must not reach a model endpoint');
  assert.deepEqual(raw(sessionId), before, 'Validation rejection must preserve the existing conversation');
  checks.push(name);
}

try {
  await start();
  for (const transport of transports) {
    const plain = `  ${transport}  exact 原文😀\r\nSecond  line  \r\n`;
    const textId = await create(transport + '-text', transport);
    const text = await run(transport + '-text', textId, {prompt: plain}, {transport, exactText: plain, userCount: 1});
    assert.equal(users(text.state)[0].content, plain);
    assert.equal(users(text.state)[0].raw_prompt, undefined);

    const textCardId = await create(transport + '-text-card', transport);
    const textCard = {relativePath: textPath, kind: 'copy', version: digest(fs.readFileSync(path.join(project, textPath))), status: 'ready', extension: {keep: true}, thumbnail: 'thumbnail-not-for-storage'};
    const attachedText = await run(transport + '-text-card', textCardId, {prompt: plain, attachments: [textCard]}, {transport, contains: [plain, textBody, `User attached: ${textPath}`], userCount: 1});
    const savedText = users(attachedText.state)[0];
    assert.equal(savedText.raw_prompt, plain);
    assert.equal(savedText.attachments[0].truncated, false);
    assert.deepEqual(savedText.attachments[0].extension, textCard.extension);
    assert(!savedText.content.includes('\uFEFF'));

    const cardId = await create(transport + '-image-card', transport);
    const card = imageCard();
    const cardResult = await run(transport + '-image-card', cardId, {prompt: plain, attachments: [card]}, {transport, contains: [plain, 'Attached local image files:'], images: 1, userCount: 1});
    const savedImage = users(cardResult.state)[0];
    assert.equal(savedImage.raw_prompt, plain);
    assert.deepEqual(savedImage.attachments[0].extension, card.extension);
    assert.equal(savedImage.attachments[0].sha256, digest(imageBytes));
    assert.equal(savedImage.attachments[0].size, imageBytes.length);
    assert.equal(savedImage.attachments[0].thumbnail, undefined);
    const marker = savedImage.content.find(part => part.type === 'local_image');
    assert.equal(marker.file_path, imagePath);
    assert.equal(marker.version, digest(imageBytes));
    assert.equal(marker.file_size, imageBytes.length);

    const inlineId = await create(transport + '-inline', transport);
    const inlinePrompt = `  ${transport}  inspect @"${imagePath}"  now\r\n`;
    const inline = await run(transport + '-inline', inlineId, {prompt: inlinePrompt}, {transport, contains: [`${transport} inspect now`, 'Attached local image files:'], images: 1, userCount: 1});
    assert.equal(users(inline.state)[0].raw_prompt, inlinePrompt);
    assert.equal(users(inline.state)[0].content.filter(part => part.type === 'local_image').length, 1);

    const onlyId = await create(transport + '-attachment-only', transport);
    const only = await run(transport + '-attachment-only', onlyId, {prompt: '', attachments: [imageCard()]}, {transport, contains: ['Attached local image files:'], images: 1, userCount: 1});
    assert.equal(users(only.state)[0].raw_prompt, '');
    checks.push(`${transport}: exact text/CRLF, UTF-8 BOM text card, image card, quoted inline image and attachment-only payload; versioned persistence without base64`);
  }

  const modelscopeImageId = await createModelScope('modelscope-catalogued-image');
  phase = {name: 'modelscope-catalogued-image', transport: 'modelscope', images: 1, contains: ['Describe the catalogued ModelScope image'], userCount: 1};
  const modelscopeRequestCount = requests.length;
  const modelscopeReply = await request('runPrompt', {sessionId: modelscopeImageId, runId: phase.name, prompt: 'Describe the catalogued ModelScope image', attachments: [imageCard()], noIndex: true, stream: false}, 'prompt.result');
  assert.equal(modelscopeReply.result.success, true, JSON.stringify(modelscopeReply.result));
  assert.equal(modelscopeReply.result.state, 'completed');
  assert.equal(requests.length, modelscopeRequestCount + 1);
  assertNoMediaPersistence(raw(modelscopeImageId));
  checks.push('ModelScope vision=true catalog selection sends the source image to its OpenAI-compatible endpoint and persists only a versioned local marker');

  const sourceId = await create('fresh-source');
  const sourceText = 'SOURCE-HISTORY-MUST-NOT-BE-INHERITED';
  await run('fresh-source-seed', sourceId, {prompt: sourceText}, {exactText: sourceText});
  await request('setSetting', {sessionId: sourceId, key: 'max_context_tokens', value: 64000}, 'setting.updated');
  await request('pinSkill', {sessionId: sourceId, skill: 'fixture-pin'}, 'skill.pinned');
  const sourceConfig = (await request('getConversationConfig', {sessionId: sourceId}, 'conversation.config')).configuration;
  const beforeFresh = raw(sourceId);
  await request('selectModel', {source: 'standard', modelId: 'gemini-fixture', profileId: 'gemini'}, 'model.selected');
  const created = await request('createSession', {name: 'fresh-empty', sourceSessionId: sourceId}, 'session.created');
  sessions.add(created.session.id);
  assert.notEqual(created.session.id, sourceId);
  assert.equal(created.session.total, 0);
  assert.deepEqual(created.session.messages, []);
  assert.deepEqual(created.session.metadata.runtime_config, sourceConfig);
  assert.deepEqual(created.session.metadata.pinned_skills, ['fixture-pin']);
  assert.deepEqual(raw(sourceId), beforeFresh);
  const freshPrompt = '  FRESH current  request\r\n😀  ';
  const fresh = await run('fresh-run', sourceId, {freshSession: true, prompt: freshPrompt, attachments: [imageCard()]}, {contains: [freshPrompt], excludes: [sourceText], images: 1, userCount: 1});
  assert.notEqual(fresh.reply.session_id, sourceId);
  assert.deepEqual(fresh.state.conversation.metadata && JSON.parse(fresh.state.conversation.metadata).runtime_config, sourceConfig);
  assert.deepEqual(JSON.parse(fresh.state.conversation.metadata).pinned_skills, ['fixture-pin']);
  assert.equal(users(fresh.state).length, 1);
  assert.equal(fresh.reply.events.find(item => item.event?.type === 'run.started')?.event.history_message_count, 0);
  assert.deepEqual(raw(sourceId), beforeFresh, 'freshSession must leave all source rows, configuration and task records unchanged');
  checks.push('Fresh createSession and freshSession run use a new identity, source configuration/pins, zero history and unchanged source rows despite a different global model');

  const resumedCase = await cancelImage('image-cancel', '  Resume  saved image\r\n完整请求😀  ');
  const cancelledTask = resumedCase.saved.tasks.find(task => task.id === 'image-cancel');
  await stop();
  await start();
  phase = {name: 'image-resume', transport: 'openai-chat', contains: ['  Resume  saved image\r\n完整请求😀  '], images: 1, userCount: 1};
  const resumed = await request('resumePrompt', {sessionId: resumedCase.id, runId: 'image-resume', noIndex: true}, 'prompt.result');
  assert.equal(resumed.result.success, true, JSON.stringify(resumed.result));
  assert.equal(resumed.result.state, 'completed');
  const afterResume = raw(resumedCase.id);
  assert.deepEqual(afterResume.records.slice(0, resumedCase.saved.records.length), resumedCase.saved.records, 'Resume must preserve original message bytes, identities, digests and order');
  assert.equal(users(afterResume).length, 1);
  const resumedTask = afterResume.tasks.find(task => task.id === 'image-resume');
  assert.equal(resumedTask.configuration, cancelledTask.configuration);
  assert.equal(resumedTask.configuration_revision, cancelledTask.configuration_revision);
  assert.deepEqual(JSON.parse(resumedTask.request).attachments, users(resumedCase.saved)[0].attachments);
  assert.equal(JSON.parse(resumedTask.request).freshSession, false);
  assertNoMediaPersistence(afterResume);
  checks.push('Actual HTTP cancellation, process restart and resume preserve one exact multimodal user, versioned cards and captured task configuration');

  const changedCase = await cancelImage('changed-image-cancel', 'Resume must reject changed image bytes');
  await stop();
  const changed = Buffer.from(imageBytes);
  changed[changed.length - 1] ^= 1;
  assert.equal(changed.length, imageBytes.length);
  fs.writeFileSync(path.join(project, imagePath), changed);
  await start();
  phase = {name: 'changed-image-resume', transport: 'openai-chat'};
  const count = requests.length;
  const refused = await request('resumePrompt', {sessionId: changedCase.id, runId: 'changed-image-resume', noIndex: true});
  assert.equal(refused.type, 'prompt.result', JSON.stringify(refused));
  assert.equal(refused.result.success, false);
  assert.equal(refused.result.state, 'failed');
  assert.match(refused.result.error || refused.result.output_text || JSON.stringify(refused.result), /Attachment content changed before delivery; re-attach it/);
  assert.equal(requests.length, count, 'Changed media must be refused before HTTP delivery');
  const changedAfter = raw(changedCase.id);
  assert.deepEqual(changedAfter.records.slice(0, changedCase.saved.records.length), changedCase.saved.records);
  assert.equal(users(changedAfter).length, 1);
  assertNoMediaPersistence(changedAfter);
  fs.writeFileSync(path.join(project, imagePath), imageBytes);
  checks.push('Same-length image mutation across restart is explicitly rejected by SHA256 before HTTP delivery without duplicating or rewriting the saved user');

  const noVisionId = await create('unsupported-no-vision');
  await request('selectModel', {sessionId: noVisionId, source: 'standard', modelId: 'text-only-fixture', profileId: 'text-only'}, 'model.selected');
  await rejected('unsupported-no-vision', noVisionId, {}, /supports_vision=true/);
  const modelscopeNoVisionId = await createModelScope('modelscope-text-only', 'ZhipuAI/GLM-5.3');
  await rejected('modelscope-text-only-image', modelscopeNoVisionId, {}, /supports_vision=true/);
  const modelscopeVideoId = await createModelScope('modelscope-video-remains-rejected');
  await rejected('modelscope-video-remains-rejected', modelscopeVideoId, {attachments: [{relativePath: 'unsupported.mp4', kind: 'reference', status: 'ready'}]}, /does not support video input/);
  const noVideoId = await create('unsupported-video');
  await rejected('unsupported-video', noVideoId, {attachments: [{relativePath: 'unsupported.mp4', kind: 'reference', status: 'ready'}]}, /does not support video input/);
  const unsupportedId = await create('unsupported-source');
  const unsupportedConfig = (await request('getConversationConfig', {sessionId: unsupportedId}, 'conversation.config')).configuration;
  await rejected('unknown-nvidia-model', unsupportedId, {configuration: {...unsupportedConfig, model_ref: {source: 'nvidia', model: 'unknown-nvidia-attachment-fixture', profile_id: ''}}}, /NVIDIA model not found in the current catalog/);
  await rejected('unsupported-unknown-source', unsupportedId, {configuration: {...unsupportedConfig, model_ref: {...unsupportedConfig.model_ref, source: 'unknown-fixture'}}}, /Provider source unknown-fixture has not yet been migrated/);

  for (const id of sessions) assertNoMediaPersistence(raw(id));
  assert.equal(digest(fs.readFileSync(executable)), executableHash, 'The tested executable must not change during verification');
  await stop();
  const events = JSON.stringify(eventBatches);
  assert(!events.includes(imageBase64), 'Native SDK events must not contain image base64');
  assert(!events.includes('thumbnail-not-for-storage'), 'Native SDK events must not echo thumbnail data');
  const report = {schema: 'reverie.rust-attachments-smoke.v1', passed: true, verified_at: new Date().toISOString(), executable, executable_sha256: executableHash,
    root, checks, requests, scope: 'Actual JSONL SDK, loopback HTTP payloads for four protocols, SQLite original messages/task requests/configuration, fresh inheritance, cancellation, native restart, resume, image version checks and unsupported visual rejection.',
    unverified: ['Real provider image interpretation, billing and provider-specific accepted image codecs.', 'Desktop attachment picker/import UI.', 'MCP result-media relay is covered by the separate media smoke.']};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, report: path.join(root, 'report.json')}));
} finally {
  for (const response of held.values()) response.destroy();
  if (bridge?.child.exitCode === null) { bridge.child.stdin.end(); await bridge.closed; }
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
