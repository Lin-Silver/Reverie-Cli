import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArgument, outputArgument] = process.argv.slice(2);
if (!executableArgument || !outputArgument) throw Error('Usage: rust-plugin-rollback-recovery-smoke.mjs <release-exe> <output>');
const executable = fs.realpathSync(executableArgument), output = path.resolve(outputArgument);
assert(!path.relative(fs.realpathSync('.'), output).startsWith('..'));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'workspace'), app = path.join(root, 'application'), source = path.join(root, 'source');
const store = path.join(app, '.reverie/extensions/installations'), registryFile = path.join(store, 'active.json');
const checks = [], phases = [];
let bridge, sessionId, modelRequests = 0;
const digest = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
const registry = () => JSON.parse(fs.readFileSync(registryFile, 'utf8'));
const sourceFiles = ['ReverieCli-rs/crates/core/src/plugins/store.rs', 'ReverieCli-rs/crates/core/src/plugins/tests.rs',
  'ReverieCli-rs/crates/core/src/skill_actions.rs',
  'scripts/verification/rust-bridge-client.mjs', '1.txt', '2.txt']
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file));
const product = sourceFiles.map(file => ({file, sha256: digest(file)}));
const executableHash = digest(executable);
const server = http.createServer((request, response) => {modelRequests++; request.resume(); response.writeHead(500); response.end('No model request expected');});
async function request(action, payload = {}, type = 'plugin.updated') {
  const reply = await bridge.request(action, payload, 30000);
  assert.equal(reply.type, type, JSON.stringify(reply));
  return reply;
}
async function open() {bridge = startBridge(executable, project, app); await bridge.ready;}
async function close() {
  await request('shutdown', {}, 'shutdown');
  const exit = await bridge.closed;
  save(`sdk-${phases.length}.json`, {pid: bridge.child.pid, exit, events: bridge.events});
  phases.push({pid: bridge.child.pid, exit}); bridge = undefined;
  assert.equal(exit.code, 0, exit.stderr); assert.equal(exit.stderr, '');
}
function writeVersion(version, body, permissions) {
  fs.writeFileSync(path.join(source, 'plugin.json'), JSON.stringify({name: 'rollback-recovery-fixture', version, license: 'MIT', skills: './skills', permissions}));
  fs.writeFileSync(path.join(source, 'skills/sample/SKILL.md'), `---\nname: rollback-sample\ndescription: Isolated rollback fixture.\n---\n${body}\n`);
}
async function prepare(pluginId) {
  return request('preparePlugin', {source: {kind: 'directory', location: source}, plugin_id: pluginId}, 'plugin.prepared');
}
async function activate(candidate, profile) {
  return request('activatePlugin', {plugin_id: candidate.plugin_id, candidate_sha256: candidate.candidate.sha256,
    approved_sha256: candidate.candidate.sha256, approved_profile_sha256: profile});
}
async function expectUnchangedError(payload, pattern) {
  const before = fs.readFileSync(registryFile);
  const reply = await request('rollbackPlugin', payload, 'error');
  assert.match(reply.error, pattern); assert.deepEqual(fs.readFileSync(registryFile), before);
  return reply;
}
try {
  fs.mkdirSync(project, {recursive: true});fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
  fs.mkdirSync(path.join(source, 'skills/sample'), {recursive: true});
  fs.copyFileSync('LICENSE', path.join(source, 'LICENSE'));
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
    models: [{model: 'no-requests', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'fixture-only'}],
    active_model_source: 'standard', active_model_index: 0}));
  writeVersion('1.0.0', 'ORIGINAL_BODY中文😀', ['files.read']);
  await open();sessionId = (await request('createSession', {name: 'Rollback recovery'}, 'session.created')).session.id;
  const first = await prepare(), id = first.plugin_id;
  await activate(first);
  await request('setPluginTrust', {pluginId: id, trusted: true, candidate_sha256: first.candidate.sha256, approval_profile_sha256: first.candidate.approval_profile_sha256});
  await request('setPluginEnabled', {pluginId: id, enabled: true});
  const originalFile = path.join(store, 'versions', id, first.candidate.sha256, 'package/skills/sample/SKILL.md');
  const originalBytes = fs.readFileSync(originalFile);
  writeVersion('2.0.0', 'UPDATED_BODY', ['files.read']);
  const second = await prepare(id);
  assert.equal(second.candidate.approval_profile_sha256, first.candidate.approval_profile_sha256);
  await activate(second);
  const updatedFile = path.join(store, 'versions', id, second.candidate.sha256, 'package/skills/sample/SKILL.md');
  fs.writeFileSync(updatedFile, 'CORRUPT_CURRENT');
  save('pre-rollback.json', {first, second, registry: registry(), product, executable_sha256: executableHash});
  checks.push('Prepare and activate two actual isolated versions with the same approved execution profile; corrupt only current fixture content');
  await close(); await open();
  const beforeStartup = fs.readFileSync(registryFile);
  const started = await request('initialize', {projectRoot: project}, 'state');
  assert.equal(started.state.plugins.records[0].active_sha256, second.candidate.sha256);
  for (const action of ['listSkills', 'refreshSkills']) {
    const {skills} = await request(action, {}, 'skills');
    assert(skills.errors.some(issue => issue.scope === 'Plugin' && /no longer matches its verified content/i.test(issue.message)));
    assert(skills.records.every(skill => skill.plugin_id !== id));
  }
  await request('inspectPlugin', {pluginId: id}, 'plugin.inspect');
  const denied = await request('runPrompt', {sessionId, runId: 'corrupt-extension-denied', prompt: 'Must not execute with corrupt extension', noIndex: true}, 'error');
  assert.match(denied.error, /no longer matches its verified content/i);
  assert.deepEqual(fs.readFileSync(registryFile), beforeStartup); assert.equal(modelRequests, 0);
  save('corrupt-startup.json', {started, denied});
  checks.push('Cold startup and read-only skill diagnostics preserve management and registry while actual prompt preflight refuses corrupt content before model HTTP or task writes');
  const revision = registry().revision;
  await expectUnchangedError({pluginId: id, expected_revision: revision - 1}, /changed; reload/i);
  const recovered = await request('rollbackPlugin', {pluginId: id, expected_revision: revision});
  assert.equal(registry().revision, revision + 1);assert.equal(registry().plugins[id].current, first.candidate.sha256);
  assert.deepEqual(fs.readFileSync(originalFile), originalBytes);assert.equal(fs.readFileSync(updatedFile, 'utf8'), 'CORRUPT_CURRENT');
  assert.equal(recovered.plugins.records[0].active_sha256, first.candidate.sha256);
  const refreshed = await request('refreshSkills', {}, 'skills');
  assert(refreshed.skills.records.some(skill => skill.plugin_id === id));
  assert(refreshed.skills.errors.every(issue => issue.scope !== 'Plugin'));
  checks.push('Reject stale revision byte-for-byte, then recover healthy previous content without reading or deleting the corrupt current package');
  const refused = await expectUnchangedError({pluginId: id}, /no longer matches its verified content/i);
  save('same-profile-recovery.json', {recovered, refused, registry: registry()});
  checks.push('Refuse the now-previous corrupt version without changing registration or activation');
  writeVersion('3.0.0', 'EXPANDED_BODY', ['files.read', 'files.write']);
  const third = await prepare(id);
  assert.notEqual(third.candidate.approval_profile_sha256, first.candidate.approval_profile_sha256);
  await activate(third, third.candidate.approval_profile_sha256);
  const expandedFile = path.join(store, 'versions', id, third.candidate.sha256, 'package/skills/sample/SKILL.md');
  fs.writeFileSync(expandedFile, 'CORRUPT_EXPANDED');
  await expectUnchangedError({pluginId: id}, /Approve the previous execution profile/i);
  const approvedRevision = registry().revision;
  const approved = await request('rollbackPlugin', {pluginId: id, approval_profile_sha256: first.candidate.approval_profile_sha256, expected_revision: approvedRevision});
  assert.equal(registry().revision, approvedRevision + 1);assert.equal(registry().plugins[id].current, first.candidate.sha256);
  assert.equal(approved.plugins.records[0].trusted, true);assert.equal(approved.plugins.records[0].hooks_enabled, false);
  save('changed-profile-recovery.json', {third, approved, registry: registry()});
  checks.push('A corrupt active version does not bypass precise previous-profile approval; approved recovery keeps Hooks off and advances revision once');
  const beforeRestart = fs.readFileSync(registryFile);
  await close();await open();
  const restored = await request('listPlugins', {}, 'plugins');
  assert.deepEqual(fs.readFileSync(registryFile), beforeRestart);
  assert.equal(restored.plugins.records[0].active_sha256, first.candidate.sha256);
  assert.deepEqual(fs.readFileSync(originalFile), originalBytes);
  await close();
  checks.push('The final SDK launch preserves activation bytes and the restored version with both damaged candidates retained');
  const sqlite = [];
  for (const entry of fs.readdirSync(app, {recursive: true, withFileTypes: true}).filter(entry => entry.isFile() && /\.sqlite3?$/.test(entry.name))) {
    const file = path.join(entry.parentPath ?? entry.path, entry.name), db = new DatabaseSync(path.toNamespacedPath(file), {readOnly: true});
    try {
      const integrity = db.prepare('PRAGMA integrity_check').all().map(row => row.integrity_check);assert.deepEqual(integrity, ['ok']);
      const tables = db.prepare("SELECT name FROM sqlite_master WHERE type='table'").all().map(row => row.name), counts = {};
      for (const table of ['messages', 'task_runs', 'conversations']) if (tables.includes(table)) counts[table] = db.prepare(`SELECT COUNT(*) AS count FROM ${table}`).get().count;
      if (tables.includes('conversations')) {assert.equal(counts.conversations, 1);assert.equal(counts.messages, 0);assert.equal(counts.task_runs, 0);assert.equal(db.prepare('SELECT id FROM conversations').get().id, sessionId);}
      sqlite.push({file, integrity, counts});
    } finally {db.close();}
  }
  assert(sqlite.some(row => row.counts.conversations === 1));assert.equal(modelRequests, 0);
  for (const row of product) assert.equal(digest(row.file), row.sha256, row.file);
  assert.equal(digest(executable), executableHash);
  checks.push('All three SDKs exit normally, original session/database integrity and product/input identities remain intact, with zero model requests or task/message writes');
  save('report.json', {passed: true, verified_at: new Date().toISOString(), executable, executable_sha256: executableHash, root, checks, phases, sqlite, product,
    model_requests: modelRequests, registry: registry(), scope: 'Local directory-package explicit rollback after current-content corruption, revision/profile/target checks and restart. Running-task pinning is covered separately by native tests; full update/concurrency/signature/GUI/platform gates remain open.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  save('failure.json', {passed: false, error: error.stack, checks, phases, events: bridge?.events, registry: fs.existsSync(registryFile) ? registry() : null,
    executable, executable_sha256: executableHash, product});throw error;
} finally {
  if (bridge) await close();
  server.closeAllConnections();await new Promise(resolve => server.close(resolve));
}
