// SHA-256 of entries inside the pinned Microsoft.ML.OnnxRuntime 1.31.0 NuGet.
// Change these together with the package pin, never from an unverified extraction.
import fs from 'node:fs/promises';
import path from 'node:path';
import {createReadStream} from 'node:fs';
import {createHash} from 'node:crypto';

const notices = {
  LICENSE: 'c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674',
  'ThirdPartyNotices.txt': 'c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622',
};
const nativeFiles = {
  'win-x64': {
    'onnxruntime.dll': '0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c',
    'onnxruntime.lib': '8022d994b1abb84d4b8b25e37937dfa921ef1e2a2ebba66f5a9af1f8433fa05c',
    'onnxruntime_providers_shared.dll': 'e45d471ea2a842b268c51291b96d53568b0dae10807f43d1fb7dc0eb84e83723',
    'onnxruntime_providers_shared.lib': '04e1ee653cbefa7ed5dd342747484d20422463710577bdc597d2b323d332bcee',
  },
  'linux-x64': {
    'libonnxruntime.so': '469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e',
    'libonnxruntime_providers_shared.so': '086ec1d5388f64153d9c63470d126693db9a182c8ce236d3a1119068471b8a0d',
  },
  'osx-arm64': {
    'libonnxruntime.dylib': '83973572676032b4ba9418afed0b51f45599d35bb4e4628ca8ae1954c8362e31',
  },
};

function nativePins(runtimeId) {
  if (!Object.hasOwn(nativeFiles, runtimeId)) {
    throw Error('ORT target unsupported: ' + runtimeId + '. Intel Mac requires the separately verified source build.');
  }
  return nativeFiles[runtimeId];
}

function checkNames(expected, names) {
  if (names.length !== Object.keys(expected).length || names.some(name => !Object.hasOwn(expected, name))) {
    throw Error('ORT file set mismatch: ' + names.join(', '));
  }
}

export function checkPinnedOrtFiles(expected, hashes) {
  checkNames(expected, Object.keys(hashes));
  for (const [name, sha256] of Object.entries(expected)) {
    if (hashes[name] !== sha256) throw Error('ORT SHA-256 mismatch: ' + name);
  }
}

export function checkOrtFiles(runtimeId, hashes) {
  checkPinnedOrtFiles({...nativePins(runtimeId), ...notices}, hashes);
}

// Authenticate the extracted payload before any model downloads. Do not trust
// an arbitrary directory just because a separate .nupkg has the correct hash.
export async function verifiedOrtInputs(extracted, runtimeId) {
  const native = nativePins(runtimeId);
  let directory = extracted;
  for (const part of ['', 'runtimes', runtimeId, 'native']) {
    directory = path.join(directory, part);
    if (!(await fs.lstat(directory)).isDirectory()) throw Error('ORT directory mismatch: ' + part);
  }
  checkNames(native, await fs.readdir(directory));
  checkNames(notices, (await fs.readdir(extracted)).filter(name => /license|notice/i.test(name)));
  const files = [];
  const hashes = {};
  for (const name of [...Object.keys(native), ...Object.keys(notices)]) {
    const notice = Object.hasOwn(notices, name);
    const source = path.join(notice ? extracted : directory, name);
    if (!(await fs.lstat(source)).isFile()) throw Error('ORT regular file mismatch: ' + name);
    const hash = createHash('sha256');
    for await (const bytes of createReadStream(source)) hash.update(bytes);
    hashes[name] = hash.digest('hex');
    files.push({name, source, target:notice ? 'licenses/ort-' + name : 'runtime/' + name});
  }
  checkOrtFiles(runtimeId, hashes);
  return files;
}
