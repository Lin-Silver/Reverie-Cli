import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument) throw Error('Usage: rust-context-linked-worktree-smoke.mjs <actual-executable> [output]');
const executable = path.resolve(exeArgument);
const output = path.resolve(outputArgument || '.runtime/rust-3.0/context-linked-worktree-smoke');
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'workspace'), appRoot = path.join(root, 'application');
const common = path.join(root, 'common.git'), alternate = path.join(root, 'alternate.git');
const standalone = path.join(root, 'standalone'), nested = path.join(project, 'nested');
const nestedGit = path.join(root, 'nested.git');
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(path.toNamespacedPath(file))).digest('hex');
const executableSha256 = hash(executable), checks = [], events = [], processes = [], gitCommands = [];
let bridge, databasePath;
function git(args, expected = 0) {
  const run = spawnSync('git', args, {encoding: 'utf8', windowsHide: true});
  gitCommands.push({args, exitCode: run.status, stdout: run.stdout, stderr: run.stderr});
  assert.equal(run.status, expected, JSON.stringify(gitCommands.at(-1)));
  return run.stdout.trim();
}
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
  throw Error(`Linked worktree watcher did not update: ${JSON.stringify(current)}`);
}
async function paths(query = 'LinkedRootEvidence') {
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
async function quiet(name, mutate) {
  await delay(600);
  const before = await status(), eventCount = bridge.events.length;
  mutate();
  await delay(1000);
  assert.equal((await status()).revision, before.revision, name);
  const automatic = bridge.events.slice(eventCount).filter(event => event.type === 'context.progress' && event.automatic);
  assert.deepEqual(automatic, [], name);
  checks.push({name, revision: before.revision, automatic_cycles: automatic.length});
}
async function close() {
  const pid = bridge.child.pid;
  await request('shutdown', {}, 'shutdown');
  const result = await bridge.closed;
  events.push(...bridge.events);
  processes.push({pid, ...result});
  bridge = null;
  assert.equal(result.code, 0, JSON.stringify(result));
  assert.equal(result.stderr, '');
}
try {
  git(['init', '--bare', '--quiet', common]);
  git(['--git-dir', common, 'worktree', 'add', '--orphan', '--quiet', '-b', 'fixture', project]);
  git(['init', '--bare', '--quiet', alternate]);
  git(['init', '--quiet', '--separate-git-dir', standalone, path.join(root, 'standalone-origin')]);
  git(['init', '--quiet', '--separate-git-dir', nestedGit, nested]);
  const reference = path.join(project, '.git');
  const privateGit = fs.readFileSync(reference, 'utf8').trim().slice('gitdir: '.length);
  const exclude = path.join(common, 'info/exclude'), nextExclude = path.join(alternate, 'info/exclude');
  const standaloneExclude = path.join(standalone, 'info/exclude');
  fs.writeFileSync(exclude, '/source.md\n/kept.md\n/nested/source.md\n');
  fs.writeFileSync(nextExclude, '');
  fs.writeFileSync(standaloneExclude, '');
  fs.writeFileSync(path.join(nestedGit, 'info/exclude'), '/source.md\n');
  fs.writeFileSync(path.join(project, '.gitignore'), '!kept.md\n');
  fs.writeFileSync(path.join(project, 'source.md'), '# LinkedRootEvidence\n');
  fs.writeFileSync(path.join(project, 'kept.md'), '# WhitelistedEvidence\n');
  fs.writeFileSync(path.join(nested, 'source.md'), '# LinkedNestedEvidence\n');
  fs.writeFileSync(path.join(common, 'outside.md'), '# OutsideMetadataEvidence\n');
  fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true});
  fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false}));
  git(['-C', project, 'check-ignore', '--quiet', 'source.md']);
  git(['-C', project, 'check-ignore', '--quiet', 'kept.md'], 1);
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  await request('indexWorkspace', {}, 'workspace.indexed');
  await watch(true);
  await until(state => state.watcher?.status === 'watching' && state.revision > 0);
  assert.deepEqual(await paths(), []);
  assert.deepEqual(await paths('WhitelistedEvidence'), ['kept.md']);
  assert.deepEqual(await paths('LinkedNestedEvidence'), []);
  assert.deepEqual(await paths('OutsideMetadataEvidence'), []);
  checks.push({name: 'Real orphan worktree, Git exclusion/negation parity, nested repository and workspace-only scan'});
  await transition('External common exclude edit', () => fs.writeFileSync(exclude, ''), ['source.md']);
  await transition('External common exclude recreation', () => fs.writeFileSync(exclude, '/source.md\n/kept.md\n'), []);
  assert.deepEqual(await paths('WhitelistedEvidence'), ['kept.md']);
  await transition('External info rename', () => fs.renameSync(path.dirname(exclude), path.join(common, 'info.previous')), ['source.md']);
  await transition('External info rebuild', () => {
    fs.mkdirSync(path.dirname(exclude));
    fs.writeFileSync(exclude, '/source.md\n');
  }, []);
  await transition('Absolute commondir switch', () => fs.writeFileSync(path.join(privateGit, 'commondir'), `${alternate}\n`), ['source.md']);
  git(['-C', project, 'check-ignore', '--quiet', 'source.md'], 1);
  await transition('New common root stays observed', () => fs.writeFileSync(nextExclude, '/source.md\n'), []);
  await quiet('Old common metadata and Git noise do not start indexing', () => {
    fs.writeFileSync(exclude, '');
    fs.writeFileSync(path.join(common, 'outside.md'), '# RetiredMetadataNoise\n');
    fs.writeFileSync(path.join(alternate, 'HEAD'), fs.readFileSync(path.join(alternate, 'HEAD')));
    fs.writeFileSync(path.join(alternate, 'index.lock'), 'fixture noise');
    fs.writeFileSync(path.join(alternate, 'objects/noise.md'), '# Git object noise\n');
  });
  await transition('Relative gitfile without commondir switches to standalone metadata', () => {
    // Git creates a hidden gitfile on Windows; open the existing file without CREATE_ALWAYS.
    const descriptor = fs.openSync(reference, 'r+');
    const contents = 'gitdir: ../standalone\r\n';
    try {
      fs.writeFileSync(descriptor, contents);
      fs.ftruncateSync(descriptor, Buffer.byteLength(contents));
    } finally { fs.closeSync(descriptor); }
  }, ['source.md']);
  git(['-C', project, 'check-ignore', '--quiet', 'source.md'], 1);
  await transition('Standalone exclude remains observed', () => fs.writeFileSync(standaloneExclude, '/source.md\n'), []);
  await transition('Nested separate gitdir update', () => fs.writeFileSync(path.join(nestedGit, 'info/exclude'), ''), ['nested/source.md'], 'LinkedNestedEvidence');
  await transition('Nested repository rename keeps parent unlocked', () => fs.renameSync(nested, path.join(project, 'nested.moved')), ['nested.moved/source.md'], 'LinkedNestedEvidence');
  await quiet('Retired gitdir/common-dir changes do not start indexing', () => {
    fs.writeFileSync(path.join(privateGit, 'commondir'), '../..\n');
    fs.writeFileSync(nextExclude, '');
  });
  await watch(false);
  await until(state => !state.watcher?.enabled && !state.watcher?.operation);
  const paused = await status();
  fs.writeFileSync(standaloneExclude, '');
  await delay(600);
  assert.equal((await status()).revision, paused.revision);
  assert.deepEqual(await paths(), []);
  const state = await request('getState', {}, 'state');
  databasePath = path.join(state.state.workspace.project_data_dir, 'context/rust-3.0.sqlite3');
  await close();
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  await request('initialize', {projectRoot: project}, 'state');
  assert.notEqual((await status()).watcher?.enabled, true);
  assert.deepEqual(await paths(), []);
  await watch(true);
  await until(current => current.watcher?.status === 'watching' && current.revision > paused.revision);
  assert.deepEqual(await paths(), ['source.md']);
  checks.push({name: 'Pause, actual SDK restart and explicit resume catch up external exclusion'});
  await transition('Worktree gitignore still applies after standalone metadata switch', () => fs.writeFileSync(path.join(project, '.gitignore'), '/source.md\n!kept.md\n'), []);
  await watch(false);
  await until(current => !current.watcher?.enabled && !current.watcher?.operation);
  await close();
  const database = new DatabaseSync(path.toNamespacedPath(databasePath), {readOnly: true});
  let databaseFiles;
  try {
    assert.equal(database.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    databaseFiles = database.prepare('SELECT path FROM files ORDER BY path').all().map(row => row.path);
    assert.deepEqual(databaseFiles, ['kept.md', 'nested.moved/source.md']);
  } finally { database.close(); }
  assert.equal(hash(executable), executableSha256);
  const report = {schema: 'reverie.context-linked-worktree-smoke.v1', passed: true, verified_at: new Date().toISOString(),
    executable, executable_sha256: executableSha256, root, database: databasePath, database_files: databaseFiles,
    checks, processes, git_commands: gitCommands,
    scope: 'Actual release SDK, real Git orphan/separate worktrees, native Windows events and persisted basic Context. Other platforms, semantic quality, packages and full failure/concurrency matrices remain open.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({executable_sha256: executableSha256, checks, processes, git_commands: gitCommands, error: String(error), stack: error.stack}, null, 2) + '\n');
  throw error;
} finally {
  if (bridge) {
    events.push(...bridge.events);
    if (bridge.child.exitCode === null) { bridge.child.stdin.end(); await bridge.closed; }
  }
  fs.writeFileSync(path.join(root, 'sdk-events.json'), JSON.stringify(events, null, 2) + '\n');
}
