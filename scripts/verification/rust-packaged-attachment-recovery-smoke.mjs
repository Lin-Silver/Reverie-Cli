import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import {spawn, execFileSync} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {setTimeout as delay} from 'node:timers/promises';

const executable = path.resolve(process.argv[2] || '');
assert.equal(process.platform, 'win32');
assert(fs.statSync(executable).isFile(), 'Supply the rebuilt packaged desktop executable.');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/packaged-attachment-recovery');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'project'), appRoot = path.join(root, 'application');
const portableRoot = path.join(root, 'portable'), runtimeRoot = path.join(portableRoot, '.reverie/desktop');
const relativePath = '.reverie/attachments/重启 图片 😀.png';
const bytes = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=', 'base64');
const digest = value => crypto.createHash('sha256').update(value).digest('hex');
for (const item of [path.dirname(path.join(projectRoot, relativePath)), path.join(appRoot, '.reverie'), runtimeRoot]) fs.mkdirSync(item, {recursive: true});
fs.writeFileSync(path.join(projectRoot, relativePath), bytes);
fs.writeFileSync(path.join(projectRoot, '.gitignore'), '.reverie/\n');
execFileSync('git', ['init', '-q', projectRoot], {windowsHide: true});
const requests = [], processes = [], checks = [], pending = new Map();
let child, socket, sequence = 0, output = '', serverError, dbPath, sessionId, runId, paths;
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.url, '/v1/chat/completions');
    assert.equal(request.headers.authorization, 'Bearer packaged-attachment-fixture');
    const chunks = []; for await (const chunk of request) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    assert.equal(body.model, 'packaged-attachment-fixture');
    const users = body.messages.filter(message => message.role === 'user');
    assert.equal(users.length, 1);
    const images = users[0].content.filter(part => part.type === 'image_url');
    assert.equal(images.length, 1);
    assert.equal(digest(Buffer.from(images[0].image_url.url.split(',')[1], 'base64')), digest(bytes));
    requests.push(body);
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: 'PACKAGED_ATTACHMENT_RECOVERED'}, finish_reason: 'stop'}]}));
  } catch (error) { serverError = error; response.statusCode = 500; response.end(String(error)); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false, api_max_retries: 0, models: [{model: 'packaged-attachment-fixture', profile_id: 'packaged-attachment-profile', provider: 'openai-chat', supports_vision: true, base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'packaged-attachment-fixture'}], active_model_source: 'standard', active_model_index: 0, security: {permission_mode: 'full_access', permission_level: 'full_control'}}));
fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, coreAppRoot: appRoot, ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
async function cdp(method, params = {}) {
  const id = ++sequence;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(`CDP timed out: ${method}`)); }, 20000);
    pending.set(id, {resolve: value => {clearTimeout(timer); resolve(value);}, reject: error => {clearTimeout(timer); reject(error);}});
    socket.send(JSON.stringify({id, method, params}));
  });
}
async function evaluate(expression) {
  const result = await cdp('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true});
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
const request = (action, payload = {}) => evaluate(`window.reverie.request(${JSON.stringify(action)},${JSON.stringify({projectRoot, ...payload})})`);
async function launch() {
  const listener = net.createServer(); await new Promise(resolve => listener.listen(0, '127.0.0.1', resolve));
  const port = listener.address().port; await new Promise(resolve => listener.close(resolve));
  child = spawn(executable, ['--gui', '--project', projectRoot, `--remote-debugging-port=${port}`], {cwd: projectRoot, windowsHide: true, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, PORTABLE_EXECUTABLE_DIR: portableRoot}, stdio: ['ignore', 'pipe', 'pipe']});
  processes.push(child.pid); child.stdout.on('data', chunk => output += chunk); child.stderr.on('data', chunk => output += chunk);
  let launchError; child.once('error', error => {launchError = error;});
  let target;
  for (let i = 0; i < 300; i++) {
    if (launchError) throw launchError;
    assert.equal(child.exitCode, null, 'Packaged desktop exited before its renderer became available.');
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(item => item.type === 'page' && item.url.startsWith('file:')); } catch {}
    if (target) break; await delay(100);
  }
  assert(target, 'The packaged renderer did not expose CDP.');
  socket = new WebSocket(target.webSocketDebuggerUrl);
  socket.addEventListener('message', event => {
    const message = JSON.parse(event.data), callback = pending.get(message.id); if (!callback) return;
    pending.delete(message.id); if (message.error) callback.reject(new Error(JSON.stringify(message.error))); else callback.resolve(message.result);
  });
  await new Promise((resolve, reject) => {socket.addEventListener('open', resolve, {once: true}); socket.addEventListener('error', reject, {once: true});});
  for (let i = 0; i < 300; i++) {if (await evaluate("!!window.reverie && !!document.querySelector('.composer textarea')")) return; await delay(100);}
  throw new Error('The packaged Composer did not become ready.');
}
async function stop() {
  socket?.close(); socket = undefined;
  for (const callback of pending.values()) callback.reject(new Error('Probe process closed.')); pending.clear();
  if (child?.pid && child.exitCode === null) {
    const exited = new Promise(resolve => child.once('exit', resolve));
    execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {windowsHide: true, stdio: 'ignore'});
    await exited;
  }
  child = undefined;
}
function stored() {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    db.exec('BEGIN');
    const messages = db.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(sessionId).map(row => JSON.parse(row.payload));
    const tasks = db.prepare('SELECT id,state,request FROM task_runs WHERE session_id=?').all(sessionId).map(row => ({...row, request: JSON.parse(row.request)}));
    const sessionCount = db.prepare('SELECT count(*) AS count FROM conversations WHERE deleted=0').get().count;
    db.exec('COMMIT'); return {messages, tasks, sessionCount};
  } finally { db.close(); }
}
try {
  await launch();
  paths = await evaluate('window.reverie.paths()');
  assert.equal(path.resolve(paths.desktopExecutable), executable);
  assert.equal(path.resolve(paths.kernelPath), path.join(path.dirname(executable), 'reverie.exe'));
  const state = (await request('getState')).state; assert.equal(state.core.implementation, 'rust');
  dbPath = path.join(state.workspace.project_data_dir, 'conversations.sqlite3');
  sessionId = (await request('createSession', {name: 'Packaged attachment restart'})).session.id;
  const configuration = await request('getConversationConfig', {sessionId});
  runId = crypto.randomUUID();
  const attachment = {name: path.basename(relativePath), relativePath, size: bytes.length, status: 'ready', kind: 'copy', version: digest(bytes), mime: 'image/png'};
  await request('queueConversationRun', {sessionId, runId, configuration: configuration.configuration, configurationRevision: configuration.revision, executionRoot: projectRoot, request: {prompt: '', attachments: [attachment]}});
  const queued = stored();
  assert.equal(queued.messages.length, 0); assert.equal(queued.tasks[0].state, 'queued'); assert.equal(requests.length, 0);
  checks.push('Actual packaged EXE queued an empty-prompt image run through production IPC and SQLite without a message or Provider call.');
  await stop(); await launch();
  let recovered;
  for (let i = 0; i < 400; i++) {
    if (serverError) throw serverError;
    recovered = stored(); const task = recovered.tasks.find(item => item.id === runId);
    if (task?.state === 'completed') break;
    assert(!['failed', 'interrupted', 'cancelled'].includes(task?.state), JSON.stringify(task));
    await delay(100);
  }
  assert.equal(recovered.tasks.length, 1); assert.equal(recovered.tasks[0].state, 'completed');
  assert.equal(recovered.messages.filter(message => message.role === 'user').length, 1);
  assert.equal(recovered.messages.find(message => message.role === 'user').raw_prompt, '');
  assert.equal(recovered.sessionCount, queued.sessionCount); assert.equal(requests.length, 1);
  assert(!JSON.stringify(recovered).includes('data:image/'));
  checks.push('A second packaged EXE process recovered the task once, delivered the exact PNG bytes and saved one user turn in the original session.');
  await stop(); await launch(); await delay(1500);
  assert.deepEqual(stored(), recovered); assert.equal(requests.length, 1);
  assert.equal(new Set(processes).size, 3);
  checks.push('A third packaged EXE process did not replay the completed task or duplicate the session, messages or Provider request.');
  const screenshot = await cdp('Page.captureScreenshot', {format: 'png'});
  fs.writeFileSync(path.join(root, 'recovered.png'), Buffer.from(screenshot.data, 'base64'));
  const report = {passed: true, verified_at: new Date().toISOString(), checks, executable, executable_sha256: digest(fs.readFileSync(executable)), asar_sha256: digest(fs.readFileSync(path.join(path.dirname(executable), 'resources/app.asar'))), kernel_sha256: digest(fs.readFileSync(paths.kernelPath)), processes, session_id: sessionId, run_id: runId, provider_requests: requests.length, image_sha256: digest(bytes), stored: recovered, scope: 'Actual rebuilt Windows unpacked EXE, production renderer/preload/host, sibling Rust core, local HTTP Provider and SQLite. No installer or cloud model interpretation acceptance.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, report: path.join(root, 'report.json'), processes}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, error: String(error.stack || error), checks, processes, provider_requests: requests.length}, null, 2));
  throw error;
} finally {
  await stop(); fs.writeFileSync(path.join(root, 'desktop.log'), output);
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
