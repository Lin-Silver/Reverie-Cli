import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exe, destination] = process.argv.slice(2);
assert(exe && destination, 'Usage: rust-plugin-commit-cancellation-smoke.mjs <exe> <output>');
assert.equal(process.platform, 'win32');
const executable = fs.realpathSync(exe), output = path.resolve(destination);
assert(!path.relative(fs.realpathSync('.'), output).startsWith('..'));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const executableHash = hash(executable), checks = [], failures = [], processes = [];
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
const helper = path.join(root, 'replacement-reader.exe'), source = path.join(root, 'replacement-reader.rs');
fs.writeFileSync(source, `use std::{fs, io::{self, Write}, os::windows::fs::OpenOptionsExt};
fn main() {
 let file=fs::OpenOptions::new().read(true).share_mode(3).open(std::env::args().nth(1).unwrap()).unwrap();
 println!("HELD"); io::stdout().flush().unwrap(); let mut line=String::new(); io::stdin().read_line(&mut line).unwrap(); drop(file);
}\n`);
const compile = spawnSync('rustc', ['--edition=2024', source, '-o', helper], {encoding: 'utf8', windowsHide: true});
fs.writeFileSync(path.join(root, 'helper-build.log'), compile.stdout + compile.stderr); assert.equal(compile.status, 0, compile.stderr);
let bridge, guard, guardClosed;
async function hold(file) {
  guard = spawn(helper, [file], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
  const child = guard; let stderr = ''; child.stderr.on('data', bytes => {stderr += bytes;});
  guardClosed = new Promise(resolve => child.once('exit', code => resolve({pid: child.pid, code, stderr})));
  await new Promise((resolve, reject) => {
    const lines = createInterface({input: child.stdout}); lines.once('line', line => line === 'HELD' ? resolve() : reject(Error(line))); child.once('error', reject);
  });
}
async function release() {
  if (!guard) return;
  guard.stdin.end('release\n'); const exit = await guardClosed; guard = undefined;
  processes.push({kind: 'replacement-reader', ...exit}); assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
}
async function close(directory, name) {
  await bridge.request('shutdown'); const exit = await bridge.closed;
  save(path.join(directory, name), {pid: bridge.child.pid, exit, events: bridge.events});
  processes.push({kind: 'sdk', pid: bridge.child.pid, ...exit}); bridge = undefined;
  assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
}
function files(store) {
  return fs.readdirSync(path.join(store, 'versions'), {recursive: true, withFileTypes: true})
    .filter(row => row.isFile()).map(row => {const file = path.join(row.parentPath ?? row.path, row.name); return [path.relative(store, file), hash(file)];})
    .sort((a, b) => a[0].localeCompare(b[0]));
}
try {
  for (const action of ['setPluginEnabled', 'updatePlugin']) {
    const directory = path.join(root, action), project = path.join(directory, 'work'), app = path.join(directory, 'app'), source = path.join(directory, 'source');
    for (const dir of [project, path.join(app, '.reverie'), path.join(source, 'skills/sample')]) fs.mkdirSync(dir, {recursive: true});
    fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({auto_index: false, models: []}));
    fs.copyFileSync('LICENSE', path.join(source, 'LICENSE'));
    const version = n => {
      fs.writeFileSync(path.join(source, 'plugin.json'), JSON.stringify({name: 'commit-cancel', version: `${n}.0.0`, license: 'MIT', skills: './skills'}));
      fs.writeFileSync(path.join(source, 'skills/sample/SKILL.md'), `---\nname: commit-cancel\ndescription: Fixture\n---\n${n} 中文😀\n`);
    };
    version(1); bridge = startBridge(executable, project, app); await bridge.ready;
    const first = await bridge.request('preparePlugin', {source: {kind: 'directory', location: source}}); assert.equal(first.type, 'plugin.prepared');
    assert.equal((await bridge.request('activatePlugin', {plugin_id: first.plugin_id, candidate_sha256: first.candidate.sha256, approved_sha256: first.candidate.sha256})).type, 'plugin.updated');
    version(2);
    const store = path.join(app, '.reverie/extensions/installations'), registry = path.join(store, 'active.json');
    const before = fs.readFileSync(registry), beforeFiles = files(store), revision = JSON.parse(before).revision;
    await hold(registry);
    const operation = `commit-${action}`, payload = {pluginId: first.plugin_id, enabled: false, operation_id: operation, expected_revision: revision};
    let finished = false;
    const pending = bridge.request(action, payload, 10000).then(reply => {finished = true; return reply;});
    const deadline = Date.now() + 5000;
    while (!fs.readdirSync(store).some(name => name.startsWith('.tmp'))) {assert(Date.now() < deadline, 'Atomic replacement did not start'); await delay(1);}
    await delay(30); assert.equal(finished, false, 'Replacement was not blocked'); assert.deepEqual(fs.readFileSync(registry), before);
    const stopped = await bridge.request('stopPluginOperation', {operation_id: operation}); assert.equal(stopped.cancelled, true);
    await release(); const reply = await pending;
    const unchanged = fs.readFileSync(registry).equals(before), filesUnchanged = JSON.stringify(files(store)) === JSON.stringify(beforeFiles);
    const cancelledEvent = bridge.events.some(row => row.event?.type === 'extension.progress' && row.event.operation_id === operation && row.event.phase === 'cancelled');
    const passed = unchanged && filesUnchanged && reply.type === 'error' && /cancel/i.test(reply.error) && cancelledEvent;
    save(path.join(directory, 'result.json'), {action, passed, stopped, reply, unchanged, filesUnchanged, cancelledEvent, before: JSON.parse(before), after: JSON.parse(fs.readFileSync(registry))});
    (passed ? checks : failures).push({action, unchanged, filesUnchanged, replyType: reply.type, cancelledEvent});
    if (passed) {
      const retry = await bridge.request(action, payload); assert.equal(retry.type, action === 'updatePlugin' ? 'plugin.prepared' : 'plugin.updated');
      assert.equal(JSON.parse(fs.readFileSync(registry)).revision, revision + 1);
      assert.equal((await bridge.request('stopPluginOperation', {operation_id: operation})).cancelled, false);
      const committed = fs.readFileSync(registry), committedFiles = files(store);
      await close(directory, 'sdk.json'); bridge = startBridge(executable, project, app); await bridge.ready;
      assert.equal((await bridge.request('listPlugins')).plugins.revision, revision + 1);
      assert.deepEqual(fs.readFileSync(registry), committed); assert.deepEqual(files(store), committedFiles);
      checks.push({action: `${action}:retry-and-restart`, passed: true});
      await close(directory, 'restart-sdk.json');
    } else await close(directory, 'sdk.json');
  }
  assert.equal(hash(executable), executableHash);
  save(path.join(root, failures.length ? 'failure.json' : 'report.json'), {passed: !failures.length, root, executable, executable_sha256: executableHash, checks, failures, processes});
  console.log(JSON.stringify({root, checks, failures})); if (failures.length) process.exitCode = 1;
} catch (error) {save(path.join(root, 'harness-error.json'), {error: error.stack, checks, failures, events: bridge?.events}); throw error;}
finally {await release(); if (bridge) {await bridge.request('shutdown'); await bridge.closed;}}
