import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {verifySource, verifyStandalone} from './rust-packaged-kernel-manifest-smoke.mjs';

const commit = 'a'.repeat(40);
const digest = 'b'.repeat(64);
const desktop = {source_sha: commit, source_dirty: false};
const kernel = {schema: 'reverie.kernel-build.v1', source_sha: commit, source_dirty: false, sha256: digest, size: 42};

test('accepts the same clean source and matching kernel bytes', () => {
  assert.doesNotThrow(() => verifySource(desktop, kernel, commit, digest, 42));
});

test('the independent CLI must be a distinct regular file with the same bytes as the packaged kernel', t => {
  const root = fs.mkdtempSync(path.join(tmpdir(), 'reverie-standalone-'));
  t.after(() => fs.rmSync(root, {recursive:true, force:true}));
  const binary = path.join(root, 'kernel');
  const standalone = path.join(root, 'cli');
  const bytes = Buffer.from('original');
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  fs.writeFileSync(binary, bytes);
  fs.writeFileSync(standalone, bytes);
  const bundled = {binary, sha256, size:bytes.length};
  assert.deepEqual(verifyStandalone(standalone, bundled), {path:standalone, sha256, size:bytes.length});
  assert.throws(() => verifyStandalone(binary, bundled), /distinct/);
  assert.throws(() => verifyStandalone(root, bundled), /regular file/);
  fs.writeFileSync(standalone, 'modified');
  assert.throws(() => verifyStandalone(standalone, bundled), /bytes differ/);
  fs.writeFileSync(standalone, 'short');
  assert.throws(() => verifyStandalone(standalone, bundled), /size differs/);
});

test('rejects identical release versions incorrectly paired across source commits', () => {
  assert.throws(() => verifySource(desktop, {...kernel, source_sha: 'c'.repeat(40)}, commit, digest, 42), /kernel does not match/);
  assert.throws(() => verifySource({...desktop, source_sha: 'c'.repeat(40)}, kernel, commit, digest, 42), /Desktop bundle does not match/);
});

test('rejects source state not proven clean', () => {
  assert.throws(() => verifySource({...desktop, source_dirty: true}, kernel, commit, digest, 42), /source was not clean/);
  assert.throws(() => verifySource(desktop, {...kernel, source_dirty: null}, commit, digest, 42), /source was not clean/);
});

test('rejects tampered kernel bytes, size and abbreviated source identities', () => {
  assert.throws(() => verifySource(desktop, kernel, commit, 'c'.repeat(64), 42), /bytes differ/);
  assert.throws(() => verifySource(desktop, kernel, commit, digest, 43), /size differs/);
  assert.throws(() => verifySource(desktop, kernel, commit.slice(0, 8), digest, 42), /full source commit/);
});
