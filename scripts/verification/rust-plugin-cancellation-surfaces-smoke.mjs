import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArg, outputArg, helperArg] = process.argv.slice(2);
assert(exeArg && outputArg && helperArg, 'Usage: rust-plugin-cancellation-surfaces-smoke.mjs <exe> <output> <native-lock-helper>');
assert.equal(process.platform, 'win32');
const executable = fs.realpathSync(exeArg), helper = fs.realpathSync(helperArg), output = path.resolve(outputArg), repository = fs.realpathSync('.');
assert(!path.relative(repository, output).startsWith('..')); fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), uiRoot = path.join(repository, 'ReverieCli-ui'), require = createRequire(import.meta.url);
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex'), kernelHash = hash(executable);
const save = (file, data) => fs.writeFileSync(file, JSON.stringify(data, null, 2) + '\n', {flag: 'wx'});
const checks = [], phases = [], identities = ['1.txt', '2.txt', 'ReverieCli-ui/src/plugin-state.ts', 'ReverieCli-ui/src/PluginsView.tsx', 'ReverieCli-ui/src/PluginsView.test.tsx', 'ReverieCli-ui/src/i18n.tsx',
  'ReverieCli-ui/dist/index.html', 'ReverieCli-ui/dist-electron/main.js', 'ReverieCli-ui/dist-electron/preload.js']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file)).map(file => ({file, sha256: hash(file)}));
let bridge, terminal, terminalExit, display, replies, guard, guardClosed, raw = '', phase = '', report;
function version(source, n) {
  fs.writeFileSync(path.join(source, 'plugin.json'), JSON.stringify({name: 'cancellation-surface', version: `${n}.0.0`, license: 'MIT', skills: './skills'}));
  fs.writeFileSync(path.join(source, 'skills/sample/SKILL.md'), `---\nname: cancel-surface\ndescription: Test fixture\n---\n${n} 中文😀\n`);
}
async function seed(name) {
  const directory = path.join(root, name), project = path.join(directory, 'work'), appRoot = path.join(directory, 'app'), source = path.join(directory, 'source');
  for (const dir of [project, path.join(appRoot, '.reverie'), path.join(source, 'skills/sample')]) fs.mkdirSync(dir, {recursive: true});
  fs.copyFileSync('LICENSE', path.join(source, 'LICENSE')); version(source, 1);
  fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, models: []}));
  bridge = startBridge(executable, project, appRoot); await bridge.ready;
  const session = await bridge.request('createSession', {name: 'Plugin cancellation surface'}); assert.equal(session.type, 'session.created');
  const first = await bridge.request('preparePlugin', {source: {kind: 'directory', location: source}}); assert.equal(first.type, 'plugin.prepared');
  assert.equal((await bridge.request('activatePlugin', {plugin_id: first.plugin_id, candidate_sha256: first.candidate.sha256, approved_sha256: first.candidate.sha256})).type, 'plugin.updated');
  await bridge.request('shutdown'); const exit = await bridge.closed; save(path.join(directory, 'seed-sdk.json'), {exit, events: bridge.events}); bridge = undefined;
  assert.equal(exit.code, 0); assert.equal(exit.stderr, ''); version(source, 2);
  const registryFile = path.join(appRoot, '.reverie/extensions/installations/active.json');
  return {root: directory, uiRoot, executable, helper, kernelHash, project, appRoot, first, registryFile, sessionId: session.session.id,
    runtimeRoot: path.join(directory, 'desktop'), beforeRegistry: fs.readFileSync(registryFile).toString('base64')};
}
async function hold(file) {
  guard = spawn(helper, [file], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
  guardClosed = new Promise(resolve => guard.once('exit', resolve));
  await new Promise((resolve, reject) => {const lines = createInterface({input: guard.stdout}); lines.once('line', line => line === 'HELD' ? resolve() : reject(Error(line))); guard.once('error', reject);});
}
async function release() {if (guard) {guard.stdin.end('release\n'); assert.equal(await guardClosed, 0); guard = undefined;}}
function text() {const b = display.buffer.active; return Array.from({length: b.length}, (_, i) => b.getLine(i)?.translateToString(true) || '').join('\n');}
async function wait(condition, label, milliseconds = 15000) {
  fs.writeFileSync(path.join(root, 'tui-last-phase.txt'), `${phase}: ${label}`);
  const end = Date.now() + milliseconds; while (Date.now() < end) {if (condition()) return; await delay(20);} throw Error(`Timed out: ${label}`);
}
function capture() {if (display) {fs.writeFileSync(path.join(root, `tui-${phase}-raw.txt`), raw); fs.writeFileSync(path.join(root, `tui-${phase}-screen.txt`), text());}}
try {
  const gui = await seed('electron'); fs.mkdirSync(gui.runtimeRoot, {recursive: true});
  fs.writeFileSync(path.join(gui.runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot: gui.project, coreAppRoot: gui.appRoot,
    ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
  const options = path.join(gui.root, 'options.json'); save(options, gui);
  for (phase of ['cancel-retry', 'restart']) {
    const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-plugin-cancellation-probe.cjs'), options, phase],
      {cwd: uiRoot, windowsHide: false, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, CARGO_TARGET_DIR: path.dirname(path.dirname(executable))}, stdio: ['ignore', 'pipe', 'pipe']});
    const chunks = []; child.stdout.on('data', b => chunks.push(b)); child.stderr.on('data', b => chunks.push(b));
    const timer = setTimeout(() => child.kill(), 110000);
    let code; try {code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);});} finally {clearTimeout(timer);}
    fs.writeFileSync(path.join(gui.root, `${phase}-electron.log`), Buffer.concat(chunks)); assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2000));
    const receipt = JSON.parse(fs.readFileSync(path.join(gui.root, `${phase}-report.json`))); assert.equal(receipt.passed, true); phases.push({surface: 'electron', pid: child.pid, code, receipt});
  }
  checks.push('Two production Electron launches: pointer-driven update cancellation under held writer, unchanged registration, retry and restart');
  const tui = await seed('terminal'), before = Buffer.from(tui.beforeRegistry, 'base64'), revision = JSON.parse(before).revision;
  const pty = require(path.join(uiRoot, 'node_modules/node-pty')), {Terminal} = require(path.join(uiRoot, 'node_modules/@xterm/headless'));
  for (phase of ['cancel-retry', 'restart']) {
    terminalExit = undefined; raw = ''; display = new Terminal({allowProposedApi: true, cols: 120, rows: 36, scrollback: 3000});
    terminal = pty.spawn(executable, ['--project', tui.project, '--session', tui.sessionId, '--no-index'], {name: 'xterm-256color', cols: 120, rows: 36, cwd: tui.project, env: {...process.env, REVERIE_APP_ROOT: tui.appRoot}});
    replies = display.onData(bytes => terminal.write(bytes)); terminal.onData(bytes => {raw += bytes; display.write(bytes);}); terminal.onExit(value => {terminalExit = value;});
    await wait(() => text().includes('Conversation: Plugin cancellation surface') && text().includes('Enter send'), 'terminal ready');
    if (phase === 'cancel-retry') {
      await hold(path.join(path.dirname(tui.registryFile), 'activation.lock'));
      terminal.write(`/plugins update ${tui.first.plugin_id}\r`); await wait(() => text().includes('Plugin updatePlugin'), 'pending update');
      await delay(150); assert.deepEqual(fs.readFileSync(tui.registryFile), before);
      const start = Date.now(); terminal.write('/plugins stop\r'); await wait(() => /Extension operation cancelled/.test(text()), 'cancellation while writer held', 2500);
      assert.equal(guard.exitCode, null); assert.deepEqual(fs.readFileSync(tui.registryFile), before); const cancelMs = Date.now() - start; capture();
      await release(); terminal.write(`/plugins update ${tui.first.plugin_id}\r`); await wait(() => text().includes('Plugin candidate prepared:'), 'retry prepares candidate');
      checks.push({name: 'Actual ConPTY update cancellation while writer held, unchanged bytes and successful retry', cancelMs});
    } else {
      terminal.write('/plugins list\r'); await wait(() => text().includes(`revision ${revision + 1}`), 'restarted inventory');
    }
    const current = JSON.parse(fs.readFileSync(tui.registryFile)); assert.equal(current.revision, revision + 1);
    assert.equal(current.plugins[tui.first.plugin_id].current, tui.first.candidate.sha256); assert.equal(Object.keys(current.plugins[tui.first.plugin_id].versions).length, 2);
    capture(); terminal.write('/quit\r'); await wait(() => terminalExit !== undefined, 'normal terminal exit'); assert.equal(terminalExit.exitCode, 0);
    phases.push({surface: 'terminal', phase, pid: terminal.pid, exit: terminalExit}); replies.dispose(); display.dispose(); display = undefined; terminal = undefined;
  }
  for (const row of identities) assert.equal(hash(row.file), row.sha256, row.file); assert.equal(hash(executable), kernelHash);
  report = {passed: true, root, executable, executable_sha256: kernelHash, helper, helper_sha256: hash(helper), checks, phases, identities,
    scope: 'Actual Windows production Electron and ConPTY update stop/retry/restart; all nine kernel mutations tested separately via SDK. No new packaged build or other-platform claim.'};
} catch (error) {capture(); save(path.join(root, 'failure.json'), {error: error.stack, checks, phases}); throw error;}
finally {await release(); if (terminal && terminalExit === undefined) terminal.kill(); replies?.dispose(); display?.dispose(); if (bridge) {await bridge.request('shutdown'); await bridge.closed;}}
save(path.join(root, 'report.json'), report); console.log(JSON.stringify({passed: true, report: path.join(root, 'report.json')}));
// Match the existing verified Windows ConPTY driver shutdown contract.
if (process.platform === 'win32') process.exit(0);
