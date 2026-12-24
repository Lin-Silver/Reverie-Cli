import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';

const [binary, outputDir] = process.argv.slice(2);
assert(binary && outputDir, 'Supply a native executable and an output directory for test fixtures.');
const exe = path.resolve(binary), output = path.resolve(outputDir);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const workspace = path.join(root, 'workspace');
const foreign = path.join(root, 'foreign');
const database = path.join(root, 'context.sqlite3');
for (const dir of [workspace, foreign]) fs.mkdirSync(dir);
const source = path.join(workspace, 'stable.md');
const sourceText = '# Source\n\n## Restored section\nCurrentAnchor remains unchanged.\n';
const removed = path.join(workspace, 'removed.md');
const removedText = '# Obsolete\nStaleRemovedMarker\n';
const neighbor = path.join(root, 'neighbor-sentinel.txt');
fs.writeFileSync(source, sourceText);
fs.writeFileSync(removed, removedText);
fs.writeFileSync(neighbor, 'Independent fixture data outside the Context index\n');
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const expectedSource = sha(source), expectedNeighbor = sha(neighbor);
const checks = [];
function cli(...args) {
  const result = spawnSync(exe, ['--context-engine', ...args], {
    encoding: 'utf8', windowsHide: true, timeout: 15000,
  });
  assert.ifError(result.error);
  return result;
}
function request(...args) {
  const result = cli(...args);
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout);
}
function sqlite(readOnly, run) {
  const db = new DatabaseSync(path.toNamespacedPath(database), {readOnly});
  try {return run(db);} finally {db.close();}
}
const state = () => sqlite(true, db => ({...db.prepare(
  'SELECT root, revision, analysis_version FROM state WHERE id=1'
).get()}));
try {
  assert.equal(request('index', workspace, database).indexed, 2);
  const original = state();
  assert(original.analysis_version >= 7);
  const freshChunk = sqlite(true, db => ({...db.prepare(
    "SELECT symbol, start_line, end_line FROM chunks WHERE symbol='stable.Restored section'"
  ).get()}));
  assert.equal(freshChunk.start_line, 3);

  // Emulate old analysis metadata using a disposable index with the current SQLite schema.
  sqlite(false, db => {
    assert.equal(db.prepare('UPDATE state SET analysis_version=3 WHERE id=1').run().changes, 1);
    assert.equal(db.prepare('UPDATE chunks SET body=? WHERE symbol=?')
      .run('Old cached section text', freshChunk.symbol).changes, 1);
  });
  const stale = state();
  assert.equal(stale.analysis_version, 3);
  assert.equal(stale.revision, original.revision);
  assert.equal(request('status', database).revision, stale.revision);
  assert.deepEqual(state(), stale);
  checks.push('Read-only status did not advance the simulated legacy index.');

  const rejected = cli('index', foreign, database);
  assert.notEqual(rejected.status, 0);
  assert.match(rejected.stderr, /belongs to another workspace/i);
  assert.deepEqual(state(), stale);
  checks.push('A foreign workspace could not claim or rebuild the legacy index.');

  fs.rmSync(removed); // Remove only the fixture source deliberately absent from the new index.
  const repaired = request('index', workspace, database);
  assert.equal(repaired.indexed, 1, 'the unchanged source must be re-analyzed');
  assert.equal(repaired.revision, original.revision + 1);
  const after = state();
  assert.equal(after.root, original.root);
  assert.equal(after.analysis_version, original.analysis_version);
  const resolved = request('lookup', database, JSON.stringify({query_type:'file', query:'stable.md#restored-section'}));
  assert.match(resolved.evidence[0].content, /CurrentAnchor/);
  assert.equal(resolved.evidence[0].start_line, freshChunk.start_line);
  assert.equal(resolved.content_hash, expectedSource);
  const obsolete = request('search', database, 'StaleRemovedMarker');
  assert(!JSON.stringify(obsolete).includes('removed.md'));
  checks.push('First index rebuilt unchanged source, restored source identity and omitted removed content.');

  sqlite(true, db => {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    assert.deepEqual(db.prepare('SELECT path FROM files ORDER BY path').all().map(row => row.path), ['stable.md']);
    const chunk = db.prepare('SELECT body FROM chunks WHERE symbol=?').get(freshChunk.symbol);
    assert.match(chunk.body, /CurrentAnchor/);
    assert(!chunk.body.includes('Old cached section text'));
  });
  const cleanIndex = request('index', workspace, database);
  assert.equal(cleanIndex.revision, after.revision);
  assert.equal(cleanIndex.indexed, 0);
  assert.deepEqual(state(), after);
  checks.push('A second native process sees a sound index and does not rebuild it again.');

  assert.equal(sha(source), expectedSource);
  assert.equal(sha(neighbor), expectedNeighbor);
  checks.push('The source document and unrelated fixture data are byte-for-byte unchanged.');
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({
    passed:true, executable_sha256:sha(exe), original, stale, after, checks,
    scope:'Synthetic prior analysis version, current SQLite schema. No historical database file or user data used.',
  }, null, 2));
  console.log(JSON.stringify({passed:true, checks:checks.length, root}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error:error.stack, checks}, null, 2));
  throw error;
}
