import {test} from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import {checkOrtFiles, verifiedOrtInputs} from './ort-files.mjs';

const files = {
  'libonnxruntime.dylib':'83973572676032b4ba9418afed0b51f45599d35bb4e4628ca8ae1954c8362e31',
  LICENSE:'c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674',
  'ThirdPartyNotices.txt':'c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622',
};

test('every pinned library, license and notice is mandatory, including after copying', () => {
  checkOrtFiles('osx-arm64', files);
  for (const name of Object.keys(files)) {
    assert.throws(() => checkOrtFiles('osx-arm64', {...files, [name]:'0'.repeat(64)}), /SHA-256 mismatch/);
    const missing = {...files};
    delete missing[name];
    assert.throws(() => checkOrtFiles('osx-arm64', missing), /file set mismatch/);
  }
  assert.throws(() => checkOrtFiles('osx-arm64', {...files, 'extra.dylib':files['libonnxruntime.dylib']}), /file set mismatch/);
  assert.throws(() => checkOrtFiles('win-x64', files), /file set mismatch/);
  assert.throws(() => checkOrtFiles('linux-x64', files), /file set mismatch/);
});

test('the fixed NuGet does not certify Intel macOS or an unknown target', async () => {
  for (const id of ['osx-x64', 'other', '__proto__']) {
    assert.throws(() => checkOrtFiles(id, files), /unsupported/);
    await assert.rejects(verifiedOrtInputs('nonexistent', id), /unsupported/);
  }
});

test('reject wrong extracted bytes and misplaced license files without model downloads', async t => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'rv-ort-'));
  t.after(() => fs.rm(root, {recursive:true, force:true}));
  const native = path.join(root, 'runtimes/osx-arm64/native');
  await fs.mkdir(native, {recursive:true});
  await fs.writeFile(path.join(native, 'libonnxruntime.dylib'), 'wrong native library');
  await fs.writeFile(path.join(root, 'LICENSE'), 'fixture');
  await fs.writeFile(path.join(native, 'ThirdPartyNotices.txt'), 'wrong location');
  await assert.rejects(verifiedOrtInputs(root, 'osx-arm64'), /file set mismatch/);
  await fs.rename(path.join(native, 'ThirdPartyNotices.txt'), path.join(root, 'ThirdPartyNotices.txt'));
  await assert.rejects(verifiedOrtInputs(root, 'osx-arm64'), /SHA-256 mismatch/);
});
