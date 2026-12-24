import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {fileURLToPath} from 'node:url';
import {freezeRecoveryCandidate, recoveryCandidate} from './rust-recovery-candidate.mjs';

const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const wrong = '0'.repeat(64);
const skill = 'builtin_skills/reverie-motion/SKILL.md';
const manifest = 'runtime-resource-manifest.json';

function fixture(t) {
  const tmp = fs.mkdtempSync(path.join(process.env.REVERIE_TEST_TEMP || os.tmpdir(), 'rv-p08-'));
  t.after(() => fs.rmSync(tmp, {recursive:true, force:true}));
  const release = path.join(tmp, 'release'), candidate = path.join(tmp, 'candidate');
  fs.mkdirSync(path.dirname(path.join(release, skill)), {recursive:true});
  fs.writeFileSync(path.join(release, 'reverie.exe'), 'fixture');
  fs.writeFileSync(path.join(release, skill), 'original');
  fs.writeFileSync(path.join(release, 'builtin_skills/reverie-builtin-skills.json'), '["reverie-motion/SKILL.md"]');
  const receipt = freezeRecoveryCandidate(release, candidate, sha('fixture'));
  const args = ['--verified-candidate', receipt.executable_sha256, receipt.runtime_manifest_sha256];
  return {tmp, release, candidate, receipt, args};
}

test('recovery preserves the pinned default SHA and 80-record legacy gate', t => {
  const {candidate, receipt} = fixture(t);
  const exe = receipt.executable_sha256;
  assert.throws(() => recoveryCandidate(candidate, wrong, []));
  assert.throws(() => recoveryCandidate(candidate, exe, []));
  fs.writeFileSync(path.join(candidate, manifest), JSON.stringify({records:Array(80).fill({})}));
  assert.equal(recoveryCandidate(candidate, exe, []).resources.records.length, 80);
});

test('verified recovery binds the complete release and the same seed for refresh', t => {
  const {tmp, candidate, release, args, receipt} = fixture(t);
  const verified = recoveryCandidate(candidate, wrong, args);
  assert.equal(verified.evidence.resource_count, 2);
  assert.equal(verified.evidence.runtime_manifest_sha256, receipt.runtime_manifest_sha256);
  verified.verifyStaged(release);
  verified.verifySeed({...verified.evidence, ...receipt});
  assert.throws(() => verified.verifySeed({...receipt, executable_sha256:wrong}), /seed executable/);
  assert.throws(() => verified.verifySeed({...receipt, runtime_manifest_sha256:wrong}), /seed resources/);
  assert.throws(() => freezeRecoveryCandidate(release, path.join(tmp, 'bad'), wrong), /Wrong recovery executable/);
  assert(!fs.existsSync(path.join(tmp, 'bad')));
  assert.throws(() => freezeRecoveryCandidate(release, candidate, receipt.executable_sha256), /EEXIST/);
  fs.writeFileSync(path.join(release, skill), 'modified');
  assert.throws(() => verified.verifyStaged(release), /resource list or bytes differ/);
});

test('wrong or incomplete external digests and changed candidate files cannot pass', t => {
  const {candidate, args} = fixture(t);
  const check = (...options) => recoveryCandidate(candidate, wrong, options);
  assert.throws(() => check(args[0], args[1]), /Use --verified-candidate/);
  assert.throws(() => check(args[0], wrong, args[2]), /candidate identity/);
  assert.throws(() => check(args[0], args[1], wrong), /resource manifest/);
  fs.writeFileSync(path.join(candidate, skill), 'replaced');
  assert.throws(() => check(...args), /resource list or bytes differ/);
  fs.writeFileSync(path.join(candidate, skill), 'original');
  fs.writeFileSync(path.join(candidate, 'reverie.exe'), 'other');
  assert.throws(() => check(...args), /Wrong recovery executable/);
});

test('even a rehashed manifest cannot omit files or substitute outside paths', t => {
  const {candidate, args, receipt} = fixture(t);
  const file = path.join(candidate, manifest);
  const {records} = JSON.parse(fs.readFileSync(file));
  for (const invalid of [records.slice(1), [...records, records[0]], [{...records[0], path:'../other'}, records[1]]]) {
    const bytes = JSON.stringify({records:invalid});
    fs.writeFileSync(file, bytes);
    fs.writeFileSync(path.join(candidate, 'identity.json'), JSON.stringify({...receipt, runtime_manifest_sha256:sha(bytes)}));
    assert.throws(() => recoveryCandidate(candidate, wrong, [args[0], args[1], sha(bytes)]), /resource list or bytes differ/);
  }
});

test('Electron and TUI entrypoints reject bad external digests before launching a runtime', t => {
  const {tmp, candidate, args} = fixture(t);
  const dest = path.join(tmp, 'must-not-exist');
  fs.writeFileSync(path.join(tmp, 'inputs.json'), '{}');
  for (const [file, positional] of [
    ['rust-recovery-electron-smoke.mjs', [candidate, dest]],
    ['rust-recovery-tui-smoke.mjs', [path.join(candidate, 'reverie.exe'), tmp, dest]],
    ['rust-recovery-session-refresh-electron-smoke.mjs', [tmp, candidate, dest]],
  ]) {
    for (const [options, failure] of [
      [[args[0], wrong, args[2]], /Wrong recovery candidate identity/],
      [[args[0], args[1], wrong], /Wrong recovery resource manifest/],
    ]) {
      const result = spawnSync(process.execPath, [fileURLToPath(new URL(file, import.meta.url)), ...positional, ...options],
        {encoding:'utf8', windowsHide:true, timeout:10000});
      assert.equal(result.status, 1);
      assert.match(result.stderr, failure);
      assert(!fs.existsSync(dest));
    }
  }
});
