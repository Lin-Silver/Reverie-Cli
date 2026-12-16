import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
assert(exeArgument && outputArgument, 'Usage: rust-plugin-cancellation-smoke.mjs <release-exe> <output>');
const executable = fs.realpathSync(exeArgument), output = path.resolve(outputArgument);
assert(!path.relative(fs.realpathSync('.'), output).startsWith('..'));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const executableHash = hash(executable), checks = [], failures = [], processes = [], bridges = new Set(), guards = new Set();
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
const identities = ['1.txt', '2.txt', 'ReverieCli-rs/crates/core/src/plugins/store.rs',
  'ReverieCli-rs/crates/core/src/plugins/sources.rs', 'ReverieCli-rs/crates/core/src/host/extensions.rs']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file)).map(file => ({file, sha256: hash(file)}));
const source = path.join(root, 'lock-holder.rs'), helper = path.join(root, 'lock-holder.exe');
fs.writeFileSync(source, `use std::{fs, io::{self, Write}};
fn main() {
 let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(std::env::args().nth(1).unwrap()).unwrap();
 file.try_lock().unwrap(); println!("HELD"); io::stdout().flush().unwrap();
 let mut line=String::new(); io::stdin().read_line(&mut line).unwrap(); drop(file);
}
`);
const compile = spawnSync('rustc', ['--edition=2024', source, '-o', helper], {encoding: 'utf8', windowsHide: true});
fs.writeFileSync(path.join(root, 'helper-build.log'), compile.stdout + compile.stderr);
assert.equal(compile.status, 0, compile.stderr);

async function hold(file) {
  const child = spawn(helper, [file], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
  guards.add(child); let stderr = '';
  child.stderr.on('data', bytes => {stderr += bytes;});
  const closed = new Promise(resolve => child.once('exit', code => {guards.delete(child); resolve({code, stderr});}));
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('Native activation guard timeout')), 10000);
    const lines = createInterface({input: child.stdout});
    lines.once('line', line => {clearTimeout(timer); line === 'HELD' ? resolve() : reject(Error(line));});
    child.once('error', error => {clearTimeout(timer); reject(error);});
    child.once('exit', code => {clearTimeout(timer); reject(Error(`Guard exited ${code}: ${stderr}`));});
  });
  return async () => {child.stdin.end('release\n'); const exit = await closed; assert.equal(exit.code, 0); assert.equal(exit.stderr, '');};
}
async function request(bridge, action, payload = {}, type = 'plugin.updated') {
  const reply = await bridge.request(action, payload, 30000);
  assert.equal(reply.type, type, JSON.stringify(reply)); return reply;
}
async function close(bridge, directory, name = 'sdk.json') {
  await request(bridge, 'shutdown', {}, 'shutdown'); const exit = await bridge.closed; bridges.delete(bridge);
  processes.push({pid: bridge.child.pid, exit}); save(path.join(directory, name), {pid: bridge.child.pid, exit, events: bridge.events});
  assert.equal(exit.code, 0, exit.stderr); assert.equal(exit.stderr, '');
}
function version(sourceRoot, n) {
  fs.writeFileSync(path.join(sourceRoot, 'plugin.json'), JSON.stringify({name: 'cancellation-fixture', version: `${n}.0.0`, license: 'MIT', skills: './skills', permissions: ['files.read']}));
  fs.writeFileSync(path.join(sourceRoot, 'skills/sample/SKILL.md'), `---\nname: cancellation-sample\ndescription: Cancellation fixture\n---\nORIGINAL_${n}_中文😀\n`);
}
function snapshot(store) {
  const base = path.join(store, 'versions');
  return fs.readdirSync(base, {recursive: true, withFileTypes: true}).filter(entry => entry.isFile()).map(entry => {
    const file = path.join(entry.parentPath ?? entry.path, entry.name); return [path.relative(base, file), hash(file)];
  }).sort((a, b) => a[0].localeCompare(b[0]));
}
async function fixture(name) {
  const directory = path.join(root, name), project = path.join(directory, 'work'), app = path.join(directory, 'app'), sourceRoot = path.join(directory, 'source');
  for (const dir of [project, path.join(app, '.reverie'), path.join(sourceRoot, 'skills/sample')]) fs.mkdirSync(dir, {recursive: true});
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({auto_index: false, models: []}));
  fs.copyFileSync('LICENSE', path.join(sourceRoot, 'LICENSE'));
  const bridge = startBridge(executable, project, app); bridges.add(bridge); await bridge.ready;
  let id, current, candidate;
  for (const n of [1, 2, 3]) {
    version(sourceRoot, n);
    candidate = await request(bridge, 'preparePlugin', {source: {kind: 'directory', location: sourceRoot}, plugin_id: id}, 'plugin.prepared');
    id = candidate.plugin_id;
    if (n < 3) {await request(bridge, 'activatePlugin', {plugin_id: id, candidate_sha256: candidate.candidate.sha256, approved_sha256: candidate.candidate.sha256}); current = candidate;}
  }
  await request(bridge, 'setPluginTrust', {pluginId: id, trusted: true, candidate_sha256: current.candidate.sha256, approval_profile_sha256: current.candidate.approval_profile_sha256});
  await request(bridge, 'setPluginEnabled', {pluginId: id, enabled: true});
  version(sourceRoot, 4);
  const store = path.join(app, '.reverie/extensions/installations'), registry = path.join(store, 'active.json');
  return {directory, project, app, sourceRoot, bridge, store, registry, id, current, candidate};
}
const actions = ['preparePlugin', 'updatePlugin', 'activatePlugin', 'setPluginEnabled', 'setPluginTrust', 'setPluginHooks', 'setPluginAutoUpdate', 'rollbackPlugin', 'removePlugin'];
try {
  for (const action of actions) {
    const f = await fixture(action), before = fs.readFileSync(f.registry), files = snapshot(f.store);
    const revision = JSON.parse(before).revision, operation = `cancel-${action}`;
    const payload = {operation_id: operation, expected_revision: revision};
    if (action === 'preparePlugin') Object.assign(payload, {plugin_id: f.id, source: {kind: 'directory', location: f.sourceRoot}});
    else if (action === 'activatePlugin') Object.assign(payload, {plugin_id: f.id, candidate_sha256: f.candidate.candidate.sha256, approved_sha256: f.candidate.candidate.sha256});
    else Object.assign(payload, {pluginId: f.id, approval_profile_sha256: f.current.candidate.approval_profile_sha256,
      enabled: false, trusted: false, hooks_enabled: true, auto_update: false, confirmed: true});
    const release = await hold(path.join(f.store, 'activation.lock'));
    let finished = false;
    const pending = f.bridge.request(action, payload, 30000).then(reply => {finished = true; return reply;});
    const deadline = Date.now() + 10000;
    while (!f.bridge.events.some(item => item.event?.type === 'extension.progress' && item.event.operation_id === operation && item.event.phase === 'started')) {
      assert(Date.now() < deadline, `${action}: no started event`); await delay(10);
    }
    await delay(100); assert.equal(finished, false, `${action}: writer lock did not block the real operation`);
    const stopped = await request(f.bridge, 'stopPluginOperation', {operation_id: operation}, 'plugin.control');
    assert.equal(stopped.cancelled, true);
    await Promise.race([pending, delay(1500)]);
    const finishedWhileLocked = finished;
    assert.deepEqual(fs.readFileSync(f.registry), before);
    await release();
    const reply = await pending, unchanged = fs.readFileSync(f.registry).equals(before), filesUnchanged = JSON.stringify(snapshot(f.store)) === JSON.stringify(files);
    const cancelledEvent = f.bridge.events.some(item => item.event?.type === 'extension.progress' && item.event.operation_id === operation && item.event.phase === 'cancelled');
    save(path.join(f.directory, 'result.json'), {action, finishedWhileLocked, unchanged, filesUnchanged, stopped, reply, cancelledEvent,
      before: JSON.parse(before), after: JSON.parse(fs.readFileSync(f.registry, 'utf8'))});
    const passed = finishedWhileLocked && unchanged && filesUnchanged && reply.type === 'error' && /cancel/i.test(reply.error) && cancelledEvent;
    (passed ? checks : failures).push({action, finishedWhileLocked, unchanged, filesUnchanged, replyType: reply.type, cancelledEvent});
    if (passed) {
      const retry = await request(f.bridge, action, payload, ['preparePlugin', 'updatePlugin'].includes(action) ? 'plugin.prepared' : 'plugin.updated');
      assert.equal(JSON.parse(fs.readFileSync(f.registry)).revision, revision + 1, `${action}: retry revision`);
      const lateStop = await request(f.bridge, 'stopPluginOperation', {operation_id: operation}, 'plugin.control');
      assert.equal(lateStop.cancelled, false, `${action}: completed operation reported cancelled`);
      const committed = fs.readFileSync(f.registry), committedFiles = snapshot(f.store);
      await close(f.bridge, f.directory);
      const restart = startBridge(executable, f.project, f.app); bridges.add(restart); await restart.ready;
      const state = await request(restart, 'listPlugins', {}, 'plugins');
      assert.equal(state.plugins.revision, revision + 1);
      assert.deepEqual(fs.readFileSync(f.registry), committed);
      assert.deepEqual(snapshot(f.store), committedFiles);
      await close(restart, f.directory, 'restart-sdk.json');
      save(path.join(f.directory, 'retry.json'), {action, retry, lateStop, revision: revision + 1, registry_sha256: hash(f.registry), files: committedFiles});
      checks.push({action: `${action}:retry-and-restart`, passed: true});
    } else await close(f.bridge, f.directory);
  }
  if (!failures.length) {
    const f = await fixture('revision-race'), second = startBridge(executable, f.project, f.app);
    bridges.add(second); await second.ready;
    const before = fs.readFileSync(f.registry), revision = JSON.parse(before).revision;
    const release = await hold(path.join(f.store, 'activation.lock'));
    const clients = [f.bridge, second];
    const requests = clients.map((bridge, index) => bridge.request('setPluginEnabled', {
      pluginId: f.id, enabled: false, operation_id: `revision-race-${index}`, expected_revision: revision,
    }, 30000));
    const deadline = Date.now() + 10000;
    while (!clients.every((bridge, index) => bridge.events.some(item => item.event?.type === 'extension.progress'
      && item.event.operation_id === `revision-race-${index}` && item.event.phase === 'started'))) {
      assert(Date.now() < deadline, 'Concurrent SDK operations did not start'); await delay(10);
    }
    assert.deepEqual(fs.readFileSync(f.registry), before);
    await release();
    const replies = await Promise.all(requests);
    assert.equal(replies.filter(reply => reply.type === 'plugin.updated').length, 1);
    assert.equal(replies.filter(reply => reply.type === 'error' && /activation changed/.test(reply.error)).length, 1);
    assert.equal(JSON.parse(fs.readFileSync(f.registry)).revision, revision + 1);
    const committed = fs.readFileSync(f.registry);
    await close(second, f.directory, 'second-sdk.json'); await close(f.bridge, f.directory);
    const restart = startBridge(executable, f.project, f.app); bridges.add(restart); await restart.ready;
    await request(restart, 'listPlugins', {}, 'plugins');
    assert.deepEqual(fs.readFileSync(f.registry), committed);
    await close(restart, f.directory, 'restart-sdk.json');
    save(path.join(f.directory, 'result.json'), {replies, before: JSON.parse(before), after: JSON.parse(committed)});
    checks.push({action: 'two-sdk-same-revision-single-commit', passed: true});
  }
  for (const item of identities) assert.equal(hash(item.file), item.sha256, item.file);
  assert.equal(hash(executable), executableHash);
  save(path.join(root, failures.length ? 'failure.json' : 'report.json'), {passed: failures.length === 0, root, executable, executable_sha256: executableHash,
    identities, checks, failures, processes, scope: 'Real SDK cancellation before registry commit with an independent native writer lock; isolated local packages only.'});
  console.log(JSON.stringify({passed: failures.length === 0, root, checks, failures}));
  if (failures.length) process.exitCode = 1;
} catch (error) {
  save(path.join(root, 'harness-error.json'), {error: error.stack, checks, failures, events: [...bridges].map(bridge => bridge.events)}); console.error(error); process.exitCode = 1;
} finally {
  for (const child of guards) child.stdin.end('release\n');
  for (const bridge of bridges) {try {await bridge.request('shutdown'); await bridge.closed;} catch {bridge.child.kill();}}
}
