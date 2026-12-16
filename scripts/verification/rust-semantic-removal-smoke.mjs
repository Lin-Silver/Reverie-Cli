import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument) throw Error('Usage: rust-semantic-removal-smoke.mjs <actual-executable> [output]');
if (process.platform !== 'win32') throw Error('This probe includes Windows file-sharing fault injection.');
const executable = path.resolve(exeArgument);
const output = path.resolve(outputArgument || '.runtime/rust-3.0/semantic-removal-smoke');
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const checks = [], bridges = new Set(), guards = new Set(), cases = [], recovery = [];
const scope = 'Actual SDK processes, native OS leases and Windows pre/post-commit filesystem failures, restart visibility and explicit cleanup retry with tiny manifest fixtures. No ONNX health, model inference, external provider, packaged GUI or cross-platform acceptance.';
const helperSource = path.join(root, 'lease-probe.rs');
const helper = path.join(root, 'lease-probe.exe');
fs.writeFileSync(helperSource, `use std::{fs, io::{self, Write}, os::windows::fs::OpenOptionsExt};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let mode = args[1].as_str();
    if mode.starts_with("after-rename") {
        println!("READY"); io::stdout().flush().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            for entry in fs::read_dir(&args[2]).unwrap() {
                let entry = entry.unwrap();
                if entry.file_name().to_string_lossy().starts_with("removing-") {
                    let target = if mode == "after-rename-record" { std::path::PathBuf::from(&args[3]) } else { entry.path().join("embedding/model.onnx") };
                    if let Ok(file) = fs::OpenOptions::new().read(true).share_mode(3).open(&target) {
                        println!("HELD {}", target.display()); io::stdout().flush().unwrap();
                        let mut line = String::new(); io::stdin().read_line(&mut line).unwrap();
                        drop(file); return;
                    }
                }
            }
            assert!(std::time::Instant::now() < deadline, "No renamed fixture observed");
            std::thread::yield_now();
        }
    }
    let mut options = fs::OpenOptions::new();
    options.read(true).write(mode != "record").create(mode == "writer").truncate(false);
    if mode == "record" { options.share_mode(1); }
    if mode == "directory" { options.write(false).custom_flags(0x02000000).share_mode(3); }
    let file = options.open(&args[2]).unwrap();
    if mode == "probe" {
        match file.try_lock() {
            Ok(()) => println!("LOCKED"),
            Err(fs::TryLockError::WouldBlock) => println!("BUSY"),
            Err(error) => panic!("{error}"),
        }
        return;
    }
    if mode == "writer" { file.try_lock().unwrap(); }
    println!("READY"); io::stdout().flush().unwrap();
    let mut line = String::new(); io::stdin().read_line(&mut line).unwrap();
}
`);
const compile = spawnSync('rustc', ['--edition=2024', helperSource, '-o', helper], {encoding: 'utf8', windowsHide: true});
fs.writeFileSync(path.join(root, 'helper-build.log'), compile.stdout + compile.stderr);
assert.equal(compile.status, 0, compile.stderr);

function probe(file) {
  const result = spawnSync(helper, ['probe', file], {encoding: 'utf8', windowsHide: true});
  assert.equal(result.status, 0, result.stderr);
  return result.stdout.trim();
}
async function guard(mode, file, record = '') {
  const child = spawn(helper, [mode, file, record], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
  guards.add(child);
  let stderr = '';
  child.stderr.on('data', bytes => { stderr += bytes; });
  child.closed = new Promise(resolve => child.once('exit', code => { guards.delete(child); resolve(code); }));
  const observed = [];
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('Native lease guard startup timed out.')), 10000);
    const lines = createInterface({input: child.stdout});
    lines.on('line', line => observed.push(line));
    lines.once('line', line => { clearTimeout(timer); line === 'READY' ? resolve() : reject(Error(line)); });
    child.once('error', error => { clearTimeout(timer); reject(error); });
    child.once('exit', code => { clearTimeout(timer); reject(Error(`Guard exited ${code}: ${stderr}`)); });
  });
  const release = async () => { child.stdin.end('release\n'); assert.equal(await child.closed, 0); };
  release.observed = observed;
  return release;
}
function fixture(name) {
  const base = path.join(root, name), project = path.join(base, 'workspace'), app = path.join(base, 'application');
  fs.mkdirSync(project, {recursive: true});
  fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
  fs.writeFileSync(path.join(project, 'source.md'), '# Semantic lifecycle lease\nPreserve the selected resource lease when removal fails.\n');
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({models: [], auto_index: false}));
  const files = {};
  for (const role of ['embedding', 'reranker']) for (const file of ['model.onnx', 'tokenizer.json', 'config.json', 'special_tokens_map.json', 'tokenizer_config.json']) files[`${role}/${file}`] = {bytes: 1, sha256: hash('x')};
  for (const file of ['runtime/library', 'LICENSE']) files[file] = {bytes: 1, sha256: hash('x')};
  const model = (role, id, revision) => ({id, revision, onnx: `${role}/model.onnx`, tokenizer_directory: role, max_length: 512, precision: 'fp32'});
  const manifest = {schema: 'reverie.semantic-resource.v1', version: 'lease-fixture', platform: 'windows', architecture: 'x86_64', dimensions: 384,
    runtime: {version: '1.31.0', api_version: 24, library: 'runtime/library'},
    embedding: model('embedding', 'intfloat/multilingual-e5-small', '614241f622f53c4eeff9890bdc4f31cfecc418b3'),
    reranker: model('reranker', 'BAAI/bge-reranker-base', '2cfc18c9415c912f9d8155881c133215df768a70'), files, licenses: ['LICENSE'], provenance: {scope}};
  const bytes = JSON.stringify(manifest), digest = hash(bytes), store = path.join(app, '.reverie/resources/semantic'), target = path.join(store, 'versions', digest);
  fs.mkdirSync(target, {recursive: true});
  fs.writeFileSync(path.join(target, 'manifest.json'), bytes);
  for (const file of Object.keys(files)) { fs.mkdirSync(path.dirname(path.join(target, file)), {recursive: true}); fs.writeFileSync(path.join(target, file), 'x'); }
  const activation = path.join(store, 'active.json');
  fs.writeFileSync(activation, JSON.stringify({schema: 'reverie.semantic-activation.v1', revision: 0, current: {manifest_sha256: digest, version: manifest.version, device: 'cpu', threads: 6}, previous: null, pending_removal: []}));
  const value = {name, base, project, app, target, activation, digest, lease: path.join(store, 'leases', `${digest}.lock`), store, before: fs.readFileSync(activation)};
  cases.push({name, project, app, digest});
  return value;
}
async function request(bridge, action, payload = {}, type = 'context.resources') {
  const reply = await bridge.request(action, payload, 30000);
  assert.equal(reply.type, type, JSON.stringify(reply));
  return reply;
}
async function open(value, index = false) {
  const bridge = startBridge(executable, value.project, value.app);
  bridges.add(bridge);
  await bridge.ready;
  if (index) await request(bridge, 'indexWorkspace', {}, 'workspace.indexed');
  const query = await request(bridge, 'queryContext', {query: 'Semantic lifecycle lease', strategy: 'auto'}, 'context.results');
  assert(query.results.length > 0);
  assert.equal(probe(value.lease), 'BUSY', 'The SDK must capture a real shared lease before the fault.');
  return bridge;
}
async function close(bridge) {
  await request(bridge, 'shutdown', {}, 'shutdown');
  const exit = await bridge.closed;
  fs.writeFileSync(path.join(root, `sdk-${bridge.child.pid}.json`), JSON.stringify({events: bridge.events, exit}, null, 2) + '\n');
  assert.equal(exit.code, 0);
  bridges.delete(bridge);
}
function preserved(value) {
  assert.deepEqual(fs.readFileSync(value.activation), value.before);
  assert(fs.existsSync(value.target));
  assert.equal(probe(value.lease), 'BUSY', 'The original SDK must still own its resource lease after rejection.');
}
async function remove(bridge, value) {
  const result = await request(bridge, 'removeSemanticResources', {manifestSha256: value.digest, expectedRevision: 0, confirmed: true});
  assert.equal(result.removed, true);
  assert(!fs.existsSync(value.target));
  const record = JSON.parse(fs.readFileSync(value.activation));
  assert.equal(record.revision, 1);
  assert.equal(record.current, null);
}
function disk(value) {
  const versions = path.join(value.store, 'versions');
  return {registry: JSON.parse(fs.readFileSync(value.activation)), registry_bytes_base64: fs.readFileSync(value.activation).toString('base64'),
    directories: fs.readdirSync(versions).map(name => ({name, files: fs.readdirSync(path.join(versions, name), {recursive: true, withFileTypes: true}).filter(item => item.isFile()).map(item => {
      const file = path.join(item.parentPath ?? item.path, item.name);
      return {path: path.relative(path.join(versions, name), file), bytes: fs.statSync(file).size, sha256: hash(fs.readFileSync(file))};
    })}))};
}
async function recover(kind, mode) {
  const value = fixture(kind), bridge = await open(value, true);
  for (let index = 0; index < 384; index++) fs.writeFileSync(path.join(value.target, `scan-window-${String(index).padStart(3, '0')}`), 'x');
  const release = await guard(mode, mode === 'directory' ? value.target : path.join(value.store, 'versions'), value.activation);
  const observation = {kind, digest: value.digest, before: disk(value)};
  recovery.push(observation);
  try { observation.failure = await bridge.request('removeSemanticResources', {manifestSha256: value.digest, expectedRevision: 0, confirmed: true}, 30000); }
  finally { await release(); }
  observation.guard = release.observed;
  observation.after_failure = disk(value);
  fs.writeFileSync(path.join(root, `${kind}.json`), JSON.stringify(observation, null, 2) + '\n');
  assert.equal(observation.failure.type, 'error', JSON.stringify(observation.failure));
  assert.match(observation.failure.error, /cleanup is pending/);
  if (mode !== 'directory') assert(release.observed.some(line => line.startsWith('HELD ')), 'The native helper must prove it acquired the after-rename handle.');
  const record = observation.after_failure.registry;
  assert.equal(record.revision, 1); assert.equal(record.current, null);
  const pending = record.pending_cleanup[value.digest]; assert(pending);
  if (mode === 'directory') assert(fs.existsSync(value.target));
  else assert(!fs.existsSync(value.target));
  const trash = path.join(value.store, 'versions', pending.directory);
  if (mode === 'after-rename') {
    assert(fs.existsSync(trash));
    // The interrupted recursive delete may leave or remove the manifest first.
    // This fixture explicitly covers retry with no manifest in either case.
    const manifest = path.join(trash, 'manifest.json');
    if (fs.existsSync(manifest)) fs.unlinkSync(manifest);
    observation.manifest_missing_injected = true;
  }
  if (mode === 'after-rename-record') assert(!fs.existsSync(trash), 'Filesystem deletion must succeed before injecting the final record-write failure.');
  await close(bridge);
  const beforeRestart = disk(value);
  const restarted = startBridge(executable, value.project, value.app); bridges.add(restarted); await restarted.ready;
  observation.restart_inventory = await request(restarted, 'getSemanticResources');
  assert.deepEqual(disk(value), beforeRestart, 'Startup and inventory must never delete or rewrite pending cleanup.');
  const inventory = observation.restart_inventory.semantic;
  assert.deepEqual(inventory.inventory_errors, []); assert.deepEqual(inventory.pending_restart, []);
  assert.equal(inventory.records.length, 1); assert.equal(inventory.records[0].manifest_sha256, value.digest);
  assert.equal(inventory.records[0].integrity, 'cleanup_pending'); assert.equal(inventory.records[0].removal_pending, true);
  observation.stale_retry = await request(restarted, 'removeSemanticResources', {manifestSha256: value.digest, expectedRevision: 0, confirmed: true}, 'error');
  assert.match(observation.stale_retry.error, /refresh/);
  observation.unconfirmed_retry = await request(restarted, 'removeSemanticResources', {manifestSha256: value.digest, expectedRevision: 1, confirmed: false}, 'error');
  assert.deepEqual(disk(value), beforeRestart);
  observation.select_pending = await request(restarted, 'selectSemanticResources', {manifestSha256: value.digest, expectedRevision: 1, device: 'cpu', threads: 6}, 'error');
  assert.match(observation.select_pending.error, /pending cleanup/);
  observation.retry = await request(restarted, 'removeSemanticResources', {manifestSha256: value.digest, expectedRevision: 1, confirmed: true});
  assert.equal(observation.retry.removed, true);
  assert.equal(observation.retry.semantic.revision, 2); assert.deepEqual(observation.retry.semantic.records, []);
  observation.after_retry = disk(value);
  assert(!observation.after_retry.registry.pending_cleanup); assert.deepEqual(observation.after_retry.directories, []);
  await close(restarted);
  fs.writeFileSync(path.join(root, `${kind}.json`), JSON.stringify(observation, null, 2) + '\n');
  checks.push(`${kind}: committed deactivation stays traceable across restart with no automatic cleanup`, `${kind}: stale/unconfirmed/activation requests preserve files and explicit original-digest retry completes`);
}
try {
  const blocked = fixture('record-write-failure'), first = await open(blocked, true);
  const releaseRecord = await guard('record', blocked.activation);
  await request(first, 'removeSemanticResources', {manifestSha256: blocked.digest, expectedRevision: 0, confirmed: true}, 'error');
  await releaseRecord();
  preserved(blocked);
  checks.push('A denied Windows activation-record replacement preserves the selected SDK lease and bytes');
  await remove(first, blocked); await close(first);
  checks.push('Retry after the write fault removes the selected fixture and advances the registry once');

  const contested = fixture('competing-sdk-owner'), owner = await open(contested, true), other = await open(contested);
  const denied = await request(owner, 'removeSemanticResources', {manifestSha256: contested.digest, expectedRevision: 0, confirmed: true}, 'error');
  assert.match(denied.error, /Another process or task/);
  await close(other); preserved(contested);
  checks.push('A second SDK process blocks removal without dropping the original SDK lease');
  await remove(owner, contested); await close(owner);

  const cancelled = fixture('cancelled-registry-wait'), waiting = await open(cancelled, true);
  const releaseWriter = await guard('writer', path.join(cancelled.store, 'registry.lock'));
  const pending = waiting.request('removeSemanticResources', {manifestSha256: cancelled.digest, expectedRevision: 0, confirmed: true, operationId: 'cancel-while-waiting'}, 30000);
  const end = Date.now() + 10000;
  while (!waiting.events.some(item => item.event?.operation_id === 'cancel-while-waiting' && item.event.phase === 'working')) { assert(Date.now() < end, 'The SDK did not start removal.'); await delay(5); }
  await request(waiting, 'stopContextOperation', {operationId: 'cancel-while-waiting'}, 'context.control');
  const reply = await pending; assert.equal(reply.type, 'error'); assert.match(reply.error, /cancelled/);
  await releaseWriter(); preserved(cancelled);
  checks.push('Cancellation while awaiting the real registry lock preserves files, selection and shared lease');
  const inventory = await request(waiting, 'getSemanticResources'); assert.equal(inventory.semantic.operations.length, 0);
  await remove(waiting, cancelled); await close(waiting);
  checks.push('Cancelled SDK work leaves no queued operation and a later explicit removal succeeds');

  await recover('rename-failure-recovery', 'directory');
  await recover('partial-delete-recovery', 'after-rename');
  await recover('final-record-write-recovery', 'after-rename-record');

  const report = {schema: 'reverie.semantic-removal-smoke.v1', passed: true, verified_at: new Date().toISOString(), executable_sha256: hash(fs.readFileSync(executable)), checks, cases, recovery, scope};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, error: error.stack, executable_sha256: hash(fs.readFileSync(executable)), checks, cases, recovery, scope}, null, 2) + '\n');
  throw error;
} finally {
  for (const child of guards) { child.stdin.end('release\n'); await child.closed; }
  for (const bridge of bridges) {
    bridge.child.stdin.end(); bridge.child.kill();
    const exit = await bridge.closed;
    fs.writeFileSync(path.join(root, `sdk-${bridge.child.pid}.json`), JSON.stringify({events: bridge.events, exit}, null, 2) + '\n');
  }
}
