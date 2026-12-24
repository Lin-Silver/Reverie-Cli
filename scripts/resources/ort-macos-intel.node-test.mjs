import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import {checkIntelDylib, checkIntelArchives, verifiedIntelOrtInputs} from './ort-macos-intel.mjs';

const script = fileURLToPath(new URL('./ort-macos-intel.mjs', import.meta.url));
const digest = (bytes, algorithm = 'sha256') => createHash(algorithm).update(bytes).digest('hex');
function temporary(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rv-ort-intel-'));
  t.after(() => fs.rmSync(dir, {recursive:true, force:true}));
  return dir;
}

test('Intel CPU library needs a thin x86_64 dylib with one matching macOS deployment target', () => {
  const header = [0xfeedfacf, 0x01000007, 3, 6, 1, 24, 0, 0];
  const cmd = [0x32, 24, 1, 0x000d0300, 0x000f0000, 0];
  const make = words => {
    const buf = Buffer.alloc(words.length * 4);
    words.forEach((word, i) => buf.writeUInt32LE(word, i * 4));
    return buf;
  };
  const file = make([...header, ...cmd]);
  checkIntelDylib(file, '13.3');
  const legacy = make([...header.slice(0, 5), 16, 0, 0, 0x24, 16, 0x000d0300, 0]);
  checkIntelDylib(legacy, '13.3');
  for (const [offset, invalid] of [[0, 0xcafebabe], [4, 0x0100000c], [12, 2], [16, 2], [20, 0],
    [32, 0x25], [36, 4], [36, 40], [40, 2], [44, 0x000d0301]]) {
    const changed = Buffer.from(file);
    changed.writeUInt32LE(invalid, offset);
    assert.throws(() => checkIntelDylib(changed, '13.3'));
  }
  for (const target of ['14.0', '13.3x', '13', '-1.0']) assert.throws(() => checkIntelDylib(file, target));
  assert.throws(() => checkIntelDylib(file.subarray(0, 40), '13.3'));
  assert.throws(() => checkIntelDylib(make([...header.slice(0, 4), 2, 48, 0, 0, ...cmd, ...cmd]), '13.3'));
});

test('read actual CMake downloads, match upstream hashes and record SHA-256 for each archive', t => {
  const dir = temporary(t);
  const pins = {};
  const names = ['abseil_cpp', 'eigen', 'flatbuffers', 'json', 'microsoft_gsl', 'onnx', 'protobuf', 'protoc_mac_universal', 're2'];
  const cmakeNames = {eigen:'eigen3', json:'nlohmann_json', microsoft_gsl:'gsl', protoc_mac_universal:'protoc_binary'};
  for (const name of names) {
    pins[name] = {url:'https://example.invalid/' + name + '.zip', sha1:digest(name, 'sha1')};
    const id = cmakeNames[name] ?? name;
    const parent = path.join(dir, name === 're2' ? id + '-tmp' : id + '-subbuild/' + id + '-populate-prefix/src');
    fs.mkdirSync(parent, {recursive:true});
    fs.writeFileSync(path.join(parent, name + '.zip'), name);
  }
  const result = checkIntelArchives(dir, pins);
  assert.deepEqual(Object.keys(result).sort(), names);
  for (const name of names) assert.deepEqual(result[name], {...pins[name], sha256:digest(name)});
  const changed = path.join(dir, 're2-tmp/re2.zip');
  fs.writeFileSync(changed, 'bad');
  assert.throws(() => checkIntelArchives(dir, pins), /archive/);
  fs.unlinkSync(changed);
  assert.throws(() => checkIntelArchives(dir, pins), /re2/);
});

test('a local Intel build cannot be imported with an untrusted receipt or partial source', t => {
  const dir = temporary(t);
  const receipt = path.join(dir, 'intel-ort.json');
  const proof = JSON.stringify({version:'1.31.0', source:{commit:'402979a'}, api_version:24});
  fs.writeFileSync(receipt, proof);
  for (const pin of [undefined, '', 'x'.repeat(64), digest('other')]) {
    assert.throws(() => verifiedIntelOrtInputs(receipt, pin), /receipt SHA-256/);
  }
  assert.throws(() => verifiedIntelOrtInputs(receipt, digest(proof)), /Intel ORT/);
});

test('unsupported build hosts fail before reading source or writing outputs', {
  skip:process.platform === 'darwin' && process.arch === 'x64',
}, t => {
  const dir = temporary(t);
  const result = spawnSync(process.execPath, [script, 'build', path.join(dir, 'source'), path.join(dir, 'output'), '13.3'],
    {encoding:'utf8', windowsHide:true, timeout:30000});
  assert.equal(result.status, 1);
  assert.match(result.stderr, /native Intel macOS/);
  assert.deepEqual(fs.readdirSync(dir), []);
});
