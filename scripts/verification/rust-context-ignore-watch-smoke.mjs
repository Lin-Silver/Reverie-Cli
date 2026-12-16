import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument) throw Error('Usage: rust-context-ignore-watch-smoke.mjs <actual-executable> [output]');
const executable = path.resolve(exeArgument);
const output = path.resolve(outputArgument || '.runtime/rust-3.0/context-ignore-watch-smoke');
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'workspace'), appRoot = path.join(root, 'application');
const git = path.join(project, '.git'), info = path.join(git, 'info'), exclude = path.join(info, 'exclude');
const nested = path.join(project, 'nested'), nestedExclude = path.join(nested, '.git/info/exclude');
fs.mkdirSync(info, {recursive: true});
fs.mkdirSync(path.dirname(nestedExclude), {recursive: true});
fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false}));
fs.writeFileSync(path.join(project, 'source.md'), '# GitExcludeEvidence\n');
fs.writeFileSync(path.join(project, 'stable.md'), '# Stable workspace file\n');
fs.writeFileSync(path.join(nested, 'source.md'), '# NestedExcludeEvidence\n');
fs.writeFileSync(exclude, '/source.md\n');
fs.writeFileSync(nestedExclude, 'source.md\n');
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const executableSha256 = hash(fs.readFileSync(executable));
const checks = [], events = [];
let bridge, databasePath;
async function request(action, payload = {}, type) {
  const response = await bridge.request(action, payload, 30000);
  if (type) assert.equal(response.type, type, JSON.stringify(response));
  return response;
}
async function status() {
  return (await request('getContextStatus', {}, 'context.status')).context_engine;
}
async function until(predicate) {
  const end = Date.now() + 15000;
  let current;
  while (Date.now() < end) {
    current = await status();
    assert.notEqual(current.watcher?.status, 'error', JSON.stringify(current));
    if (predicate(current)) return current;
    await delay(25);
  }
  throw Error(`Native ignore watcher did not update: ${JSON.stringify(current)}`);
}
async function paths(query = 'GitExcludeEvidence') {
  return (await request('queryContext', {query}, 'context.results')).results.map(hit => hit.file_path).sort();
}
async function watch(enabled) {
  await request('setSetting', {key: 'auto_index', value: enabled}, 'setting.updated');
}
async function transition(name, mutate, expected, query) {
  const before = await status();
  mutate();
  const after = await until(state => state.watcher?.status === 'watching' && state.revision > before.revision);
  assert.deepEqual(await paths(query), expected, name);
  checks.push({name, previous_revision: before.revision, revision: after.revision, paths: expected});
}
async function close() {
  await request('shutdown', {}, 'shutdown');
  const result = await bridge.closed;
  events.push(...bridge.events);
  bridge = null;
  assert.equal(result.code, 0, JSON.stringify(result));
}
try {
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  await request('indexWorkspace', {}, 'workspace.indexed');
  await watch(true);
  const initial = await until(state => state.watcher?.status === 'watching' && state.revision > 0);
  assert.deepEqual(await paths(), []);
  assert.deepEqual(await paths('NestedExcludeEvidence'), []);
  checks.push({name: 'Initial ordinary and nested repository excludes are applied', revision: initial.revision});
  await transition('Edit exclude without changing source', () => fs.writeFileSync(exclude, ''), ['source.md']);
  await transition('Add exclusion', () => fs.writeFileSync(exclude, '/source.md\n'), []);
  await transition('Delete exclude', () => fs.unlinkSync(exclude), ['source.md']);
  await transition('Create exclude', () => fs.writeFileSync(exclude, '/source.md\n'), []);
  await transition('Rename info directory', () => fs.renameSync(info, path.join(git, 'info.previous')), ['source.md']);
  await transition('Recreate info directory', () => {
    fs.mkdirSync(info);
    fs.writeFileSync(exclude, '/source.md\n');
  }, []);
  await transition('Continue observing recreated info', () => fs.writeFileSync(exclude, ''), ['source.md']);
  await transition('Exclude before git replacement', () => fs.writeFileSync(exclude, '/source.md\n'), []);
  await transition('Rename git directory', () => fs.renameSync(git, path.join(project, '.git.previous')), ['source.md']);
  await transition('Recreate git directory', () => {
    fs.mkdirSync(info, {recursive: true});
    fs.writeFileSync(exclude, '/source.md\n');
  }, []);
  await transition('Continue observing recreated git', () => fs.writeFileSync(exclude, ''), ['source.md']);
  assert.deepEqual(await paths('NestedExcludeEvidence'), []);
  await transition('Nested repository exclude change', () => fs.writeFileSync(nestedExclude, ''), ['nested/source.md'], 'NestedExcludeEvidence');
  await transition('Rename nested repository directory', () => fs.renameSync(nested, path.join(project, 'nested.previous')), ['nested.previous/source.md'], 'NestedExcludeEvidence');
  await transition('Restore nested repository directory', () => fs.renameSync(path.join(project, 'nested.previous'), nested), ['nested/source.md'], 'NestedExcludeEvidence');
  assert.deepEqual(await paths(), ['source.md']);
  const quiet = await status();
  fs.writeFileSync(path.join(git, 'HEAD'), 'ref: refs/heads/main\n');
  fs.writeFileSync(path.join(git, 'index'), 'irrelevant fixture index');
  fs.mkdirSync(path.join(git, 'objects'), {recursive: true});
  fs.writeFileSync(path.join(git, 'objects/noise.md'), '# Git object noise\n');
  fs.mkdirSync(path.join(project, '.runtime/.git/info'), {recursive: true});
  fs.writeFileSync(path.join(project, '.runtime/.git/info/exclude'), '*\n');
  fs.writeFileSync(path.join(project, '.runtime/noise.md'), '# Runtime noise\n');
  await delay(1000);
  assert.equal((await status()).revision, quiet.revision);
  assert.deepEqual(await paths('noise'), []);
  checks.push({name: 'Git objects, HEAD, index and runtime writes do not publish index revisions', revision: quiet.revision});
  await watch(false);
  await until(state => !state.watcher?.enabled && !state.watcher?.operation);
  const paused = await status();
  fs.writeFileSync(exclude, '/source.md\n');
  await delay(600);
  assert.equal((await status()).revision, paused.revision);
  assert.deepEqual(await paths(), ['source.md']);
  const state = await request('getState', {}, 'state');
  databasePath = path.join(state.state.workspace.project_data_dir, 'context/rust-3.0.sqlite3');
  await close();
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  await request('initialize', {projectRoot: project}, 'state');
  assert.notEqual((await status()).watcher?.enabled, true);
  assert.deepEqual(await paths(), ['source.md']);
  await watch(true);
  const resumed = await until(current => current.watcher?.status === 'watching' && current.revision > paused.revision);
  assert.deepEqual(await paths(), []);
  checks.push({name: 'Pause and actual process restart preserve data and catch up exclude changes on resume', revision: resumed.revision});
  await transition('Ordinary source write after restart', () => fs.writeFileSync(path.join(project, 'stable.md'), '# OrdinaryUpdateEvidence\n'), ['stable.md'], 'OrdinaryUpdateEvidence');
  await transition('Gitignore remains effective', () => fs.writeFileSync(path.join(project, '.gitignore'), 'stable.md\n'), [], 'OrdinaryUpdateEvidence');
  await watch(false);
  await until(current => !current.watcher?.enabled && !current.watcher?.operation);
  await close();
  assert(fs.existsSync(databasePath));
  const database = new DatabaseSync(path.toNamespacedPath(databasePath), {readOnly: true});
  let databaseFiles;
  try {
    assert.equal(database.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    databaseFiles = database.prepare('SELECT path FROM files ORDER BY path').all().map(row => row.path);
    assert.deepEqual(databaseFiles, ['nested/source.md']);
  } finally {
    database.close();
  }
  assert.equal(hash(fs.readFileSync(executable)), executableSha256);
  const report = {
    schema: 'reverie.rust-context-ignore-watch-smoke.v1', passed: true,
    verified_at: new Date().toISOString(), executable, executable_sha256: executableSha256,
    root, database: databasePath, database_files: databaseFiles, checks,
    scope: 'Actual Windows release process, native filesystem events, basic Context queries and persisted SQLite. No real semantic model, linked-worktree/common-dir support, other platforms, network filesystems or full concurrency matrix verified.'
  };
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({executable_sha256: executableSha256, checks, error: String(error)}, null, 2) + '\n');
  throw error;
} finally {
  if (bridge) {
    events.push(...bridge.events);
    if (bridge.child.exitCode === null) {
      bridge.child.stdin.end();
      await bridge.closed;
    }
  }
  fs.writeFileSync(path.join(root, 'sdk-events.json'), JSON.stringify(events, null, 2) + '\n');
}
