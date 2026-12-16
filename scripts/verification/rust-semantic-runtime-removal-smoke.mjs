import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, bundleArgument, digest, outputArgument] = process.argv.slice(2);
if (!exeArgument || !bundleArgument || !digest || !outputArgument) {
  throw Error('Usage: rust-semantic-runtime-removal-smoke.mjs <release-exe> <real-bundle> <manifest-sha256> <output>');
}
assert.equal(process.platform, 'win32', 'This check exercises native Windows runtime mapping and delete sharing.');
const executable = path.resolve(exeArgument), bundle = fs.realpathSync(bundleArgument), output = path.resolve(outputArgument);
const workspace = fs.realpathSync('.');
assert(!path.relative(workspace, output).startsWith('..') && path.isAbsolute(output));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'w'), app = path.join(root, 'a');
const store = path.join(app, '.reverie/resources/semantic'), versions = path.join(store, 'versions');
const target = path.join(versions, digest), registryFile = path.join(store, 'active.json');
const checks = [], phases = [], sourceBefore = [], sourceAfter = [], bridges = new Set();
const scope = 'Actual Windows E5/BGE CPU inference and mapped ORT removal, restart without deletion, native file-sharing failure and explicit digest/revision retry. The managed fixture is seeded with same-volume hard links; installation, full fault/concurrency/quality matrices, GUI/TUI, installers and other platforms are not certified.';
const sourceFiles = ['ReverieCli-rs/crates/core/src/semantic_resources.rs', 'ReverieCli-rs/crates/context/src/inference.rs',
  'ReverieCli-rs/crates/context/src/resources.rs', 'scripts/verification/rust-bridge-client.mjs', '1.txt', '2.txt']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file));
let bridge, guard, server, phase = 'preflight', modelRequests = 0, sessionId;
const hashBytes = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
async function hashFile(file) {
  const hash = crypto.createHash('sha256');
  for await (const bytes of fs.createReadStream(file)) hash.update(bytes);
  return hash.digest('hex');
}
function save(name, value) { fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2) + '\n', {flag: 'wx'}); }
function registry() { return JSON.parse(fs.readFileSync(registryFile, 'utf8')); }
function canonical(file) { return fs.realpathSync(file).replace(/^\\\\\?\\/, '').toLowerCase(); }
async function request(action, payload = {}, type = 'context.resources') {
  const reply = await bridge.request(action, payload, 120000);
  assert.equal(reply.type, type, JSON.stringify(reply));
  return reply;
}
async function open() {
  bridge = startBridge(executable, project, app, {MODELSCOPE_API_KEY: '', MODELSCOPE_TOKEN: '', MODELSCOPE_ACCESS_TOKEN: ''});
  bridges.add(bridge);
  await bridge.ready;
}
async function close() {
  await request('shutdown', {}, 'shutdown');
  const exit = await bridge.closed;
  save(`${phase}-sdk.json`, {pid: bridge.child.pid, exit, events: bridge.events});
  assert.equal(exit.code, 0, exit.stderr);
  bridges.delete(bridge);
  phases.push({phase, pid: bridge.child.pid, exit});
  bridge = undefined;
}
async function preserveSource(manifest, destination) {
  for (const name of ['manifest.json', ...Object.keys(manifest.files)]) {
    const file = path.resolve(bundle, name);
    assert(!path.relative(bundle, file).startsWith('..'));
    const stat = fs.lstatSync(file);
    assert(stat.isFile() && !stat.isSymbolicLink());
    const sha256 = await hashFile(file);
    if (name !== 'manifest.json') {
      assert.equal(stat.size, manifest.files[name].bytes, name);
      assert.equal(sha256, manifest.files[name].sha256, name);
    } else assert.equal(sha256, digest);
    destination.push({name, bytes: stat.size, sha256, links: stat.nlink});
  }
}
async function holdFile(file) {
  const source = path.join(root, 'file-guard.rs'), helper = path.join(root, 'file-guard.exe');
  fs.writeFileSync(source, `use std::{fs, io::{self, Write}, os::windows::fs::OpenOptionsExt};
fn main() {
    let file = fs::OpenOptions::new().read(true).share_mode(1).open(std::env::args().nth(1).unwrap()).unwrap();
    println!("READY"); io::stdout().flush().unwrap();
    let mut line = String::new(); io::stdin().read_line(&mut line).unwrap();
    drop(file);
}
`);
  const compile = spawnSync('rustc', ['--edition=2024', source, '-o', helper], {encoding: 'utf8', windowsHide: true, timeout: 60000});
  save('guard-build.json', {status: compile.status, error: String(compile.error || ''), stdout: compile.stdout, stderr: compile.stderr});
  assert.ifError(compile.error);
  assert.equal(compile.status, 0, compile.stderr);
  guard = spawn(helper, [file], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
  let stderr = '';
  guard.stderr.on('data', bytes => { stderr += bytes; });
  guard.closed = new Promise(resolve => guard.once('exit', (code, signal) => resolve({code, signal, stderr})));
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('Native file guard readiness timeout.')), 10000);
    const lines = createInterface({input: guard.stdout});
    lines.once('line', line => {clearTimeout(timer); line === 'READY' ? resolve() : reject(Error(line));});
    guard.once('error', error => {clearTimeout(timer); reject(error);});
    guard.once('exit', code => {clearTimeout(timer); reject(Error(`Guard exited ${code}: ${stderr}`));});
  });
}
async function releaseGuard() {
  guard.stdin.end('release\n');
  const exit = await guard.closed;
  save('guard-exit.json', {pid: guard.pid, exit});
  assert.equal(exit.code, 0, exit.stderr);
  guard = undefined;
}

try {
  const manifest = JSON.parse(fs.readFileSync(path.join(bundle, 'manifest.json'), 'utf8'));
  assert.equal(manifest.platform, 'windows');
  assert.equal(manifest.architecture, 'x86_64');
  const executableHash = await hashFile(executable);
  const productBefore = await Promise.all(sourceFiles.map(async file => ({file, sha256: await hashFile(file)})));
  await preserveSource(manifest, sourceBefore);
  save('preflight.json', {executable, executable_sha256: executableHash, bundle, digest, source: sourceBefore, product: productBefore});
  fs.mkdirSync(project, {recursive: true});
  fs.mkdirSync(target, {recursive: true});
  for (const {name} of sourceBefore) {
    const file = path.join(target, name), original = path.join(bundle, name);
    fs.mkdirSync(path.dirname(file), {recursive: true});
    fs.linkSync(original, file);
    const from = fs.statSync(original, {bigint: true}), to = fs.statSync(file, {bigint: true});
    assert.equal(to.dev, from.dev); assert.equal(to.ino, from.ino); assert(to.nlink >= 2n);
  }
  fs.writeFileSync(path.join(project, 'saving.md'), '# 恢复冒险进度\n退出之前把玩家进度和背包写入本地文件。下次启动读取文件，恢复上次的状态。\n');
  fs.writeFileSync(path.join(project, 'menu.md'), '# 界面外观\n菜单背景使用蓝色渐变，按钮文字为白色。\n');
  server = http.createServer((incoming, response) => {modelRequests++; incoming.resume(); response.writeHead(500); response.end('Unexpected model request');});
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
    active_model_source: 'standard', active_model_index: 0,
    models: [{model: 'no-model-requests', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'fixture-only'}]}));
  fs.writeFileSync(registryFile, JSON.stringify({schema: 'reverie.semantic-activation.v1', revision: 7,
    current: {manifest_sha256: digest, version: manifest.version, device: 'cpu', threads: 6}, previous: null, pending_removal: []}));
  checks.push('Verify every original asset and seed only new same-volume hard links with matching native file identities');

  phase = 'mapped';
  await open();
  sessionId = (await request('createSession', {name: 'Native runtime removal'}, 'session.created')).session.id;
  await request('indexSemanticWorkspace', {}, 'context.semantic-indexed');
  const query = await request('queryContext', {query: 'How can I restore player progress after closing the game?', strategy: 'hybrid'}, 'context.results');
  assert.equal(query.results[0].file_path, 'saving.md');
  assert.equal(query.retrieval.manifest_sha256, digest);
  assert(query.results[0].sources.includes('semantic'));
  const loaded = await request('getSemanticResources');
  assert.equal(loaded.semantic.models.embedding_loaded, true);
  assert.equal(loaded.semantic.models.reranker_loaded, true);
  assert.equal(loaded.semantic.models.effective_device, 'cpu');
  const modules = spawnSync('powershell.exe', ['-NoProfile', '-Command', `(Get-Process -Id ${bridge.child.pid}).Modules | Where-Object ModuleName -eq 'onnxruntime.dll' | Select-Object -ExpandProperty FileName | ConvertTo-Json -Compress`], {encoding: 'utf8', windowsHide: true, timeout: 15000});
  assert.ifError(modules.error); assert.equal(modules.status, 0, modules.stderr);
  const mapped = JSON.parse(modules.stdout);
  assert.equal(canonical(mapped), canonical(path.join(target, manifest.runtime.library)));
  save('inference-and-mapping.json', {query, loaded, mapped, modules_stderr: modules.stderr});
  checks.push('Perform actual E5 embedding, hybrid retrieval and BGE reranking; observe this SDK mapping the fixture ORT DLL');
  const unloaded = await request('unloadSemanticModels');
  assert.equal(unloaded.semantic.models.embedding_loaded, false);
  assert.equal(unloaded.semantic.models.reranker_loaded, false);
  const pending = await request('removeSemanticResources', {manifestSha256: digest, expectedRevision: 7, confirmed: true});
  assert.equal(pending.removed, false); assert.equal(pending.pending_restart, true);
  assert.equal(registry().revision, 8); assert.equal(registry().current, null);
  assert.deepEqual(registry().pending_removal, [digest]);
  assert.deepEqual(registry().pending_cleanup ?? {}, {});
  assert(fs.existsSync(path.join(target, manifest.runtime.library)));
  save('mapped-registry.json', registry());
  const pendingBytes = fs.readFileSync(registryFile);
  const basic = await request('queryContext', {query: '恢复', strategy: 'basic'}, 'context.results');
  assert(basic.results.length > 0); assert.equal(basic.retrieval.strategy, 'basic');
  await close();
  checks.push('Unload model sessions but retain mapped ORT until restart; accepted removal deactivates once and basic retrieval remains usable');

  phase = 'restart-fault';
  await open();
  const restored = await request('getSemanticResources');
  assert.deepEqual(fs.readFileSync(registryFile), pendingBytes);
  assert.equal(restored.semantic.active, null);
  assert.deepEqual(restored.semantic.pending_restart, [digest]);
  assert.equal(restored.semantic.models.embedding_loaded, false);
  assert(fs.existsSync(path.join(target, manifest.runtime.library)));
  await holdFile(path.join(target, manifest.runtime.library));
  const failed = await request('removeSemanticResources', {manifestSha256: digest, expectedRevision: 8, confirmed: true}, 'error');
  assert.match(failed.error, /deactivated; cleanup is pending/i);
  const failedRegistry = registry();
  assert.equal(failedRegistry.revision, 9); assert.equal(failedRegistry.current, null);
  assert.deepEqual(failedRegistry.pending_removal, []);
  assert.equal(failedRegistry.pending_cleanup[digest].version, manifest.version);
  assert.equal(failedRegistry.pending_cleanup[digest].bytes, sourceBefore.filter(row => row.name !== 'manifest.json').reduce((sum, row) => sum + row.bytes, 0));
  save('file-sharing-failure.json', {restored, failed, registry: failedRegistry});
  await releaseGuard();
  const cleanupBytes = fs.readFileSync(registryFile);
  await close();
  checks.push('Restart preserves the mapped-runtime record; explicit removal encountering an actual DLL file-sharing fault transitions to traceable cleanup at revision 9');

  phase = 'retry';
  await open();
  const cleanup = await request('getSemanticResources');
  assert.deepEqual(fs.readFileSync(registryFile), cleanupBytes);
  assert.equal(cleanup.semantic.active, null);
  const record = cleanup.semantic.records.find(item => item.manifest_sha256 === digest);
  assert.equal(record.integrity, 'cleanup_pending'); assert.equal(record.removal_pending, true);
  const stale = await request('removeSemanticResources', {manifestSha256: digest, expectedRevision: 8, confirmed: true}, 'error');
  assert.match(stale.error, /changed; refresh/i);
  assert.deepEqual(fs.readFileSync(registryFile), cleanupBytes);
  const removed = await request('removeSemanticResources', {manifestSha256: digest, expectedRevision: 9, confirmed: true});
  assert.equal(removed.removed, true); assert.equal(removed.pending_restart, false);
  assert.equal(registry().revision, 10); assert.equal(registry().current, null);
  assert.deepEqual(registry().pending_removal, []); assert.deepEqual(registry().pending_cleanup ?? {}, {});
  assert.deepEqual(fs.readdirSync(versions), []);
  assert.deepEqual(removed.semantic.records, []);
  const stillBasic = await request('queryContext', {query: '恢复', strategy: 'basic'}, 'context.results');
  assert(stillBasic.results.length > 0);
  save('explicit-retry.json', {cleanup, stale, removed, registry: registry(), basic: stillBasic});
  await close();
  checks.push('A third SDK startup displays pending cleanup without deletion; stale revision is rejected and explicit current-revision retry clears files and records once');

  const databases = fs.readdirSync(app, {recursive: true, withFileTypes: true}).filter(entry => entry.isFile() && /\.(db|sqlite3?)$/.test(entry.name));
  const sqlite = [];
  for (const entry of databases) {
    const file = path.join(entry.parentPath ?? entry.path, entry.name), database = new DatabaseSync(path.toNamespacedPath(file), {readOnly: true});
    try {
      const integrity = database.prepare('PRAGMA integrity_check').all().map(row => row.integrity_check);
      assert.deepEqual(integrity, ['ok']);
      const tables = database.prepare("SELECT name FROM sqlite_master WHERE type='table'").all().map(row => row.name);
      const counts = {};
      for (const table of ['messages', 'task_runs', 'conversations']) if (tables.includes(table)) counts[table] = database.prepare(`SELECT COUNT(*) AS count FROM ${table}`).get().count;
      if (tables.includes('messages') && tables.includes('task_runs')) {
        assert.equal(counts.messages, 0); assert.equal(counts.task_runs, 0); assert.equal(counts.conversations, 1);
        assert.equal(database.prepare('SELECT id FROM conversations').get().id, sessionId);
      }
      sqlite.push({file, integrity, counts});
    } finally { database.close(); }
  }
  assert(sqlite.some(item => item.counts.messages === 0 && item.counts.task_runs === 0 && item.counts.conversations === 1));
  assert.equal(modelRequests, 0);
  await preserveSource(manifest, sourceAfter);
  assert.deepEqual(sourceAfter, sourceBefore, 'Original bundle bytes and hard-link counts must be restored exactly.');
  for (const original of productBefore) assert.equal(await hashFile(original.file), original.sha256, original.file);
  assert.equal(await hashFile(executable), executableHash);
  checks.push('All three SDKs exit normally; original models, file-link counts, product/input hashes and session are preserved, with intact SQLite and zero model requests/messages/task runs');
  const report = {schema: 'reverie.semantic-runtime-removal-smoke.v1', passed: true, verified_at: new Date().toISOString(),
    executable, executable_sha256: executableHash, bundle, manifest_sha256: digest, root, checks, phases, sqlite, model_requests: modelRequests,
    source_before: sourceBefore, source_after: sourceAfter, product_before: productBefore, scope};
  save('report.json', report);
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  save('failure.json', {passed: false, phase, error: error.stack, checks, phases, source_before: sourceBefore, source_after: sourceAfter, scope});
  throw error;
} finally {
  if (guard) {guard.stdin.end('release\n'); await guard.closed;}
  for (const active of bridges) {
    active.child.stdin.end();
    const exit = await active.closed;
    save(`finalize-${active.child.pid}.json`, {exit, events: active.events});
  }
  if (server) {server.closeAllConnections(); await new Promise(resolve => server.close(resolve));}
}
