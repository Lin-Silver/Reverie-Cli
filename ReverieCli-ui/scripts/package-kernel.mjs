import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstatSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';

const require = createRequire(import.meta.url);

export function assertPackageTarget(platform, arch) {
  assert(['win32/x64', 'linux/x64', 'darwin/arm64', 'darwin/x64'].includes(platform + '/' + arch),
    'Unsupported native package target: ' + platform + '/' + arch);
}

// A development build may come from a dirty checkout. A release still needs
// the separate clean-source check against the externally supplied commit.
export function verifyBundledKernel(directory, { platform, arch, version }) {
  assertPackageTarget(platform, arch);
  const archive = path.join(directory, platform === 'darwin' ? 'Resources' : 'resources', 'app.asar');
  const binary = path.join(directory, platform === 'win32' ? 'reverie.exe' : 'reverie');
  const record = path.join(directory, 'reverie-kernel-build.json');
  for (const file of [archive, binary, record]) {
    const stat = lstatSync(file);
    assert(stat.isFile() && stat.size > 0, 'Expected a regular package file: ' + file);
  }
  const { extractFile } = require('@electron/asar');
  const readArchive = name => JSON.parse(extractFile(archive, name).toString('utf8'));
  const manifestPath = 'dist-electron/reverie-trusted-kernels.json';
  const manifest = readArchive(manifestPath);
  const build = readArchive('dist-electron/reverie-build.json');
  const stamp = JSON.parse(readFileSync(record, 'utf8'));
  assert.equal(readArchive('package.json').version, version, 'ASAR package version mismatch');
  assert.equal(stamp.schema, 'reverie.kernel-build.v1');
  assert.match(build.source_sha, /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/, 'Expected a full source commit');
  assert.equal(typeof build.source_dirty, 'boolean', 'Unknown desktop source state');
  assert.equal(stamp.source_sha, build.source_sha, 'Kernel and desktop source commits differ');
  assert.equal(stamp.source_dirty, build.source_dirty, 'Kernel and desktop checkout states differ');
  const kernel = stamp.kernel;
  assert.equal(kernel.schema, 'reverie.kernel.v1');
  assert.equal(kernel.implementation, 'rust');
  assert.equal(kernel.bridge_protocol, 'sdk-bridge.v1');
  for (const info of [build, kernel]) {
    assert.equal(info.version, version, 'Package version mismatch');
    assert.equal(info.platform, platform, 'Package platform mismatch');
    assert.equal(info.arch, arch, 'Package architecture mismatch');
  }
  const bytes = readFileSync(binary);
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  assert.equal(stamp.size, bytes.length, 'Bundled kernel size differs from build evidence');
  assert.equal(stamp.sha256, sha256, 'Bundled kernel bytes differ from build evidence');
  assert.equal(manifest.schema, 'reverie.trusted-kernels.v1');
  assert(manifest.kernels.some(entry => entry.sha256 === sha256 && entry.version === version &&
    entry.platform === platform && entry.arch === arch && entry.bridge_protocol === kernel.bridge_protocol),
  'Desktop trusted kernel does not match the bundled Rust CLI');
  return { archive, binary, manifestPath, sha256, size: bytes.length, build, stamp };
}
