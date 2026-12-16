import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const require = createRequire(import.meta.url), repository = path.resolve('.');
const uiRoot = path.join(repository, 'ReverieCli-ui');
const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/electron-session-export');
assert.equal(process.platform, 'win32', 'This acceptance drives the actual Windows directory picker.');
assert.equal(path.basename(path.dirname(executable)), 'release');
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'project'), appRoot = path.join(root, 'application'), runtimeRoot = path.join(root, 'desktop');
for (const entry of [projectRoot, path.join(appRoot, '.reverie'), runtimeRoot]) fs.mkdirSync(entry, {recursive: true});
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, active_model_source: 'standard', active_model_index: 0,
  models: [{model: 'export-fixture', provider: 'openai-chat', base_url: 'http://127.0.0.1:1/v1', api_key: 'EXPORT_CONFIG_SECRET', max_context_tokens: 128000}]}));
const settingsFile = path.join(runtimeRoot, 'desktop-settings.json');
fs.writeFileSync(settingsFile, JSON.stringify({projectRoot, coreAppRoot: appRoot, ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
let bridge = startBridge(executable, projectRoot, appRoot);
async function request(action, payload = {}, type) {
  const response = await bridge.request(action, {projectRoot, ...payload});
  assert.equal(response.type, type, JSON.stringify(response)); return response;
}
try {
  await bridge.ready;
  const state = (await request('initialize', {}, 'state')).state;
  const session = (await request('createSession', {name: '完整导出验收 😀'}, 'session.created')).session;
  await request('aioState', {assistantId: 'aio'}, 'aio.state');
  await request('aioControl', {assistantId: 'aio', enable: true}, 'aio.state');
  await request('aioControl', {assistantId: 'aio', enable: false}, 'aio.state');
  await request('getSession', {assistantId: 'aio', sessionId: 'aio-mainline'}, 'session');
  await request('shutdown', {}, 'shutdown'); assert.equal((await bridge.closed).code, 0);
  const cases = [
    {sessionId: session.id, name: session.name, dbPath: path.join(state.workspace.project_data_dir, 'conversations.sqlite3')},
    {sessionId: 'aio-mainline', assistantId: 'aio', dbPath: path.join(appRoot, '.reverie/aio/conversations.sqlite3')},
  ];
  for (const entry of cases) {
    const db = new DatabaseSync(path.toNamespacedPath(entry.dbPath));
    try {
      db.exec('BEGIN IMMEDIATE');
      const insert = db.prepare('INSERT INTO messages VALUES (?,?,?,?,?)');
      for (let index = 0; index < 143; index++) {
        const payload = JSON.stringify({role: index % 2 ? 'Reverie' : 'user', content: `EXPORT_${entry.sessionId}_${index}\r\n完整文本 😀 café\n`, extra: {token: 'ordinary-message-field'}});
        insert.run(entry.sessionId, index, `${entry.sessionId}-${index}`, payload, digest(payload));
      }
      db.prepare('UPDATE conversations SET message_count=143,revision=revision+1 WHERE id=?').run(entry.sessionId);
      if (entry.assistantId) {
        db.prepare("INSERT OR IGNORE INTO aio_segments(id,date,summary) VALUES (1,'2026-11-29','导出分段')").run();
        db.prepare("INSERT INTO aio_events(id,segment,kind,branch,created_at,payload) VALUES ('export-event',1,'result',?,'2026-11-29',?)").run(entry.sessionId, JSON.stringify({text: '完整事件 😀', configuration: {api_key: 'EVENT_CONFIG_SECRET', private: true}}));
      }
      db.exec('COMMIT');
    } finally { db.close(); }
  }
  bridge = startBridge(executable, projectRoot, appRoot); await bridge.ready;
  for (const entry of cases) {
    const owner = {sessionId: entry.sessionId, ...(entry.assistantId ? {assistantId: entry.assistantId} : {})};
    const page = (await request('getSession', {...owner, select: false, limit: 60}, 'session')).session;
    assert.equal(page.messages.length, 60); assert.equal(page.total, 143); assert.equal(page.before, 83);
    entry.name = page.name; entry.expected = {};
    for (const format of ['markdown', 'json']) entry.expected[format] = await request('exportSession', {...owner, format}, 'session.exported');
  }
  await request('getSession', {sessionId: session.id}, 'session');
  await request('shutdown', {}, 'shutdown'); assert.equal((await bridge.closed).code, 0);
  const options = {uiRoot, projectRoot, appRoot, runtimeRoot, outputRoot: root, cases, kernel: {executable, sha256: digest(fs.readFileSync(executable))}, build: JSON.parse(fs.readFileSync(path.join(uiRoot, 'dist-electron/reverie-build.json'), 'utf8'))};
  const optionsFile = path.join(root, 'options.json'); fs.writeFileSync(optionsFile, JSON.stringify(options));
  const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-session-export-probe.cjs'), optionsFile], {
    cwd: uiRoot, windowsHide: true, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, CARGO_TARGET_DIR: path.dirname(path.dirname(executable))}, stdio: ['ignore', 'pipe', 'pipe'],
  });
  const chunks = []; child.stdout.on('data', bytes => chunks.push(bytes)); child.stderr.on('data', bytes => chunks.push(bytes));
  const timer = setTimeout(() => child.kill(), 180_000);
  const code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);}); clearTimeout(timer);
  fs.writeFileSync(path.join(root, 'electron.log'), Buffer.concat(chunks));
  assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2500));
  const report = JSON.parse(fs.readFileSync(path.join(root, 'report.json'), 'utf8')); assert.equal(report.passed, true);
  assert.equal(digest(fs.readFileSync(executable)), options.kernel.sha256);
  console.log(JSON.stringify({passed: true, build: options.build.id, checks: report.checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, error: String(error.stack || error)}, null, 2)); throw error;
} finally {
  if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
}
