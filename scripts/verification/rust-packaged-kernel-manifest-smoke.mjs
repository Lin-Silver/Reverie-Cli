import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {pathToFileURL} from 'node:url';
import {verifyBundledKernel} from '../../ReverieCli-ui/scripts/package-kernel.mjs';

export function verifySource(build, kernelBuild, expected, actualSha256, actualBytes) {
  assert.match(expected, /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/, 'Expected a full source commit');
  assert.equal(build.source_sha, expected, 'Desktop bundle does not match the expected source commit');
  assert.equal(build.source_dirty, false, 'Desktop bundle source was not clean');
  assert.equal(kernelBuild.schema, 'reverie.kernel-build.v1');
  assert.equal(kernelBuild.source_sha, expected, 'Bundled kernel does not match the expected source commit');
  assert.equal(kernelBuild.source_dirty, false, 'Bundled kernel source was not clean');
  assert.equal(kernelBuild.sha256, actualSha256, 'Bundled kernel bytes differ from build evidence');
  assert.equal(kernelBuild.size, actualBytes, 'Bundled kernel size differs from build evidence');
}

export function verifyStandalone(file, {binary, sha256, size}) {
  const stat = fs.lstatSync(file);
  assert(stat.isFile() && stat.size > 0, 'Standalone CLI must be a nonempty regular file');
  const bundled = fs.statSync(binary);
  assert(fs.realpathSync(file) !== fs.realpathSync(binary) &&
    !(stat.ino && stat.ino === bundled.ino && stat.dev === bundled.dev), 'Supply a distinct standalone CLI');
  assert.equal(stat.size, size, 'Standalone CLI size differs from the bundled kernel');
  const actual = createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  assert.equal(actual, sha256, 'Standalone CLI bytes differ from the bundled kernel');
  return {path:path.resolve(file), sha256:actual, size:stat.size};
}

function main() {
  const [executableArg, reportArg, ...args] = process.argv.slice(2);
  const expectedSource = args[0] === '--standalone' ? undefined : args.shift();
  assert(executableArg && reportArg && (args.length === 0 ||
    (args.length === 2 && args[0] === '--standalone' && args[1])),
  'Usage: rust-packaged-kernel-manifest-smoke.mjs DESKTOP NEW_REPORT [COMMIT] [--standalone CLI]');
  const executable = path.resolve(executableArg), report = path.resolve(reportArg);
  assert(!fs.existsSync(report), 'Preserve previous evidence');
  const desktop = fs.lstatSync(executable);
  assert(desktop.isFile() && desktop.size > 0, 'Expected a nonempty desktop executable');
  const directory = process.platform === 'darwin' ? path.dirname(path.dirname(executable)) : path.dirname(executable);
  const {version} = JSON.parse(fs.readFileSync(new URL('../../ReverieCli-ui/package.json', import.meta.url), 'utf8'));
  const bundle = verifyBundledKernel(directory, {platform:process.platform, arch:process.arch, version});
  const {archive, binary, manifestPath, sha256, size, build, stamp} = bundle;
  if (expectedSource !== undefined) verifySource(build, stamp, expectedSource, sha256, size);
  const standalone = args.length ? verifyStandalone(args[1], bundle) : undefined;
  const info = JSON.parse(execFileSync(binary, ['--kernel-info'], {encoding:'utf8', windowsHide:true, timeout:30000}));
  assert.deepEqual(info, stamp.kernel, 'Bundled kernel handshake differs from the build record');
  fs.mkdirSync(path.dirname(report), {recursive: true});
  fs.writeFileSync(report, JSON.stringify({passed: true, executable, archive, manifestPath, sha256, size, info, build,
    standalone, source_verified: Boolean(expectedSource)}, null, 2) + '\n', {flag:'wx'});
  console.log(JSON.stringify({passed: true, report, sha256, build: build.id}));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
