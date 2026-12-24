// A validation artifact must contain the Rust binary built for this desktop, not an independent CLI.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {portableBuildId} from '../../ReverieCli-ui/scripts/build-portable-hash.mjs';
import {verifySource} from './rust-packaged-kernel-manifest-smoke.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const ui = path.join(root, 'ReverieCli-ui');
const evidence = path.join(root, '.runtime/riu-verify');
const require = createRequire(path.join(ui, 'package.json'));
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const nativeTargets = ['windows/x64', 'linux/x64', 'macos/arm64', 'macos/x64'];

function digest(file) {
  const hash = createHash('sha256');
  const fd = fs.openSync(file, 'r');
  try {
    const buffer = Buffer.allocUnsafe(Math.min(fs.fstatSync(fd).size, 1024 * 1024));
    let count;
    while ((count = fs.readSync(fd, buffer)) > 0) hash.update(buffer.subarray(0, count));
    return hash.digest('hex');
  } finally { fs.closeSync(fd); }
}

export function candidate(platform, arch, version, commit) {
  assert(nativeTargets.includes(platform + '/' + arch),
    'Unsupported native RIU target');
  assert.match(version, /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/);
  assert.match(commit, /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/);
  const native = {windows:'win32', linux:'linux', macos:'darwin'}[platform];
  const binary = native === 'win32' ? 'reverie.exe' : 'reverie';
  const variant = arch === 'arm64' ? 'Apple-Silicon' : 'Intel';
  const asset = native === 'darwin' ? 'Reverie-CLI-macOS-' + variant : binary;
  const desktop = [];
  if (native === 'darwin') {
    desktop.push(['Reverie-' + version + '-mac-' + arch + '.dmg', 'Reverie-' + version + '-macOS-' + variant + '.dmg']);
  } else {
    const names = native === 'win32' ? ['Reverie-Setup-' + version + '-x64.exe'] :
      ['AppImage', 'deb'].map(ext => 'Reverie-' + version + '-linux-x64.' + ext);
    for (const name of names) desktop.push([name, name]);
  }
  const manifest = 'reverie-kernel-' + platform + '-' + arch + '.json';
  const portable = native === 'win32' ? 'Reverie-Portable-' + version + '-' + arch + '.exe' : null;
  return {native, arch, version, commit, binary, asset, desktop, manifest, portable};
}

export function installedRoot(directory, target) {
  if (target.native !== 'darwin') return directory;
  const apps = fs.readdirSync(directory, {withFileTypes:true}).filter(file => file.isDirectory() && file.name.endsWith('.app'));
  assert.equal(apps.length, 1, 'Expected exactly one installed app');
  return path.join(directory, apps[0].name, 'Contents');
}

function nonempty(file) {
  const stat = fs.lstatSync(file);
  assert(stat.isFile() && stat.size > 0, 'Expected a nonempty regular file: ' + file);
  return stat.size;
}

export function verifyKernel(target, directory, installed) {
  const {native, arch, version, commit, binary, asset} = target;
  const readDesktop = name => {
    if (!installed) return json(path.join(ui, 'dist-electron', name));
    const archive = path.join(directory, native === 'darwin' ? 'Resources' : 'resources', 'app.asar');
    return JSON.parse(require('@electron/asar').extractFile(archive, 'dist-electron/' + name).toString('utf8'));
  };
  const executable = path.join(directory, binary);
  const size = nonempty(executable);
  const sha256 = digest(executable);
  const stamp = json(path.join(directory, 'reverie-kernel-build.json'));
  const build = readDesktop('reverie-build.json');
  verifySource(build, stamp, commit, sha256, size);
  const kernel = stamp.kernel;
  assert.equal(kernel.schema, 'reverie.kernel.v1');
  assert.equal(kernel.implementation, 'rust');
  assert.equal(kernel.bridge_protocol, 'sdk-bridge.v1');
  for (const entry of [kernel, build]) {
    assert.equal(entry.version, version);
    assert.equal(entry.platform, native);
    assert.equal(entry.arch, arch);
  }
  const trust = readDesktop('reverie-trusted-kernels.json');
  assert.equal(trust.schema, 'reverie.trusted-kernels.v1');
  assert(trust.kernels.some(entry => entry.sha256 === sha256 && entry.version === version &&
    entry.arch === arch && entry.platform === native && entry.bridge_protocol === kernel.bridge_protocol),
  'Desktop trusted kernel does not match the Rust CLI');
  return {schema:'reverie.kernel.release.v1', asset_name:asset, sha256, size, commit, kernel};
}

function identity(file) {
  return {size:nonempty(file), sha256:digest(file)};
}

export function desktopFiles(target, directory) {
  return Object.fromEntries(target.desktop.map(([input, name]) => [name, identity(path.join(directory, input))]));
}

export function verifyAssets(target, assets, record, portableProof, desktop) {
  const expected = [target.asset, target.manifest, ...target.desktop.map(([, name]) => name)];
  if (target.portable) expected.push(target.portable);
  assert(fs.lstatSync(assets).isDirectory(), 'Expected a regular RIU release directory');
  assert.deepEqual(fs.readdirSync(assets).sort(), expected.sort(), 'Unexpected RIU release asset set');
  for (const name of expected) nonempty(path.join(assets, name));
  assert.equal(record.schema, 'reverie.kernel.release.v1');
  assert.equal(record.asset_name, target.asset);
  assert.equal(record.commit, target.commit);
  const kernel = record.kernel;
  assert.equal(kernel.schema, 'reverie.kernel.v1');
  assert.equal(kernel.implementation, 'rust');
  assert.equal(kernel.bridge_protocol, 'sdk-bridge.v1');
  assert.equal(kernel.version, target.version);
  assert.equal(kernel.platform, target.native);
  assert.equal(kernel.arch, target.arch);
  assert.deepEqual(json(path.join(assets, target.manifest)), record, 'Staged and bundled kernel records differ');
  assert.equal(nonempty(path.join(assets, target.asset)), record.size, 'Standalone kernel size differs');
  assert.equal(digest(path.join(assets, target.asset)), record.sha256, 'Standalone kernel bytes differ');
  assert.deepEqual(Object.keys(desktop).sort(), target.desktop.map(([, name]) => name).sort(), 'Unexpected desktop package set');
  for (const [, name] of target.desktop) {
    assert.deepEqual(identity(path.join(assets, name)), desktop[name], 'Desktop package differs from the native build: ' + name);
  }
  if (target.portable) {
    const file = path.join(assets, target.portable);
    assert.equal(portableProof?.passed, true, 'Missing successful portable launch evidence');
    assert.equal(portableProof.asset_name, target.portable);
    assert.equal(portableProof.commit, target.commit);
    assert.equal(portableProof.kernel_sha256, record.sha256, 'Portable kernel differs from the standalone CLI');
    assert.equal(portableProof.size, nonempty(file));
    assert.equal(portableProof.sha256, digest(file), 'Portable launcher bytes differ from the tested copy');
  } else assert.equal(portableProof ?? null, null, 'Unexpected portable launcher');
}

function verifyReceipt(target, assets, proof) {
  assert.equal(proof.schema, 'reverie.riu-digests.v1');
  assert.deepEqual(identity(path.join(assets, target.manifest)), proof.manifest, 'Kernel manifest bytes differ');
  verifyAssets(target, assets, proof.record, proof.portable, proof.desktop);
}

// Download the four candidate artifacts and their independently retained
// receipts into separate directories. This mode never executes their contents.
export function verifyMatrix(directory, version, commit) {
  const targets = nativeTargets.map(pair => candidate(...pair.split('/'), version, commit));
  const suffixes = nativeTargets.map(pair => pair.replace('/', '-') + '-' + commit);
  const expected = suffixes.flatMap(suffix => ['riu-validation-' + suffix, 'riu-digests-' + suffix]);
  assert.deepEqual(fs.readdirSync(directory).sort(), expected.sort(), 'Unexpected native artifact set');
  const programs = {}, manifests = {};
  for (const [index, target] of targets.entries()) {
    const assets = path.join(directory, 'riu-validation-' + suffixes[index]);
    const evidence = path.join(directory, 'riu-digests-' + suffixes[index]);
    assert(fs.lstatSync(evidence).isDirectory(), 'Expected a regular receipt directory');
    assert.deepEqual(fs.readdirSync(evidence), ['digests.json']);
    const file = path.join(evidence, 'digests.json');
    nonempty(file);
    const proof = json(file);
    verifyReceipt(target, assets, proof);
    programs[target.asset] = {size:proof.record.size, sha256:proof.record.sha256};
    Object.assign(programs, proof.desktop);
    if (target.portable) programs[target.portable] = {size:proof.portable.size, sha256:proof.portable.sha256};
    manifests[target.manifest] = proof.manifest;
  }
  assert.equal(Object.keys(programs).length, 10, 'Expected ten distinct programs');
  return {schema:'reverie.riu-matrix.v1', commit, version, programs, manifests};
}

function payloadFiles(directory) {
  assert(fs.lstatSync(directory).isDirectory(), 'Expected a regular payload directory');
  const files = [];
  for (const entry of fs.readdirSync(directory, {recursive:true, withFileTypes:true})) {
    if (entry.isDirectory()) continue;
    assert(entry.isFile(), 'Unexpected payload entry: ' + entry.name);
    files.push(path.relative(directory, path.join(entry.parentPath, entry.name)));
  }
  return files.sort();
}

export async function verifyPortablePayload(unpacked, cache, version, buildId, probe) {
  const {evaluateProbeReport} = require('./electron/view-isolation-probe.ts');
  assert.equal(probe.platform, 'win32');
  const evaluation = evaluateProbeReport(probe, {requirePackaged:true});
  assert.deepEqual(probe.evaluation, evaluation, 'Inconsistent portable probe evaluation');
  assert(evaluation.passed && probe.checks.every(check => check.passed === true), 'Windows portable isolation failed');
  const names = payloadFiles(unpacked);
  for (const required of ['ReverieUI.exe', 'reverie.exe', path.join('resources', 'app.asar')]) {
    assert(names.includes(required), 'Missing unpacked Windows file: ' + required);
  }
  const launcher = fs.readFileSync(path.join(ui, 'scripts/build-portable.mjs'));
  const id = await portableBuildId(unpacked, names.map(name => path.join(unpacked, name)), launcher, version);
  assert.equal(buildId, id, 'Portable build ID differs from the unpacked payload');
  const marker = '.reverie-build-' + id;
  assert.deepEqual(payloadFiles(cache), [...names, marker].sort(), 'Unexpected portable file set');
  assert.equal(fs.readFileSync(path.join(cache, marker), 'utf8'), version + '\n' + id + '\n', 'Invalid portable marker');
  for (const name of names) {
    assert.equal(digest(path.join(cache, name)), digest(path.join(unpacked, name)), 'Portable payload bytes differ: ' + name);
  }
  return names.length;
}

async function stagePortable(target, assets, record) {
  const build = json(path.join(ui, 'build/generated/portable-artifact.json'));
  const filename = process.env.GITHUB_ACTIONS === 'true' ? target.portable : 'Reverie-Portable-' + target.arch + '.exe';
  const input = path.join(root, 'dist', filename);
  assert.equal(build.path, input, 'Unexpected portable build output');
  assert.equal(build.version, target.version);
  const size = nonempty(input);
  const sha256 = digest(input);
  const asset = path.join(assets, target.portable);
  fs.copyFileSync(input, asset, fs.constants.COPYFILE_EXCL);
  // Never launch beside the standalone CLI or reuse a previous extraction.
  const home = fs.mkdtempSync(path.join(evidence, 'portable-home-'));
  const executable = path.join(home, target.portable);
  fs.copyFileSync(asset, executable, fs.constants.COPYFILE_EXCL);
  assert.equal(digest(executable), sha256);
  const isolation = path.join(evidence, 'portable-isolation.json');
  assert(!fs.existsSync(isolation), 'Preserve previous portable evidence');
  execFileSync(executable, ['--riu-isolation-probe', '--riu-probe-report', isolation], {
    cwd:home, windowsHide:true, timeout:300000, stdio:'inherit',
    env:{...process.env, REVERIE_APP_ROOT:path.join(home, 'core'), PORTABLE_EXECUTABLE_DIR:undefined},
  });
  assert.equal(digest(executable), sha256, 'Portable launcher changed during execution');
  const cache = path.join(home, '.reverie/desktop/app-runtime');
  const files = await verifyPortablePayload(path.join(ui, 'release/validation/win-unpacked'), cache,
    target.version, build.buildId, json(isolation));
  const kernelReport = path.join(evidence, 'portable-kernel-source.json');
  execFileSync(process.execPath, [path.join(root, 'scripts/verification/rust-packaged-kernel-manifest-smoke.mjs'),
    path.join(cache, 'ReverieUI.exe'), kernelReport, target.commit, '--standalone', path.join(assets, target.asset)],
    {cwd:home, windowsHide:true, stdio:'inherit', timeout:120000});
  const verified = json(kernelReport);
  assert.equal(verified.passed, true);
  assert.equal(verified.source_verified, true);
  assert.deepEqual(verified.info, record.kernel);
  assert.equal(verified.standalone.sha256, record.sha256);
  assert.equal(verified.sha256, record.sha256);
  const proof = {passed:true, asset_name:target.portable, commit:target.commit, kernel_sha256:verified.sha256,
    size, sha256, files, build_id:build.buildId};
  fs.writeFileSync(path.join(evidence, 'portable.json'), JSON.stringify(proof, null, 2) + '\n', {flag:'wx'});
}

async function stage(target, assets) {
  const directory = path.join(ui, '.kernel', 'reverie-rust');
  const record = verifyKernel(target, directory, false);
  fs.mkdirSync(assets); // Never overlay old validation output.
  const standalone = path.join(assets, target.asset);
  fs.copyFileSync(path.join(directory, target.binary), standalone, fs.constants.COPYFILE_EXCL);
  assert.equal(digest(standalone), record.sha256);
  // Run the actual copied CLI before adding any adjacent assets.
  const smoke = path.join(evidence, 'standalone.json');
  assert(!fs.existsSync(smoke), 'Preserve previous standalone evidence');
  execFileSync(process.execPath, [path.join(root, 'scripts/verification/rust-smoke.mjs'), standalone, smoke],
    {stdio:'inherit', windowsHide:true});
  const proof = json(smoke);
  assert.equal(proof.passed, true);
  assert.equal(proof.executable_sha256, record.sha256);
  assert.deepEqual(proof.kernel_info, record.kernel);
  // Preserve the original clean ready/shutdown contract separately from malformed JSONL probes.
  const home = fs.mkdtempSync(path.join(path.dirname(smoke), 'isolated-'));
  const replies = execFileSync(standalone, ['--sdk-bridge'], {
    input:'{"id":"smoke","action":"shutdown"}\n', timeout:120000, windowsHide:true, encoding:'utf8',
    cwd:home, env:{...process.env, REVERIE_APP_ROOT:path.join(home, 'app')},
  }).trim().split('\n').map(line => JSON.parse(line));
  assert(replies.some(message => message.type === 'ready'));
  assert(replies.some(message => message.type === 'shutdown' && message.id === 'smoke'));
  assert(!replies.some(message => message.type === 'error'));
  for (const [filename, destination] of target.desktop) {
    const input = path.join(ui, 'release/validation', filename);
    nonempty(input);
    fs.copyFileSync(input, path.join(assets, destination), fs.constants.COPYFILE_EXCL);
  }
  if (target.portable) await stagePortable(target, assets, record);
  fs.writeFileSync(path.join(assets, target.manifest), JSON.stringify(record, null, 2) + '\n', {flag:'wx'});
  return record;
}

async function main() {
  const [mode, platform, arch, installedPath] = process.argv.slice(2);
  const version = json(path.join(ui, 'package.json')).version;
  if (mode === 'matrix') {
    assert(platform && arch && installedPath && process.argv.length === 6,
      'Usage: rust-riu-candidate.mjs matrix DOWNLOAD_DIRECTORY COMMIT NEW_REPORT');
    const result = verifyMatrix(platform, version, arch);
    fs.writeFileSync(installedPath, JSON.stringify(result, null, 2) + '\n', {flag:'wx'});
    console.log(JSON.stringify({mode, commit:result.commit, version, programs:Object.keys(result.programs).length}));
    return;
  }
  const target = candidate(platform, arch, version, process.env.GITHUB_SHA);
  assert.equal(target.native, process.platform);
  assert.equal(target.arch, process.arch);
  const assets = path.join(root, 'release-assets');
  const file = path.join(evidence, 'digests.json');
  assert(['stage', 'installed', 'recheck'].includes(mode));
  let proof;
  if (mode === 'stage') {
    const desktop = desktopFiles(target, path.join(ui, 'release/validation'));
    const record = await stage(target, assets);
    proof = {schema:'reverie.riu-digests.v1', record, desktop, manifest:identity(path.join(assets, target.manifest)),
      portable:target.portable ? json(path.join(evidence, 'portable.json')) : null};
  } else {
    proof = json(file);
    if (mode === 'installed') {
      const directory = installedRoot(installedPath || process.env.RIU_INSTALLED_PACKAGE, target);
      assert.deepEqual(verifyKernel(target, directory, true), proof.record, 'Installed and staged kernel records differ');
    }
  }
  verifyReceipt(target, assets, proof);
  if (mode === 'stage') fs.writeFileSync(file, JSON.stringify(proof, null, 2) + '\n', {flag:'wx'});
  console.log(JSON.stringify({mode, platform, arch, commit:target.commit, sha256:proof.record.sha256, passed:true}));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
