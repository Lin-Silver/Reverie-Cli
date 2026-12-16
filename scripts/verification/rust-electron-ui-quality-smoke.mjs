import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawn, execFileSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArg, outputArg, phase = 'candidate', suite = 'core'] = process.argv.slice(2);
assert(executableArg && outputArg, 'Usage: node rust-electron-ui-quality-smoke.mjs <reverie.exe> <new-output> [baseline|candidate]');
assert(['baseline', 'candidate'].includes(phase));
assert(['core', 'matrix', 'boundary', 'system'].includes(suite));
const executable = path.resolve(executableArg), output = path.resolve(outputArg), uiRoot = path.resolve('ReverieCli-ui');
assert(!fs.existsSync(output), 'Preserve earlier runs; choose a new output directory');
fs.mkdirSync(output, {recursive: true});
const projectRoot = path.join(output, 'workspace'), appRoot = path.join(output, 'application'), runtimeRoot = path.join(output, 'desktop');
fs.mkdirSync(projectRoot); fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true}); fs.mkdirSync(runtimeRoot);
execFileSync('git', ['init', '-q', projectRoot], {windowsHide: true});
fs.writeFileSync(path.join(projectRoot, '界面检查.md'), '# UI quality\n\n中文与 Emoji 👩‍💻，长路径、表格、代码和键盘操作。\n');
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const write = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const traffic = [], state = {catalogError: false}, environment = {
  REVERIE_UI_QUALITY_KEY: 'UI_QUALITY_FIXTURE_ONLY', OPENCODE_API_KEY: '', OPENCODE_TOKEN: '', NVIDIA_API_KEY: '', MODELSCOPE_API_KEY: '', NO_PROXY: '127.0.0.1,localhost',
};
const answer = '界面检查完成。\n\n**原文保留**与中文 👩‍💻 应可清晰阅读。\n\n- 第一项：确认操作\n- 第二项：保存结果\n\n```rust\nfn main() { println!("Reverie"); }\n```\n\n| 状态 | 结果 |\n| --- | --- |\n| 检查 | 已通过 |';
let origin = '', bridge, child, timer;
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const bytes of request) raw += bytes;
    const body = raw ? JSON.parse(raw) : null;
    traffic.push({method: request.method, path: request.url, body, sha256: hash(raw)});
    if (request.method === 'POST' && request.url === '/__quality__/catalog-error') {
      assert.equal(typeof body.enabled, 'boolean'); state.catalogError = body.enabled;
      response.writeHead(200, {'content-type':'application/json'}); response.end('{}'); return;
    }
    if (request.method === 'GET') {
      assert.equal(request.url, '/catalog/models');
      if (state.catalogError) { response.writeHead(503); response.end('{}'); return; }
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify({data: Array.from({length: 24}, (_, index) => ({
        id: `quality-${index}`, name: `Reverie 界面验证模型 ${String(index + 1).padStart(2, '0')} · 中文与长名称`, type: 'chat', recommended_api: 'chat-completions',
        api: {'chat-completions': {base_url: origin + '/native'}}, limit: {context: 200000, output: 8192},
        modalities: {input: ['text'], output: ['text']}, capabilities: {tools: {supported: true}},
      }))}));
      return;
    }
    assert.equal(request.url, '/native/chat/completions');
    assert.equal(request.headers.authorization, 'Bearer UI_QUALITY_FIXTURE_ONLY');
    assert(!raw.includes('UI_QUALITY_FIXTURE_ONLY'));
    if (body.stream) {
      response.writeHead(200, {'content-type': 'text/event-stream'});
      for (const text of [answer.slice(0, 8), answer.slice(8)]) response.write('data: ' + JSON.stringify({choices: [{delta: {content: text}}]}) + '\n\n');
      response.end('data: [DONE]\n\n');
    } else {
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: answer}, finish_reason: 'stop'}], usage: {prompt_tokens: 20, completion_tokens: 30}}));
    }
  } catch (error) { state.failure = String(error.stack || error); response.writeHead(500); response.end('{}'); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
origin = `http://127.0.0.1:${server.address().port}`;
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({
  mode: 'reverie', auto_index: false, stream_responses: true, api_max_retries: 0, active_model_source: 'opencode',
  opencode: {api_url: origin + '/catalog', api_key_env: 'REVERIE_UI_QUALITY_KEY', selected_model_id: 'quality-0', timeout: 3},
}));
async function rpc(action, payload = {}) {
  const result = await bridge.request(action, {projectRoot, ...payload}, 40000);
  assert.notEqual(result.type, 'error', JSON.stringify(result)); return result;
}
try {
  bridge = startBridge(executable, projectRoot, appRoot, environment); await bridge.ready;
  const initialized = await rpc('initialize'), databasePath = path.join(initialized.state.workspace.project_data_dir, 'conversations.sqlite3');
  await rpc('refreshModelSources', {source: 'opencode'});
  await rpc('selectModel', {source: 'opencode', modelId: 'quality-0'});
  for (let index = 0; index < 88; index++) await rpc('createSession', {name: `界面验收 ${String(index + 1).padStart(3, '0')} · 很长的中文会话名称 👩‍💻 C:\\workspace\\projects`});
  const current = (await rpc('createSession', {name: '界面验收 · 当前会话'})).session.id;
  for (let index = 0; index < 3; index++) await rpc('runPrompt', {sessionId: current, runId: `quality-seed-${index}`, prompt: `检查界面 ${index + 1}：中文、Emoji 👩‍💻、长路径与原文。`, noIndex: true});
  const before = (await rpc('getSession', {sessionId: current, select: false})).session;
  assert.equal(before.messages.length, 6);
  write('session-before.json', before);
  await rpc('shutdown'); assert.equal((await bridge.closed).code, 0); bridge = null;
  const beforeDb = new DatabaseSync(path.toNamespacedPath(databasePath), {readOnly: true});
  const originalRows = beforeDb.prepare('SELECT session_id,sequence,payload,digest FROM messages ORDER BY session_id,sequence').all();
  beforeDb.close(); write('sqlite-before.json', originalRows);
  fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, workspaceRoots: [projectRoot], coreAppRoot: appRoot, theme: 'dark',
    ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', fontSize: 'comfortable', recentProjects: [projectRoot]}}));
  const options = {root: output, uiRoot, executable, projectRoot, appRoot, runtimeRoot, databasePath, current, phase, suite, fixtureOrigin:origin, kernelHash: hash(fs.readFileSync(executable))};
  const optionsFile = path.join(output, 'options.json'); write('options.json', options);
  const require = createRequire(import.meta.url), electron = require(path.join(uiRoot, 'node_modules/electron'));
  const env = {...process.env, ...environment, CARGO_TARGET_DIR: path.dirname(path.dirname(executable)), REVERIE_APP_ROOT: appRoot, REVERIE_DESKTOP_RUNTIME_ROOT: runtimeRoot};
  delete env.ELECTRON_RUN_AS_NODE;
  child = spawn(electron, [path.resolve('scripts/verification/rust-electron-ui-quality-probe.cjs'), optionsFile], {cwd: uiRoot, env, windowsHide: false, stdio: ['ignore', 'pipe', 'pipe']});
  const logs = []; child.stdout.on('data', bytes => logs.push(bytes)); child.stderr.on('data', bytes => logs.push(bytes));
  timer = setTimeout(() => { execFileSync('taskkill', ['/pid', String(child.pid), '/t', '/f'], {windowsHide: true}); }, suite==='system'?1800000:600000);
  const exit = await new Promise((resolve, reject) => { child.once('error', reject); child.once('close', (code, signal) => resolve({code, signal})); });
  clearTimeout(timer); write('electron-exit.json', exit); fs.writeFileSync(path.join(output, 'electron.log'), Buffer.concat(logs));
  assert.equal(exit.code, 0, Buffer.concat(logs).toString().slice(-2500));
  assert(!fs.existsSync(path.join(output, 'ui-failure.json')), fs.existsSync(path.join(output, 'ui-failure.json')) ? fs.readFileSync(path.join(output, 'ui-failure.json'), 'utf8').slice(0,2500) : '');
  const db = new DatabaseSync(path.toNamespacedPath(databasePath), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    const rows = db.prepare('SELECT sequence,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(current);
    for (const row of rows) assert.equal(hash(row.payload), row.digest);
    write('independent-sqlite.json', {integrity: 'ok', message_count: rows.length, messages: rows});
    assert.equal(rows.length, 6, 'Layout and navigation must not add messages');
    assert.deepEqual(db.prepare('SELECT session_id,sequence,payload,digest FROM messages ORDER BY session_id,sequence').all(), originalRows, 'Every original message must remain byte-for-byte unchanged');
  } finally { db.close(); }
  assert(!state.failure, state.failure);
  const report = JSON.parse(fs.readFileSync(path.join(output, 'ui-report.json'), 'utf8'));
  write('http.json', traffic);
  assert.equal(hash(fs.readFileSync(executable)), options.kernelHash);
  console.log(JSON.stringify({phase, passed: report.passed, captures: report.captures.length, checks: report.checks.length, failed: report.checks.filter(check => !check.passed), output}));
  if (!report.passed) process.exitCode = 1;
} catch (error) { write('failure.json', {error: String(error.stack || error)}); throw error; }
finally { clearTimeout(timer); if (bridge) { bridge.child.stdin.end(); await bridge.closed; } server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); write('http.json', traffic); }
