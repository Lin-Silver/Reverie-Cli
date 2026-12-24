import assert from 'node:assert/strict';
import {createHash, randomUUID} from 'node:crypto';
import {once} from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';
import {syntheticRecord} from './rust-memory-mutation-fixture.mjs';

// Exercise the public SDK against an open schema-2 WAL, not a checkpointed main file.
const [binary, expected, destination, ...rest] = process.argv.slice(2);
assert(binary && destination && !rest.length && /^[a-f0-9]{64}$/i.test(expected ?? ''),
  'Usage: node rust-memory-import-restart-smoke.mjs EXECUTABLE EXPECTED_SHA256 NEW_OUTPUT_DIRECTORY');
const exe = fs.realpathSync.native(binary), root = path.resolve(destination);
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
assert.equal(sha(exe), expected.toLowerCase());
fs.mkdirSync(root);
const projectRoot = path.join(root, 'project'), app = path.join(root, 'app'), home = path.join(root, 'home');
for (const dir of [projectRoot, path.join(app, '.reverie'), home]) fs.mkdirSync(dir, {recursive:true});
const report = {executable_sha256:sha(exe), checks:[], exits:[], requests:[], passed:false};
const server = http.createServer((req,res) => {report.requests.push(req.url); res.writeHead(409); res.end();});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
let bridge, writer;
async function open() {
  bridge = startBridge(exe, projectRoot, app, {HOME:home, USERPROFILE:home, APPDATA:home, LOCALAPPDATA:home,
    TEMP:home, TMP:home, TMPDIR:home, GIT_CEILING_DIRECTORIES:root, GIT_CONFIG_NOSYSTEM:'1',
    HTTP_PROXY:'', HTTPS_PROXY:'', ALL_PROXY:'', NO_PROXY:'127.0.0.1,localhost'});
  await bridge.ready;
  const state = await bridge.request('initialize', {projectRoot});
  assert.equal(state.type, 'state', state.error);
  assert.equal(state.state.core.implementation, 'rust');
  const workspace = state.state.workspace;
  assert.equal(fs.realpathSync.native(workspace.project_root), fs.realpathSync.native(projectRoot));
  const data = fs.realpathSync.native(workspace.project_data_dir);
  assert(data.startsWith(fs.realpathSync.native(app) + path.sep));
  return path.join(data, 'memory');
}
async function close() {
  assert.equal((await bridge.request('shutdown')).type, 'shutdown');
  const exit = await bridge.closed;
  report.exits.push({pid:bridge.child.pid, ...exit});
  bridge = undefined;
  assert.equal(exit.code, 0, exit.stderr);
}
async function request(action, type, fields = {}) {
  const operationId = randomUUID();
  const reply = await bridge.request(action, {projectRoot, operationId, ...fields});
  assert.equal(reply.type, type, JSON.stringify(reply));
  if (type === 'error') return reply.error;
  assert.equal(reply.operation_id, operationId);
  assert.equal(reply.memory.project_root, projectRoot);
  return reply.memory;
}
function read(file, verify) {
  const db = new DatabaseSync(path.toNamespacedPath(file), {readOnly:true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    verify(db);
  } finally {db.close();}
}
try {
  fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode:'reverie', auto_index:false,
    models:[{provider:'openai-chat', model:'memory-no-network', base_url:`http://127.0.0.1:${server.address().port}/v1`}],
    security:{permission_level:'workspace_write'}}));
  const memory = await open();
  fs.mkdirSync(memory);
  const legacy = path.join(memory, 'memory.sqlite3'), native = path.join(memory, 'rust-3.0.sqlite3');
  writer = new DatabaseSync(path.toNamespacedPath(legacy));
  writer.exec(`PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
    CREATE TABLE memory_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
    INSERT INTO memory_meta VALUES('schema_version','2'),('revision','7');
    CREATE TABLE memories(id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, scope TEXT NOT NULL,
      memory_type TEXT NOT NULL, status TEXT NOT NULL, content TEXT NOT NULL, tags TEXT NOT NULL,
      confidence REAL NOT NULL, updated_at TEXT NOT NULL, payload TEXT NOT NULL);
    CREATE VIRTUAL TABLE memory_fts USING fts5(id UNINDEXED, search_text, tokenize='unicode61');
    PRAGMA wal_checkpoint(TRUNCATE);`);
  const mainDigest = sha(legacy);
  const item = {...syntheticRecord(projectRoot), unknown_v2:{label:'保留😀', details:[null, 7]}};
  item.fingerprint = createHash('sha1').update(`project\nfact\n${item.content.toLowerCase()}`).digest('hex').slice(0,24);
  writer.prepare('INSERT INTO memories VALUES (?,?,?,?,?,?,?,?,?,?)').run(item.id, item.fingerprint, item.scope,
    item.type, item.status, item.content, JSON.stringify(item.tags), item.confidence, item.updated_at, JSON.stringify(item));
  writer.prepare('INSERT INTO memory_fts VALUES (?,?)').run(item.id, item.content);
  const preview = async () => (await request('previewLegacyMemoryImport', 'memory.import-plan')).plan;
  const first = await preview();
  assert.equal(first.can_import, true);
  assert.equal(first.diagnostic.revision, 7);
  assert.equal(first.automatic_import, false);
  writer.exec("UPDATE memory_meta SET value='8' WHERE key='revision'");
  const walDigest = sha(legacy + '-wal');
  assert.equal(sha(legacy), mainDigest);
  assert.match(await request('importLegacyMemory', 'error', {sourceDigest:first.diagnostic.source_digest, confirmed:true}), /changed/i);
  const plan = await preview();
  assert.equal(plan.can_import, true);
  assert.equal(plan.diagnostic.revision, 8);
  const sourceDigest = plan.diagnostic.source_digest;
  assert.notEqual(sourceDigest, first.diagnostic.source_digest);
  assert.match(await request('importLegacyMemory', 'error', {sourceDigest, confirmed:false}), /confirmation/i);
  assert(!fs.existsSync(native));
  assert(!fs.readdirSync(memory).some(name => name.startsWith('legacy-import-')));
  report.checks.push('Old digest and unconfirmed fresh plan rejected before native initialization or backup.');
  const {receipt, native_revision} = await request('importLegacyMemory', 'memory.mutation', {sourceDigest, confirmed:true});
  assert.equal(receipt.imported, 1);
  assert.equal(receipt.source_format, 'sqlite_schema2');
  assert.equal(receipt.source_digest, sourceDigest);
  assert.equal(receipt.legacy_revision, 8);
  assert.equal(receipt.revision, native_revision);
  assert.equal(receipt.backup.complete, true);
  const backup = fs.realpathSync.native(receipt.backup.backup_path);
  assert.equal(path.dirname(backup), fs.realpathSync.native(memory));
  assert.notEqual(backup, legacy);
  assert.equal(sha(backup), receipt.backup.sha256);
  const restore = path.join(root, 'restored.sqlite3');
  fs.copyFileSync(backup, restore, fs.constants.COPYFILE_EXCL);
  read(restore, db => {
    assert.equal(db.prepare("SELECT value FROM memory_meta WHERE key='revision'").get().value, '8');
    assert.deepEqual(JSON.parse(db.prepare('SELECT payload FROM memories').get().payload), item);
    assert.equal(db.prepare('SELECT id FROM memory_fts').get().id, item.id);
  });
  assert.equal(sha(legacy), mainDigest);
  assert.equal(sha(legacy + '-wal'), walDigest);
  report.receipt = receipt;
  report.checks.push('Confirmed backup restored without sidecars, exact unknown fields, FTS, revision and source WAL retained.');
  await close();
  assert.equal(await open(), memory);
  const {snapshot} = await request('getMemoryManagement', 'memory.management');
  assert.equal(snapshot.native_revision, native_revision);
  assert.equal(snapshot.native_items.length, 1);
  const current = snapshot.native_items[0];
  for (const k of ['id','content','evidence','tags','unknown_v2','metadata','version']) assert.deepEqual(current[k], item[k]);
  read(native, db => {
    assert.deepEqual(JSON.parse(db.prepare('SELECT payload FROM memories').get().payload), current);
    assert.equal(db.prepare('SELECT id FROM memory_fts').get().id, item.id);
  });
  report.checks.push('Independent cold SDK and read-only native SQLite agree on the imported record.');
  const deletion = await request('deleteMemory', 'memory.mutation', {memoryId:item.id, expectedNativeRevision:native_revision, confirmed:true, hard:true});
  assert.equal(deletion.deleted, true);
  assert.equal(deletion.native_revision, native_revision + 1);
  await close();
  assert.equal(await open(), memory);
  const blocked = await preview();
  assert.equal(blocked.can_import, false);
  assert.deepEqual(blocked.destination_conflicts, [item.id]);
  assert.match(await request('importLegacyMemory', 'error', {sourceDigest, confirmed:true}), /blocked/i);
  const final = (await request('getMemoryManagement', 'memory.management')).snapshot;
  assert.equal(final.native_revision, deletion.native_revision);
  assert.deepEqual(final.native_items, []);
  await close();
  read(native, db => {
    for (const table of ['memories', 'memory_history', 'memory_fts']) assert.equal(db.prepare(`SELECT count(*) AS n FROM ${table}`).get().n, 0);
    assert.deepEqual(db.prepare('SELECT id FROM memory_tombstones').all().map(row => row.id), [item.id]);
  });
  assert.equal(sha(backup), receipt.backup.sha256);
  assert.equal(sha(legacy), mainDigest);
  assert.equal(sha(legacy + '-wal'), walDigest);
  assert.equal(sha(exe), report.executable_sha256);
  assert.deepEqual(report.requests, []);
  report.checks.push('Hard deletion survives another restart, preserves backup, and blocks re-import of the tombstoned ID.');
  report.passed = true;
} catch (error) {
  report.error = String(error.stack ?? error);
  throw error;
} finally {
  writer?.close();
  if (bridge) {bridge.child.stdin.end(); await bridge.closed;}
  server.closeAllConnections();
  server.close();
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n', {flag:'wx'});
}
console.log(JSON.stringify({passed:report.passed, checks:report.checks.length, root}));
