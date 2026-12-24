import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import {verifyBuiltinDistribution} from './rust-builtin-distribution-smoke.mjs';

const manifestName = 'runtime-resource-manifest.json';
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const read = file => {
  assert(fs.lstatSync(file).isFile(), 'Expected a regular candidate file: ' + file);
  return fs.readFileSync(file);
};
const expected = value => {
  assert.match(value, /^[a-f0-9]{64}$/i, 'Expected SHA-256');
  return value.toLowerCase();
};

// Enumerate the trusted release tree independently of the manifest. Never copy a
// path suggested by the manifest before comparing the complete set of records.
function runtimeRecords(directory) {
  const records = [];
  function visit(relative) {
    const target = path.join(directory, relative);
    assert(fs.lstatSync(target).isDirectory(), 'Expected a real resource directory');
    for (const name of fs.readdirSync(target).sort()) {
      const entry = relative + '/' + name;
      const file = path.join(directory, entry);
      if (fs.lstatSync(file).isDirectory()) visit(entry);
      else {
        const bytes = read(file);
        records.push({path:entry, size:bytes.length, sha256:digest(bytes)});
      }
    }
  }
  visit('builtin_skills');
  const entries = verifyBuiltinDistribution(path.join(directory, 'builtin_skills'));
  assert(entries.includes('reverie-motion/SKILL.md'), 'Supported built-in Skill missing');
  const paths = new Set(records.map(record => record.path));
  for (const item of entries) {
    const name = typeof item === 'string' ? item : item.archive;
    assert(paths.has('builtin_skills/' + name), 'Missing registered resource: ' + name);
  }
  return records;
}

function verifyRuntime(directory, executableSha, resources, frozen = false) {
  const files = ['builtin_skills', 'reverie.exe'];
  if (frozen) files.push('identity.json', manifestName);
  assert.deepEqual(fs.readdirSync(directory).sort(), files.sort(), 'Unexpected recovery runtime contents');
  assert.equal(digest(read(path.join(directory, 'reverie.exe'))), executableSha, 'Wrong recovery executable');
  assert.deepEqual(runtimeRecords(directory), resources.records, 'Recovery resource list or bytes differ');
}

// Run once against the separately verified Cargo release. Keep the returned
// digests outside the frozen directory for both subsequent Electron invocations.
export function freezeRecoveryCandidate(release, destination, executableSha) {
  const exe = read(path.join(release, 'reverie.exe'));
  assert.equal(digest(exe), expected(executableSha), 'Wrong recovery executable');
  const resources = {records:runtimeRecords(release)};
  const manifest = JSON.stringify(resources, null, 2) + '\n';
  const identity = {executable_sha256:digest(exe), runtime_manifest_sha256:digest(manifest)};
  fs.mkdirSync(destination);
  fs.writeFileSync(path.join(destination, 'reverie.exe'), exe, {flag:'wx'});
  for (const record of resources.records) {
    const target = path.join(destination, record.path);
    fs.mkdirSync(path.dirname(target), {recursive:true});
    fs.copyFileSync(path.join(release, record.path), target, fs.constants.COPYFILE_EXCL);
  }
  verifyRuntime(destination, identity.executable_sha256, resources);
  fs.writeFileSync(path.join(destination, manifestName), manifest, {flag:'wx'});
  fs.writeFileSync(path.join(destination, 'identity.json'), JSON.stringify(identity, null, 2) + '\n', {flag:'wx'});
  return {...identity, resource_count:resources.records.length};
}

export function recoveryCandidate(directory, legacySha, args) {
  const identityBytes = read(path.join(directory, 'identity.json'));
  const manifest = read(path.join(directory, manifestName));
  const resources = JSON.parse(manifest);
  const identity = JSON.parse(identityBytes);
  const evidence = {candidate_identity_sha256:digest(identityBytes), runtime_manifest_sha256:digest(manifest),
    resource_count:resources.records.length};
  if (!args.length) {
    // The original c07/c08 runs deliberately used different binaries for an
    // existing seed. Preserve their frozen checks when no new inputs are given.
    assert.equal(identity.executable_sha256, legacySha);
    assert.equal(digest(read(path.join(directory, 'reverie.exe'))), legacySha);
    assert.equal(resources.records.length, 80);
  } else {
    assert(args.length === 3 && args[0] === '--verified-candidate',
      'Use --verified-candidate <executable-sha256> <resource-manifest-sha256>');
    assert.equal(identity.executable_sha256, expected(args[1]), 'Wrong recovery candidate identity');
    assert.equal(evidence.runtime_manifest_sha256, expected(args[2]), 'Wrong recovery resource manifest');
    assert.equal(identity.runtime_manifest_sha256, evidence.runtime_manifest_sha256, 'Wrong manifest identity');
    verifyRuntime(directory, identity.executable_sha256, resources, true);
  }
  return {
    identity, resources, evidence,
    verifySeed(inputs) {
      if (!args.length) return;
      assert.equal(inputs.executable_sha256, identity.executable_sha256, 'Recovery seed executable differs');
      assert.equal(inputs.runtime_manifest_sha256, evidence.runtime_manifest_sha256, 'Recovery seed resources differ');
      assert.equal(inputs.candidate_identity_sha256, evidence.candidate_identity_sha256, 'Recovery seed identity differs');
    },
    verifyStaged(release) {
      if (args.length) verifyRuntime(release, identity.executable_sha256, resources);
    },
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [release, destination, executableSha] = process.argv.slice(2);
  assert(process.argv.length === 5, 'Supply the Cargo release directory, a fresh destination and the trusted executable SHA-256');
  console.log(JSON.stringify(freezeRecoveryCandidate(release, destination, executableSha)));
}
