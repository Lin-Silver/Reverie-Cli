import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import test from 'node:test';
import {fileURLToPath} from 'node:url';
import {makeLegacyFixture, verifyLegacyViews} from './rust-recovery-legacy-smoke.mjs';

const fixture = makeLegacyFixture('session-one', 'session-two');
function observations() {
  const snapshot = scope => ({available:false, diagnostic:{code:'missing_native_ledger'},
    summary:{available:false, can_undo:false, can_redo:false, checkpoint_count:0, total_operations:0},
    checkpoints:[], operations:[], journals:[], legacy:structuredClone(fixture[scope])});
  const pair = () => ({owner:snapshot('owner'), foreign:snapshot('foreign')});
  return {live:pair(), repeat:pair(), restart:pair()};
}

// These tests exercise the verifier only. The smoke entry point must still run
// against the intended Rust binary to provide SDK acceptance evidence.
test('Python JSON fixture has exact byte digests and exposes only bound, ordered records', () => {
  assert.throws(() => makeLegacyFixture('same', 'same'), /distinct/);
  assert.throws(() => makeLegacyFixture('', 'two'), /distinct/);
  assert.equal(fixture.files.length, 9);
  assert.equal(new Set(fixture.files.map(f => f.path)).size, 9);
  assert.deepEqual(fixture.owner.checkpoints.map(c => c.id), ['0123abcd', '89abcdef', 'aabbccdd']);
  assert.deepEqual(fixture.foreign.checkpoints.map(c => c.id), ['deadbeef']);
  assert.deepEqual(fixture.owner.checkpoints.map(c => c.diagnostics.slice(2)),
    [[], ['legacy_messages_missing'], ['legacy_message_count_mismatch']]);
  const sources = new Map(fixture.files.map(f => [f.path, f.bytes]));
  for (const scope of [fixture.owner, fixture.foreign]) {
    for (const row of scope.checkpoints) {
      assert.deepEqual(row.diagnostics.slice(0, 2), ['legacy_operation_chain_unverified', 'legacy_file_association_missing']);
      for (const source of ['meta', 'messages']) {
        const bytes = sources.get('checkpoints/' + row.id + '/' + source + '.json');
        if (!bytes) {
          assert.equal(row.id + '/' + source, '89abcdef/messages');
          assert.equal(row.source_sha256.messages, null);
          continue;
        }
        assert(bytes.includes('\r\n') && !bytes.toString().endsWith('\n'));
        assert(bytes.every(byte => byte < 128));
        assert.equal(row.source_sha256[source], createHash('sha256').update(bytes).digest('hex'));
        if (source === 'meta') assert.equal(JSON.parse(bytes).session_id, scope.session_id);
        else assert(JSON.parse(bytes)[0].content.includes('正文 😀'));
      }
    }
  }
  assert.equal(JSON.parse(sources.get('checkpoints/bad00bad/meta.json')).id, 'f0f0f0f0');
  verifyLegacyViews(fixture, observations());
});

test('a native-only bridge or omitted cold inspection can never pass', () => {
  const old = observations();
  for (const phase of Object.values(old)) for (const snapshot of Object.values(phase)) delete snapshot.legacy;
  assert.throws(() => verifyLegacyViews(fixture, old), /missing legacy diagnostics .*missing_native_ledger/);
  const events = observations();
  delete events.restart.foreign;
  assert.throws(() => verifyLegacyViews(fixture, events), /restart.*foreign.*missing getRecovery/);
});

test('cross-session rows, reordered checkpoints and wrong owners are detected', () => {
  const events = observations(), owner = events.repeat.owner.legacy;
  owner.checkpoints.push(events.live.foreign.legacy.checkpoints[0]);
  assert.throws(() => verifyLegacyViews(fixture, events), /session isolation/);
  owner.checkpoints.pop();
  owner.checkpoints.reverse();
  assert.throws(() => verifyLegacyViews(fixture, events), /ordering/);
  owner.session_id = 'session-two';
  assert.throws(() => verifyLegacyViews(fixture, events), /wrong legacy session/);
});

test('unexpected data, source digest changes and missing diagnostics fail the verifier', () => {
  for (const mutate of [row => { row.source_sha256.meta = '0'.repeat(64); },
    row => { row.diagnostics.pop(); }, row => { row.private_path = 'unknown'; }]) {
    const events = observations();
    mutate(events.restart.owner.legacy.checkpoints[0]);
    assert.throws(() => verifyLegacyViews(fixture, events), /digest, fields or diagnostics/);
  }
  const events = observations();
  events.live.owner.disclosure = JSON.parse(fixture.files[1].bytes)[0].content;
  assert.throws(() => verifyLegacyViews(fixture, events), /private legacy text/);
});

test('neither native nor legacy recovery may gain an untrusted rollback path', () => {
  for (const mutate of [s => { s.summary.can_redo = true; }, s => { s.available = true; },
    s => { s.checkpoints.push({id:'deadbeef'}); }, s => { s.legacy.recoverable = true; },
    s => { s.legacy.checkpoints[0].recoverable = true; }]) {
    const events = observations();
    mutate(events.restart.foreign);
    assert.throws(() => verifyLegacyViews(fixture, events), /eligibility/);
  }
});

test('wrong executable digest fails before creating a directory or starting the bridge', () => {
  const script = fileURLToPath(new URL('./rust-recovery-legacy-smoke.mjs', import.meta.url));
  const result = spawnSync(process.execPath, [script, process.execPath, '0'.repeat(64), process.cwd()],
    {encoding:'utf8', windowsHide:true});
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Executable SHA-256 mismatch/);
});
