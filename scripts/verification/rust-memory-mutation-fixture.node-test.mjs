import assert from 'node:assert/strict';
import {spawn, spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {once} from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {fileURLToPath} from 'node:url';
import {syntheticRecord} from './rust-memory-mutation-fixture.mjs';
import {freezeRecoveryCandidate} from './rust-recovery-candidate.mjs';

const local = name => fileURLToPath(new URL(name, import.meta.url));
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const wrong = '0'.repeat(64);
function temporary(t) {
  const dir = fs.mkdtempSync(path.join(process.env.REVERIE_TEST_TEMP || os.tmpdir(), 'rv-memory-'));
  t.after(() => fs.rmSync(dir, {recursive:true, force:true}));
  return dir;
}

test('synthetic Memory records use the canonical project identity and preserve source text', t => {
  const project = temporary(t), nested = path.join(project, '项目');
  fs.mkdirSync(nested);
  const a = syntheticRecord(project), b = syntheticRecord(nested);
  assert.notEqual(a.id, b.id);
  assert.notEqual(a.metadata.workspace_id, b.metadata.workspace_id);
  const canonical = fs.realpathSync.native(project).replaceAll('\\', '/').toLowerCase();
  assert.equal(a.metadata.workspace_id, createHash('sha1').update(canonical).digest('hex').slice(0, 16));
  assert.equal(a.metadata.workspace_id, syntheticRecord(path.join(nested, '..')).metadata.workspace_id);
  assert.equal(a.content, 'Original GUI management source 中😀');
  assert.deepEqual(a.evidence, [{original:'  exact evidence\r\n中😀  '}]);
});

for (const mode of ['electron', 'tui']) {
  test(mode + ' rejects unrelated release bytes and old Memory input before starting the application', t => {
    const tmp = temporary(t), release = path.join(tmp, 'release'), candidate = path.join(tmp, 'candidate');
    const output = path.join(tmp, 'output'), prior = path.join(tmp, 'old-input');
    const script = local('rust-memory-mutation-' + mode + '-smoke.mjs');
    fs.mkdirSync(path.join(release, 'builtin_skills/reverie-motion'), {recursive:true});
    fs.writeFileSync(path.join(release, 'reverie.exe'), 'fixture');
    fs.writeFileSync(path.join(release, 'builtin_skills/reverie-motion/SKILL.md'), 'original');
    fs.writeFileSync(path.join(release, 'builtin_skills/reverie-builtin-skills.json'), '["reverie-motion/SKILL.md"]');
    const receipt = freezeRecoveryCandidate(release, candidate, sha256('fixture'));
    const inputs = mode === 'electron' ? [candidate, tmp, output] : [path.join(candidate, 'reverie.exe'), '--fresh', output];
    const args = ['--verified-candidate', receipt.executable_sha256, receipt.runtime_manifest_sha256];
    const reject = (params, expected) => {
      const r = spawnSync(process.execPath, [script, ...params], {encoding:'utf8', windowsHide:true, timeout:30000});
      assert.ifError(r.error);
      assert.notEqual(r.status, 0);
      assert.match(r.stderr, expected);
      assert(!fs.existsSync(output));
    };
    reject([...inputs, args[0], wrong, args[2]], /Wrong recovery candidate identity/);
    reject([...inputs, args[0], args[1], wrong], /Wrong recovery resource manifest/);
    reject(mode === 'electron' ? [...inputs, prior, ...args] : [inputs[0], prior, output, ...args], /Verified runs require/);
    fs.writeFileSync(path.join(candidate, 'reverie.exe'), 'modified');
    reject([...inputs, ...args], /Wrong recovery executable/);
  });
}

test('PowerShell holds the existing Memory byte-range lock until explicit release', {skip:process.platform !== 'win32'}, async t => {
  const tmp = temporary(t), memory = path.join(tmp, 'memory'), target = path.join(memory, '.rust-3.0.lock');
  fs.mkdirSync(memory);
  fs.writeFileSync(target, 'unchanged');
  const args = ['-NoProfile', '-File', local('hold-memory-lock.ps1')];
  const attempt = file => {
    const r = spawnSync('powershell.exe', [...args, file], {encoding:'utf8', input:'release\n', windowsHide:true, timeout:30000});
    assert.ifError(r.error);
    return r;
  };
  const holder = spawn('powershell.exe', [...args, target], {windowsHide:true, timeout:60000});
  const close = once(holder, 'close');
  let stderr = '';
  holder.stderr.setEncoding('utf8').on('data', x => {stderr += x;});
  try {
    const acquired = await Promise.race([once(holder.stdout, 'data'), close.then(() => [stderr])]);
    assert.equal(String(acquired[0]).trim(), 'ACQUIRED');
    const denied = attempt(target);
    assert.notEqual(denied.status, 0);
    assert.doesNotMatch(denied.stdout, /ACQUIRED/);
  } finally {
    holder.stdin.end('release\n');
    assert.deepEqual(await close, [0, null], stderr);
  }
  const ok = attempt(target);
  assert.equal(ok.status, 0, ok.stderr);
  assert.equal(ok.stdout.trim(), 'ACQUIRED');
  assert.equal(fs.readFileSync(target, 'utf8'), 'unchanged');
  const other = path.join(memory, 'wrong.lock');
  fs.writeFileSync(other, 'other');
  const invalid = attempt(other);
  assert.notEqual(invalid.status, 0);
  assert.doesNotMatch(invalid.stdout, /ACQUIRED/);
  assert.equal(fs.readFileSync(other, 'utf8'), 'other');
});
