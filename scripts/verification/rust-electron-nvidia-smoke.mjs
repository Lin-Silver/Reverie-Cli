import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import http from 'node:http';
import {createRequire} from 'node:module';
import {spawn, execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const require = createRequire(import.meta.url), repository = path.resolve('.');
const uiRoot = path.join(repository, 'ReverieCli-ui');
const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/electron-nvidia');
assert.equal(process.platform, 'win32');
assert.equal(path.basename(path.dirname(executable)), 'release');
fs.mkdirSync(directory, {recursive: true});
const disk = fs.statfsSync(directory);
assert(disk.bavail * disk.bsize >= 64 * 1024 * 1024, 'Native Electron acceptance requires at least 64 MiB free for its isolated profile and evidence; obtain approval before cleanup.');
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'workspace'), appRoot = path.join(root, 'application'), runtimeRoot = path.join(root, 'desktop');
for (const location of [projectRoot, path.join(appRoot, '.reverie'), runtimeRoot]) fs.mkdirSync(location, {recursive: true});
fs.writeFileSync(path.join(projectRoot, '.gitignore'), '.reverie/\n');
execFileSync('git', ['init', '-q', projectRoot], {windowsHide: true});
assert.equal(path.resolve(execFileSync('git', ['-C', projectRoot, 'rev-parse', '--show-toplevel'], {windowsHide: true, encoding: 'utf8'}).trim()), projectRoot, 'The fixture must not discover the parent project repository.');
const configFile = path.join(appRoot, '.reverie/config.json');
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const kernelHash = hash(fs.readFileSync(executable));
const key = 'NVIDIA_GUI_FIXTURE_SECRET', traffic = [], model = 'minimaxai/minimax-m3.1-flash';
let bridge, serverFailure;
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.headers.authorization, `Bearer ${key}`);
    if (request.method === 'GET') {
      assert.equal(request.url, '/nvidia/v1/models');
      traffic.push({method: request.method, path: request.url});
      response.writeHead(200, {'content-type': 'application/json'});
      response.end(JSON.stringify({data: [{id: model}, {id: 'meta/muse-glimmer-30b'}]})); return;
    }
    assert.equal(request.method, 'POST'); assert.equal(request.url, '/nvidia/v1/chat/completions');
    let raw = ''; for await (const bytes of request) raw += bytes;
    const body = JSON.parse(raw); assert(!raw.includes(key));
    assert.equal(body.model, model); assert.equal(body.stream, false); assert.equal(body.max_tokens, 65536);
    const content = body.messages.at(-1).content;
    const text = typeof content === 'string' ? content : content.map(part => part.text || '').join('');
    const effort = text.includes('GUI_XHIGH') ? 'xhigh' : 'high';
    assert.deepEqual(body.chat_template_kwargs, {reasoning_effort: effort});
    traffic.push({method: request.method, path: request.url, body});
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: `NVIDIA_GUI_${effort}_CONFIRMED`}, finish_reason: 'stop'}]}));
  } catch (error) {serverFailure = error; response.writeHead(500); response.end(String(error));}
});
try {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const origin = `http://127.0.0.1:${server.address().port}`;
  fs.writeFileSync(configFile, JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false, api_max_retries: 0,
    active_model_source: 'standard', active_model_index: 0,
    models: [{model: 'gui-standard-before', profile_id: 'gui-standard', provider: 'openai-chat', base_url: origin + '/manual/v1', api_key: 'manual-fixture'}],
    nvidia: {api_url: origin + '/initial/v1', selected_model_id: model}}));
  bridge = startBridge(executable, projectRoot, appRoot); await bridge.ready;
  const sdk = async (action, payload = {}) => {
    const reply = await bridge.request(action, {projectRoot, ...payload}); assert.notEqual(reply.type, 'error', JSON.stringify(reply)); return reply;
  };
  const databasePath = path.join((await sdk('initialize')).state.workspace.project_data_dir, 'conversations.sqlite3');
  const older = (await sdk('createSession', {name: 'Preserved standard'})).session.id;
  const before = (await sdk('getConversationConfig', {sessionId: older})).configuration;
  const current = (await sdk('createSession', {name: 'NVIDIA GUI current'})).session.id;
  await sdk('shutdown'); assert.equal((await bridge.closed).code, 0); bridge = null;
  fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, coreAppRoot: appRoot,
    ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
  const options = {uiRoot, executable, root, projectRoot, appRoot, runtimeRoot, configFile, databasePath, older, before, current, origin, model, key, kernelHash};
  const optionsFile = path.join(root, 'options.json'); fs.writeFileSync(optionsFile, JSON.stringify(options));
  const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-nvidia-smoke.cjs'), optionsFile], {
    cwd: uiRoot, windowsHide: false, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, ELECTRON_ENABLE_LOGGING: '1',
      CARGO_TARGET_DIR: path.dirname(path.dirname(executable)), REVERIE_NVIDIA_GUI_KEY: key, NVIDIA_API_KEY: '',
      NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')}, stdio: ['ignore', 'pipe', 'pipe'],
  });
  const chunks = []; child.stdout.on('data', bytes => chunks.push(bytes)); child.stderr.on('data', bytes => chunks.push(bytes));
  const timer = setTimeout(() => child.kill(), 200000);
  const code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);}); clearTimeout(timer);
  fs.writeFileSync(path.join(root, 'electron.log'), Buffer.concat(chunks));
  fs.writeFileSync(path.join(root, 'http.json'), JSON.stringify(traffic, null, 2));
  if (serverFailure) throw serverFailure;
  assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2500));
  const report = JSON.parse(fs.readFileSync(path.join(root, 'report.json'), 'utf8')); assert.equal(report.passed, true);
  assert.equal(traffic.length, 3); assert.equal(traffic.filter(row => row.method === 'POST').length, 2);
  assert.equal(hash(fs.readFileSync(executable)), kernelHash);
  console.log(JSON.stringify({passed: true, checks: report.checks.length, requests: traffic.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'harness-failure.json'), JSON.stringify({passed: false, error: String(error.stack || error)}, null, 2));
  fs.writeFileSync(path.join(root, 'http.json'), JSON.stringify(traffic, null, 2)); throw error;
} finally {
  if (bridge) {bridge.child.stdin.end(); await bridge.closed;}
  server.close();
}
