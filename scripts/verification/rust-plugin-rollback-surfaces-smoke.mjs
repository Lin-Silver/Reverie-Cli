import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {setTimeout as delay} from 'node:timers/promises';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArgument, outputArgument] = process.argv.slice(2);
assert(executableArgument && outputArgument, 'Usage: rust-plugin-rollback-surfaces-smoke.mjs <release-exe> <output>');
assert.equal(process.platform, 'win32');
const executable = fs.realpathSync(executableArgument), output = path.resolve(outputArgument), repository = fs.realpathSync('.');
assert(!path.relative(repository, output).startsWith('..'));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), require = createRequire(import.meta.url);
const uiRoot = path.join(repository, 'ReverieCli-ui'), phases = [], fixtures = [], checks = [];
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex'), kernelHash = hash(executable);
const product = ['ReverieCli-rs/crates/core/src/plugins/store.rs', 'ReverieCli-rs/crates/core/src/plugins/tests.rs',
  'ReverieCli-rs/crates/core/src/skill_actions.rs',
  'ReverieCli-rs/crates/cli/src/terminal/plugins.rs', 'ReverieCli-ui/src/PluginsView.tsx', 'ReverieCli-ui/src/plugin-state.ts',
  'ReverieCli-ui/dist/index.html', 'ReverieCli-ui/dist-electron/main.js', 'ReverieCli-ui/dist-electron/preload.js',
  'scripts/verification/rust-bridge-client.mjs', 'scripts/verification/rust-electron-plugin-rollback-probe.cjs', '1.txt', '2.txt']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file)).map(file => ({file, sha256: hash(file)}));
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
let bridge, terminal, display, replies, terminalExit, report, terminalOutput = '', phase = '', modelRequests = 0;
const server = http.createServer((request, response) => {modelRequests++; request.resume(); response.writeHead(500); response.end('Unexpected model request');});
async function seed(name) {
  const directory = path.join(root, name), project = path.join(directory, 'workspace'), appRoot = path.join(directory, 'application'), source = path.join(directory, 'source');
  fs.mkdirSync(project, {recursive: true}); fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true}); fs.mkdirSync(path.join(source, 'skills/sample'), {recursive: true});
  fs.copyFileSync('LICENSE', path.join(source, 'LICENSE'));
  fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
    active_model_source: 'standard', active_model_index: 0,
    models: [{model: 'rollback-surface-fixture', provider: 'openai-chat', api_key: 'fixture-only', base_url: `http://127.0.0.1:${server.address().port}/v1`}]}));
  bridge = startBridge(executable, project, appRoot); await bridge.ready;
  const state = (await bridge.request('initialize', {projectRoot: project})).state;
  const session = (await bridge.request('createSession', {name: 'Plugin rollback surface fixture'})).session;
  async function prepare(version, permission, pluginId) {
    fs.writeFileSync(path.join(source, 'plugin.json'), JSON.stringify({name: 'rollback-surface-fixture', version, license: 'MIT', skills: './skills', permissions: [permission]}));
    fs.writeFileSync(path.join(source, 'skills/sample/SKILL.md'), `---\nname: rollback-surface\ndescription: Isolated rollback acceptance.\n---\n${version} body 中文😀\n`);
    const candidate = await bridge.request('preparePlugin', {source: {kind: 'directory', location: source}, plugin_id: pluginId});
    assert.equal(candidate.type, 'plugin.prepared'); return candidate;
  }
  async function activate(candidate) {const r = await bridge.request('activatePlugin', {plugin_id: candidate.plugin_id, candidate_sha256: candidate.candidate.sha256,
    approved_sha256: candidate.candidate.sha256, approved_profile_sha256: candidate.candidate.approval_profile_sha256}); assert.equal(r.type, 'plugin.updated');}
  const first = await prepare('1.0.0', 'files.read'); await activate(first);
  assert.equal((await bridge.request('setPluginTrust', {pluginId: first.plugin_id, trusted: true, candidate_sha256: first.candidate.sha256,
    approval_profile_sha256: first.candidate.approval_profile_sha256})).type, 'plugin.updated');
  assert.equal((await bridge.request('setPluginEnabled', {pluginId: first.plugin_id, enabled: true})).type, 'plugin.updated');
  const second = await prepare('2.0.0', 'files.write', first.plugin_id); await activate(second);
  assert.notEqual(first.candidate.approval_profile_sha256, second.candidate.approval_profile_sha256);
  assert.equal((await bridge.request('shutdown')).type, 'shutdown'); const exit = await bridge.closed;
  save(path.join(directory, 'seed-sdk.json'), {exit, events: bridge.events}); bridge = undefined; assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
  const store = path.join(appRoot, '.reverie/extensions/installations'), registryFile = path.join(store, 'active.json');
  const originalFile = path.join(store, 'versions', first.plugin_id, first.candidate.sha256, 'package/skills/sample/SKILL.md');
  const damagedFile = path.join(store, 'versions', first.plugin_id, second.candidate.sha256, 'package/skills/sample/SKILL.md');
  fs.writeFileSync(damagedFile, 'CORRUPT_CURRENT_SURFACE');
  const fixture = {root: directory, uiRoot, executable, kernelHash, project, appRoot, sessionId: session.id, database: path.join(state.workspace.project_data_dir, 'conversations.sqlite3'),
    runtimeRoot: path.join(directory, 'desktop'), first, second, registryFile, originalFile, damagedFile, originalHash: hash(originalFile), beforeRegistry: fs.readFileSync(registryFile).toString('base64')};
  fixtures.push(fixture); save(path.join(directory, 'fixture.json'), fixture); return fixture;
}
function checkDatabase(fixture) {
  const db = new DatabaseSync(path.toNamespacedPath(fixture.database), {readOnly: true});
  try {
    assert.deepEqual(db.prepare('PRAGMA integrity_check').all().map(row => row.integrity_check), ['ok']);
    assert.deepEqual(db.prepare('SELECT id FROM conversations WHERE deleted=0').all().map(row => row.id), [fixture.sessionId]);
    for (const table of ['messages', 'task_runs']) assert.equal(db.prepare(`SELECT count(*) AS n FROM ${table}`).get().n, 0);
  } finally {db.close();}
}
function preserved(fixture) {assert.equal(hash(fixture.originalFile), fixture.originalHash); assert.equal(fs.readFileSync(fixture.damagedFile, 'utf8'), 'CORRUPT_CURRENT_SURFACE'); assert.equal(modelRequests, 0);}
function screenText() {const buffer = display.buffer.active; return Array.from({length: buffer.length}, (_, i) => buffer.getLine(i)?.translateToString(true) || '').join('\n');}
function viewportText() {const b = display.buffer.active; return Array.from({length: display.rows}, (_, i) => b.getLine(b.viewportY + i)?.translateToString(true) || '').join('\n');}
async function wait(condition, label) {fs.writeFileSync(path.join(root, 'tui-last-phase.txt'), `${phase}: ${label}`); const end = Date.now() + 15000; while (Date.now() < end) {if (condition()) return; await delay(20);} throw Error(`Timed out: ${phase}: ${label}; exit=${JSON.stringify(terminalExit)}`);}
function capture() {if (display) {fs.writeFileSync(path.join(root, `tui-${phase}-raw.txt`), terminalOutput); fs.writeFileSync(path.join(root, `tui-${phase}-screen.txt`), screenText()); fs.writeFileSync(path.join(root, `tui-${phase}-viewport.txt`), viewportText());}}
try {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const gui = await seed('electron');
  fs.mkdirSync(gui.runtimeRoot, {recursive: true});
  fs.writeFileSync(path.join(gui.runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot: gui.project, coreAppRoot: gui.appRoot,
    ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
  const optionsFile = path.join(gui.root, 'fixture.json');
  for (phase of ['cancel', 'confirm', 'restart']) {
    const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-plugin-rollback-probe.cjs'), optionsFile, phase], {
      cwd: uiRoot, windowsHide: false, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, CARGO_TARGET_DIR: path.dirname(path.dirname(executable))}, stdio: ['ignore', 'pipe', 'pipe'],
    });
    const chunks = []; child.stdout.on('data', b => chunks.push(b)); child.stderr.on('data', b => chunks.push(b));
    const timer = setTimeout(() => child.kill(), 190000);
    let code; try {code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);});} finally {clearTimeout(timer);}
    fs.writeFileSync(path.join(gui.root, `${phase}-electron.log`), Buffer.concat(chunks));
    assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2000));
    const report = JSON.parse(fs.readFileSync(path.join(gui.root, `${phase}-report.json`), 'utf8')); assert.equal(report.passed, true); phases.push(report);
    preserved(gui); checkDatabase(gui);
  }
  checks.push('Three production Electron launches: corrupt-current startup, cancel, precise approval, recovery, damaged-target rejection and persisted restart');
  const tui = await seed('terminal'), before = JSON.parse(Buffer.from(tui.beforeRegistry, 'base64').toString('utf8'));
  const pty = require(path.join(uiRoot, 'node_modules/node-pty')), {Terminal} = require(path.join(uiRoot, 'node_modules/@xterm/headless'));
  for (phase of ['cancel', 'confirm', 'restart']) {
    terminalExit = undefined; terminalOutput = ''; display = new Terminal({allowProposedApi: true, cols: 120, rows: 36, scrollback: 3000});
    terminal = pty.spawn(executable, ['--project', tui.project, '--session', tui.sessionId, '--no-index'], {name: 'xterm-256color', cols: display.cols, rows: display.rows, cwd: tui.project, env: {...process.env, REVERIE_APP_ROOT: tui.appRoot}});
    replies = display.onData(bytes => terminal.write(bytes)); terminal.onData(bytes => {terminalOutput += bytes; display.write(bytes);}); terminal.onExit(value => {terminalExit = value;});
    await wait(() => screenText().includes('Conversation: Plugin rollback surface fixture') && viewportText().includes('Enter send'), 'native terminal ready');
    preserved(tui);
    if (phase === 'restart') {
      terminal.write('/plugins list\r'); await wait(() => screenText().includes(`active ${tui.first.candidate.sha256}`), 'recovered active hash visible after restart');
    } else {
      assert.equal(fs.readFileSync(tui.registryFile).toString('base64'), tui.beforeRegistry);
      terminal.write(`/plugins rollback ${tui.first.plugin_id}\r`);
      await wait(() => viewportText().includes('Confirm rollback for') && viewportText().includes('Confirm inspected operation'), 'inspected rollback confirmation');
      assert(screenText().includes('Execution profile changed')); assert(screenText().includes(tui.first.candidate.approval_profile_sha256));
      assert.equal(fs.readFileSync(tui.registryFile).toString('base64'), tui.beforeRegistry);
      if (phase === 'cancel') {
        terminal.write('\r'); await wait(() => !viewportText().includes('Confirm rollback for'), 'default cancellation');
        assert.equal(fs.readFileSync(tui.registryFile).toString('base64'), tui.beforeRegistry);
      } else {
        terminal.write('\x1b[B\r');
        await wait(() => JSON.parse(fs.readFileSync(tui.registryFile, 'utf8')).plugins[tui.first.plugin_id].current === tui.first.candidate.sha256, 'confirmed rollback saved');
        await wait(() => !viewportText().includes('Confirm rollback for') && viewportText().includes('Enter send'), 'rollback result delivered');
      }
    }
    const current = JSON.parse(fs.readFileSync(tui.registryFile, 'utf8'));
    assert.equal(current.revision, before.revision + (phase === 'cancel' ? 0 : 1));
    if (phase !== 'cancel') {assert.equal(current.plugins[tui.first.plugin_id].current, tui.first.candidate.sha256); assert.equal(current.plugins[tui.first.plugin_id].hooks_enabled, false);}
    preserved(tui); checkDatabase(tui); capture(); terminal.write('/quit\r'); await wait(() => terminalExit !== undefined, 'normal terminal exit');
    assert.equal(terminalExit.exitCode, 0); phases.push({surface: 'terminal', phase, exit: terminalExit}); capture(); replies.dispose(); display.dispose(); display = undefined; terminal = undefined;
  }
  checks.push('Three actual Windows ConPTY launches: corrupt-current startup, inspected profile approval, default cancellation, explicit recovery and restart inventory');
  for (const fixture of fixtures) {preserved(fixture); checkDatabase(fixture);}
  for (const row of product) assert.equal(hash(row.file), row.sha256, row.file); assert.equal(hash(executable), kernelHash); assert.equal(modelRequests, 0);
  checks.push('Healthy/damaged package bytes retained; original sessions, zero messages/task runs/model requests, SQLite integrity and exact source/input/build identities');
  report = {passed: true, verified_at: new Date().toISOString(), root, executable, executable_sha256: kernelHash, checks, phases, product, model_requests: modelRequests,
    scope: 'Current Windows Electron main/preload/renderer and actual Rust release plus ConPTY; directory-package damaged-current explicit rollback. Not a new packaged build, hardware input/IME, all extension components or cross-platform acceptance.'};
} catch (error) {capture(); save(path.join(root, 'failure.json'), {passed: false, error: error.stack, checks, phases, model_requests: modelRequests, product}); throw error;}
finally {
  if (terminal && terminalExit === undefined) terminal.kill(); replies?.dispose(); display?.dispose();
  if (bridge) {await bridge.request('shutdown'); await bridge.closed;}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
save(path.join(root, 'report.json'), report);
console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
// Windows ConPTY reader workers can outlive the verified terminal exits.
if (process.platform === 'win32') process.exit(0);
