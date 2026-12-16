import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const require = createRequire(import.meta.url);
const pty = require(path.resolve('ReverieCli-ui/node_modules/node-pty'));
const {Terminal} = require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const executable = path.resolve(process.argv[2]);
const directory = path.resolve(process.argv[3]);
assert.equal(process.platform, 'win32');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '工作区😀'), appRoot = path.join(root, 'application');
for (const folder of [project, path.join(appRoot, '.reverie')]) fs.mkdirSync(folder, {recursive: true});
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const executableHash = hash(executable);
const sourceFiles = ['ReverieCli-rs/crates/core/src/semantic_resources.rs', 'ReverieCli-rs/crates/cli/src/terminal/context.rs',
  'ReverieCli-rs/crates/cli/src/terminal/mod.rs', 'scripts/verification/rust-bridge-client.mjs', '1.txt', '2.txt']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file));
const sourceBefore = sourceFiles.map(file => ({file, sha256: hash(file)}));
const digest = 'a'.repeat(64), version = 'partial-cleanup-tui-fixture';
const store = path.join(appRoot, '.reverie/resources/semantic');
const pendingDirectory = 'removing-' + 'b'.repeat(32);
const target = path.join(store, 'versions', pendingDirectory);
const registryFile = path.join(store, 'active.json'), remainingFile = path.join(target, 'embedding/model.onnx');
fs.mkdirSync(path.dirname(remainingFile), {recursive: true});
fs.writeFileSync(remainingFile, 'leftover fixture');
fs.writeFileSync(registryFile, JSON.stringify({schema: 'reverie.semantic-activation.v1', revision: 7, current: null, previous: null, pending_removal: [],
  pending_cleanup: {[digest]: {directory: pendingDirectory, version, platform: 'windows', architecture: 'x86_64', bytes: 16}}}));
const beforeRegistry = fs.readFileSync(registryFile), beforeRemaining = hash(remainingFile);
let modelRequests = 0;
const server = http.createServer((request, response) => {modelRequests++; request.resume(); response.writeHead(500); response.end('Unexpected model call');});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  active_model_source: 'standard', active_model_index: 0,
  models: [{model: 'cleanup-tui-fixture', profile_id: 'cleanup-tui', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'fixture-only'}]}));
const environment = {...process.env, REVERIE_APP_ROOT: appRoot, MODELSCOPE_API_KEY: '', MODELSCOPE_TOKEN: '', MODELSCOPE_ACCESS_TOKEN: '',
  NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')};
let bridge, database, terminal, display, replies, terminalExit, output = '', phase = 'initialize';
const checks = [], phases = [];
function screenText() {
  const buffer = display.buffer.active;
  return Array.from({length: buffer.length}, (_, index) => buffer.getLine(index)?.translateToString(true) || '').join('\n');
}
function viewportText() {
  const buffer = display.buffer.active;
  return Array.from({length: display.rows}, (_, index) => buffer.getLine(buffer.viewportY + index)?.translateToString(true) || '').join('\n');
}
async function wait(condition, label) {
  fs.writeFileSync(path.join(root, 'last-phase.txt'), `${phase}: ${label}`);
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {if (condition()) return; await delay(20);}
  throw new Error(`Timed out: ${phase}: ${label}; exit=${JSON.stringify(terminalExit)}`);
}
function preserved() {
  assert.deepEqual(fs.readFileSync(registryFile), beforeRegistry);
  assert.equal(hash(remainingFile), beforeRemaining);
}
function capture(label) {
  fs.writeFileSync(path.join(root, `${phase}-${label}-screen.txt`), screenText());
  fs.writeFileSync(path.join(root, `${phase}-${label}-viewport.txt`), viewportText());
}
function saveTerminal() {
  if (!display) return;
  fs.writeFileSync(path.join(root, `${phase}-terminal.txt`), output);
  capture('final');
}
try {
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  const state = (await bridge.request('initialize', {projectRoot: project})).state;
  const sessionId = (await bridge.request('createSession', {name: 'Semantic cleanup terminal fixture'})).session.id;
  await bridge.request('shutdown');
  assert.equal((await bridge.closed).code, 0);
  bridge = undefined;
  database = new DatabaseSync(path.toNamespacedPath(path.join(state.workspace.project_data_dir, 'conversations.sqlite3')), {readOnly: true});
  const conversationsBefore = database.prepare('SELECT id FROM conversations WHERE deleted=0 ORDER BY id').all();
  assert.equal(conversationsBefore.length, 1);
  assert.equal(conversationsBefore[0].id, sessionId);
  const noConversationWork = () => {
    assert.equal(database.prepare('SELECT count(*) AS n FROM messages').get().n, 0);
    assert.equal(database.prepare('SELECT count(*) AS n FROM task_runs').get().n, 0);
    assert.deepEqual(database.prepare('SELECT id FROM conversations WHERE deleted=0 ORDER BY id').all(), conversationsBefore);
    assert.equal(modelRequests, 0);
  };
  preserved();
  for (phase of ['cancel', 'confirm']) {
    terminalExit = undefined; output = '';
    display = new Terminal({allowProposedApi: true, cols: 120, rows: 36, scrollback: 2000});
    terminal = pty.spawn(executable, ['--project', project, '--session', sessionId, '--no-index'], {
      name: 'xterm-256color', cols: display.cols, rows: display.rows, cwd: project, env: environment,
    });
    replies = display.onData(bytes => terminal.write(bytes));
    terminal.onData(bytes => {output += bytes; display.write(bytes);});
    terminal.onExit(value => {terminalExit = value;});
    await wait(() => screenText().includes('Reverie CLI 3.0.0-dev') && screenText().includes('Conversation: Semantic cleanup terminal fixture')
      && viewportText().includes('Enter send'), 'native terminal ready');
    preserved(); noConversationWork();
    terminal.write('/context status\r');
    await wait(() => screenText().includes('cleanup_pending') && screenText().includes(version), 'pending cleanup inventory');
    assert.ok(screenText().includes(digest));
    assert.ok(!screenText().includes('restart the kernel and remove the same digest'));
    capture('inventory'); preserved(); noConversationWork();
    checks.push(`${phase}: startup and terminal inventory preserve pending identity and bytes without model calls`);
    terminal.write(`/context remove ${digest}\r`);
    await wait(() => viewportText().includes('Remove managed resources') && viewportText().includes('Cancel'), 'explicit removal confirmation');
    capture('confirmation'); preserved();
    if (phase === 'cancel') {
      terminal.write('\r');
      await wait(() => !viewportText().includes('Remove managed resources'), 'default cancellation');
      const inventoryCount = (screenText().match(/"integrity": "cleanup_pending"/g) || []).length;
      terminal.write('/context status\r');
      await wait(() => (screenText().match(/"integrity": "cleanup_pending"/g) || []).length > inventoryCount,
        'cancelled inventory refresh');
      preserved(); noConversationWork();
      checks.push('Default Enter cancellation and a new inventory read preserve the original registry and partial bytes');
    } else {
      terminal.write('\x1b[B\r');
      await wait(() => !fs.existsSync(target) && !JSON.parse(fs.readFileSync(registryFile, 'utf8')).pending_cleanup?.[digest], 'confirmed retry cleanup');
      await wait(() => screenText().includes('"revision": 8') && !viewportText().includes('Context working')
        && !viewportText().includes('Remove managed resources') && viewportText().includes('Enter send'), 'terminal result delivered');
      const registry = JSON.parse(fs.readFileSync(registryFile, 'utf8'));
      assert.equal(registry.revision, 8);
      assert.equal(registry.current, null);
      assert.equal(registry.previous, null);
      assert.deepEqual(registry.pending_removal, []);
      assert.deepEqual(registry.pending_cleanup ?? {}, {});
      assert.deepEqual(fs.readdirSync(path.join(store, 'versions')), []);
      noConversationWork();
      checks.push('After a second native terminal launch, explicit selection removes only the fixture and clears pending cleanup with revision 7 to 8');
    }
    capture('result');
    terminal.write('/quit\r');
    await wait(() => terminalExit !== undefined, 'normal terminal exit');
    assert.equal(terminalExit.exitCode, 0);
    phases.push({phase, exit: terminalExit});
    saveTerminal(); replies.dispose(); display.dispose(); display = undefined;
  }
  const integrity = database.prepare('PRAGMA integrity_check').all();
  assert.deepEqual(integrity.map(row => row.integrity_check), ['ok']);
  noConversationWork();
  for (const source of sourceBefore) assert.equal(hash(source.file), source.sha256);
  assert.equal(hash(executable), executableHash);
  checks.push('Both normal exits, zero model requests/messages/task runs, original conversation identity, SQLite integrity and unchanged product/input hashes');
  const report = {schema: 'reverie.tui-semantic-removal-smoke.v1', passed: true, verified_at: new Date().toISOString(), executable,
    executable_sha256: executableHash, root, platform: process.platform, checks, phases, model_requests: modelRequests, sqlite_integrity: integrity,
    source_before: sourceBefore, source_after: sourceBefore.map(item => ({file: item.file, sha256: hash(item.file)})),
    registry_after: JSON.parse(fs.readFileSync(registryFile, 'utf8')),
    scope: 'Exact release, native Windows ConPTY input/output and SQLite, using a newly seeded tiny pending-cleanup fixture. Existing behavior acceptance only; not physical keyboard/IME, mapped runtime/ONNX inference, a new package or full terminal certification.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  saveTerminal();
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, error: String(error.stack || error), phase, terminalExit, checks, phases, model_requests: modelRequests}, null, 2) + '\n');
  throw error;
} finally {
  if (terminal && !terminalExit) terminal.kill();
  replies?.dispose(); display?.dispose(); database?.close();
  if (bridge) {bridge.child.kill(); await bridge.closed;}
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
if (process.platform === 'win32') process.exit(0);
