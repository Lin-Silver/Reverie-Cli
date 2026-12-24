import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, writeFileSync, statSync, symlinkSync, rmSync, readFileSync, chmodSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { finished } from 'node:stream/promises';
import { test } from 'node:test';
import { createPackage } from '@electron/asar';
import { isPackagePathLocal, normalizeLinuxPayload, offlineElectronDownload, stageLinuxIconFile } from './package-validation.mjs';
import { assertPackageTarget, verifyBundledKernel } from './package-kernel.mjs';

test('package paths accept the release directory itself and keep sibling paths outside the boundary', () => {
  const ui = path.resolve('project', 'ReverieCli-ui');
  for (const relative of ['release', 'release/validation', '../.runtime', '../.runtime/packages']) {
    assert.equal(isPackagePathLocal(ui, path.resolve(ui, relative)), true, relative);
  }
  for (const relative of ['release-other', '../.runtime-other', 'release/../../outside', '..']) {
    assert.equal(isPackagePathLocal(ui, path.resolve(ui, relative)), false, relative);
  }
});

test('a nested output path cannot escape through a release or runtime link', t => {
  const temporary = mkdtempSync(path.join(tmpdir(), 'riu-path-'));
  t.after(() => rmSync(temporary, { recursive: true, force: true }));
  const ui = path.join(temporary, 'project', 'ReverieCli-ui');
  const outside = path.join(temporary, 'outside');
  const runtime = path.join(temporary, 'project', '.runtime');
  for (const dir of [ui, outside, runtime]) mkdirSync(dir, { recursive: true });
  for (const link of [path.join(ui, 'release'), path.join(runtime, 'nested')]) {
    symlinkSync(outside, link, process.platform === 'win32' ? 'junction' : 'dir');
    assert.equal(isPackagePathLocal(ui, path.join(link, 'new', 'package')), false);
  }
  assert.equal(isPackagePathLocal(ui, path.join(runtime, 'new', 'package')), true);
});

test('native package targets are limited to the four supported builds', () => {
  for (const [platform, arch] of [['win32', 'x64'], ['linux', 'x64'], ['darwin', 'x64'], ['darwin', 'arm64']]) {
    assert.doesNotThrow(() => assertPackageTarget(platform, arch));
  }
  for (const [platform, arch] of [['win32', 'arm64'], ['linux', 'arm64'], ['darwin', 'ia32'], ['freebsd', 'x64']]) {
    assert.throws(() => assertPackageTarget(platform, arch), /Unsupported native package target/);
  }
});

test('offline packaging passes the exact pinned Electron checksum for each target', t => {
  const ui = mkdtempSync(path.join(tmpdir(), 'rv-electron-'));
  t.after(() => rmSync(ui, { recursive: true, force: true }));
  const electron = path.join(ui, 'node_modules', 'electron');
  const metadata = { devDependencies: { electron: '41.2.1' } };
  mkdirSync(electron, { recursive: true });
  writeFileSync(path.join(electron, 'package.json'), JSON.stringify({ version: '41.2.1' }));
  const checksum = '9'.repeat(64);
  const filename = 'electron-v41.2.1-win32-x64.zip';
  writeFileSync(path.join(electron, 'checksums.json'), JSON.stringify({ [filename]: checksum }));
  assert.deepEqual(offlineElectronDownload(ui, metadata, 'win32', 'x64'), { force: false, checksums: { [filename]: checksum } });
  assert.throws(() => offlineElectronDownload(ui, metadata, 'darwin', 'x64'), /Missing pinned Electron checksum/);
  writeFileSync(path.join(electron, 'checksums.json'), JSON.stringify({ [filename]: 'bad' }));
  assert.throws(() => offlineElectronDownload(ui, metadata, 'win32', 'x64'), /Missing pinned Electron checksum/);
  metadata.devDependencies.electron = '41.2.2';
  assert.throws(() => offlineElectronDownload(ui, metadata, 'win32', 'x64'), /differs from the package pin/);
});

test('an installer or portable payload must match its ASAR, platform, version and actual Rust bytes', async t => {
  const temp = mkdtempSync(path.join(tmpdir(), 'rv-archive-'));
  t.after(() => rmSync(temp, { recursive: true, force: true }));
  const source = path.join(temp, 'source');
  const app = path.join(temp, 'unpacked');
  const resources = path.join(app, 'resources');
  const dist = path.join(source, 'dist-electron');
  mkdirSync(resources, { recursive: true });
  mkdirSync(dist, { recursive: true });
  const target = { platform: 'win32', arch: 'x64', version: '3.0.0-dev' };
  const build = { ...target, source_sha: 'a'.repeat(40), source_dirty: true };
  const kernel = { ...target, implementation: 'rust', schema: 'reverie.kernel.v1', bridge_protocol: 'sdk-bridge.v1' };
  const bytes = Buffer.from('fixture');
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  const stamp = { schema: 'reverie.kernel-build.v1', kernel, source_sha: build.source_sha,
    source_dirty: true, sha256, size: bytes.length };
  const record = path.join(app, 'reverie-kernel-build.json');
  const binary = path.join(app, 'reverie.exe');
  writeFileSync(binary, bytes);
  writeFileSync(record, JSON.stringify(stamp));
  writeFileSync(path.join(source, 'package.json'), JSON.stringify({ version: target.version }));
  writeFileSync(path.join(dist, 'reverie-build.json'), JSON.stringify(build));
  writeFileSync(path.join(dist, 'reverie-trusted-kernels.json'), JSON.stringify({
    schema: 'reverie.trusted-kernels.v1', kernels: [{ ...kernel, sha256 }],
  }));
  await finished(await createPackage(source, path.join(resources, 'app.asar')));
  assert.equal(verifyBundledKernel(app, target).sha256, sha256);
  assert.throws(() => verifyBundledKernel(app, { ...target, version: '3.0.0' }), /version/);
  for (const bad of [{ source_sha: 'c'.repeat(40) }, { source_dirty: false }, { size: 1 },
    { kernel: { ...kernel, arch: 'arm64' } }, { kernel: { ...kernel, implementation: 'python' } },
    { kernel: { ...kernel, bridge_protocol: 'old' } }, { kernel: { ...kernel, platform: 'linux' } }]) {
    writeFileSync(record, JSON.stringify({ ...stamp, ...bad }));
    assert.throws(() => verifyBundledKernel(app, target));
  }
  writeFileSync(record, JSON.stringify(stamp));
  const changed = Buffer.alloc(bytes.length);
  writeFileSync(binary, changed);
  assert.throws(() => verifyBundledKernel(app, target), /bytes differ/);
  writeFileSync(record, JSON.stringify({ ...stamp, sha256: createHash('sha256').update(changed).digest('hex') }));
  assert.throws(() => verifyBundledKernel(app, target), /trusted kernel/);
});

test('the separately installed Linux icon is readable without changing a private-mode source', { skip: process.platform === 'win32' }, () => {
  const temporary = mkdtempSync(path.join(tmpdir(), 'riu-icon-mode-'));
  try {
    const source = path.join(temporary, 'source icon.png');
    writeFileSync(source, 'icon bytes', { mode: 0o600 });
    const target = stageLinuxIconFile(source, path.join(temporary, 'package with spaces'));
    assert.equal(statSync(target).mode & 0o777, 0o644);
    assert.equal(statSync(source).mode & 0o777, 0o600);
    assert.equal(readFileSync(target, 'utf8'), readFileSync(source, 'utf8'));
    assert.notEqual(target, source);
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
});

test('a restrictive build umask does not make installed code unreadable to other users', { skip: process.platform === 'win32' }, () => {
  const temporary = mkdtempSync(path.join(tmpdir(), 'riu-package-mode-'));
  try {
    const payload = path.join(temporary, 'payload');
    mkdirSync(payload, { mode: 0o700 });
    mkdirSync(path.join(payload, 'resources'), { mode: 0o700 });
    writeFileSync(path.join(payload, 'resources/app.asar'), 'code', { mode: 0o600 });
    writeFileSync(path.join(payload, 'ReverieUI'), 'executable', { mode: 0o700 });
    const outside = path.join(temporary, 'outside');
    writeFileSync(outside, 'private', { mode: 0o600 });
    symlinkSync(outside, path.join(payload, 'external'));
    normalizeLinuxPayload(payload);
    const mode = p => statSync(p).mode & 0o777;
    assert.equal(mode(payload), 0o755);
    assert.equal(mode(path.join(payload, 'resources')), 0o755);
    assert.equal(mode(path.join(payload, 'resources/app.asar')), 0o644);
    assert.equal(mode(path.join(payload, 'ReverieUI')), 0o755);
    assert.equal(mode(outside), 0o600);
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
});

test('the Linux distribution command always normalizes payload permissions before packaging', () => {
  const manifest = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  assert.match(manifest.scripts['dist:linux'], /scripts\/package-validation\.mjs/);
});

test('the Debian package declares graphics and audio libraries required by Electron', () => {
  const manifest = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  assert.ok(manifest.build.deb.depends.includes('libgbm1'));
  // Debian 13's libasound2t64 provides libasound2; older systems use libasound2.
  assert.ok(manifest.build.deb.depends.includes('libasound2'));
  assert.ok(manifest.build.deb.depends.includes('libgl1'));
  assert.ok(manifest.build.deb.depends.includes('libgtk-3-0'));
});

// The Linux launcher and executable differ only in case, unlike macOS bundles.
test('the Linux desktop launcher resolves its real directory when invoked through an installed symlink', { skip: process.platform !== 'linux' }, () => {
  const temporary = mkdtempSync(path.join(tmpdir(), 'riu-launcher-link-'));
  try {
    const app = path.join(temporary, 'opt', 'Reverie');
    const bin = path.join(temporary, 'usr', 'bin');
    const workingDirectory = path.join(temporary, 'working directory');
    mkdirSync(app, { recursive: true });
    mkdirSync(bin, { recursive: true });
    mkdirSync(workingDirectory);
    const launcher = path.join(app, 'reverieui');
    writeFileSync(launcher, readFileSync(new URL('../build/launchers/reverieui', import.meta.url)), { mode: 0o755 });
    const gui = path.join(app, 'ReverieUI');
    writeFileSync(gui, '#!/bin/sh\nprintf "GUI_PATH=<%s>\\n" "$0"\nprintf "GUI_ARG=<%s>\\n" "$@"\n');
    chmodSync(gui, 0o755);
    const installedLauncher = path.join(bin, 'reverieui');
    symlinkSync(launcher, installedLauncher);

    const output = execFileSync('/bin/sh', [installedLauncher, '--smoke-flag'], {
      cwd: workingDirectory,
      encoding: 'utf8',
    });
    assert.equal(output, [
      `GUI_PATH=<${gui}>`,
      'GUI_ARG=<--project>',
      `GUI_ARG=<${workingDirectory}>`,
      'GUI_ARG=<--smoke-flag>',
      '',
    ].join('\n'));
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
});
