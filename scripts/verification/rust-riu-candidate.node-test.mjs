import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {finished} from 'node:stream/promises';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const require = createRequire(path.join(root, 'ReverieCli-ui/package.json'));
const commit = 'a'.repeat(40);
const version = '3.0.0-dev';
const cases = [
  ['windows', 'x64', 'win32', 'reverie.exe'],
  ['linux', 'x64', 'linux', 'reverie'],
  ['macos', 'arm64', 'darwin', 'Reverie-CLI-macOS-Apple-Silicon'],
  ['macos', 'x64', 'darwin', 'Reverie-CLI-macOS-Intel'],
];

test('RIU packages stage the Rust CLI, not a separately built Python product', () => {
  const workflow = fs.readFileSync(path.join(root, '.github/workflows/verify-riu-packages.yml'), 'utf8');
  assert(!/REVERIE_(PYINSTALLER_MODE|EXTERNAL_KERNEL_PATH|PYTHON_PATH)|ReverieCli-py[\\/]build\.(bat|sh)|\bdist[\\/]reverie\b/.test(workflow),
    'Legacy Python kernel still built or staged alongside the Rust desktop');
  assert.equal(workflow.match(/npm run build:kernel/g)?.length, 1);
  assert.match(workflow, /if: runner\.os == 'Windows'\s+working-directory: ReverieCli-ui\s+env:\s+REVERIE_UNPACKED_ROOT: .*\/ReverieCli-ui\/release\/validation\/win-unpacked\s+run: node scripts\/build-portable\.mjs/);
  assert(workflow.indexOf('node scripts/package-validation.mjs') < workflow.indexOf('node scripts/build-portable.mjs'));
  assert(workflow.indexOf('node scripts/build-portable.mjs') < workflow.indexOf('rust-riu-candidate.mjs stage'));
  assert(workflow.includes('.runtime/riu-verify/portable*.json'));
  assert(workflow.includes('rust-riu-candidate.mjs stage'));
  assert(workflow.includes('rust-riu-candidate.mjs installed'));
  assert(workflow.includes('rust-riu-candidate.mjs recheck'));
  assert(workflow.includes('rust-riu-candidate.mjs matrix'));
  assert(workflow.includes('riu-digests-'));
  const installers = workflow.split('\n').filter(line => /\$installer =|apt-get install .*\.deb|hdiutil attach|image=\$\(realpath/.test(line));
  assert.equal(installers.length, 4);
  for (const line of installers) assert.match(line, /release-assets/, 'Native checks must use the staged installer or image');
  assert(workflow.includes("if: always() && steps.stage.outcome == 'success'"));
  assert(workflow.includes('rust-packaged-kernel-manifest-smoke.mjs'));
  assert(workflow.includes('riu_package_native.py'));
  assert(workflow.includes('contents: read') && !workflow.includes('contents: write'));
  assert(workflow.indexOf('rust-riu-candidate.mjs installed') < workflow.indexOf('riu_package_native.py'));
});

test('the four native candidates include ten programs with one Windows portable launcher', async () => {
  const {candidate} = await import('./rust-riu-candidate.mjs');
  const targets = cases.map(([platform, arch]) => candidate(platform, arch, version, commit));
  const programs = targets.flatMap(target => [target.asset, ...target.desktop.map(([, name]) => name), target.portable].filter(Boolean));
  assert.equal(programs.length, 10);
  assert.equal(new Set(programs).size, 10);
  assert.equal(targets[0].portable, 'Reverie-Portable-3.0.0-dev-x64.exe');
  assert(targets.slice(1).every(target => !target.portable));
});

for (const [platform, arch, native, name] of cases) {
  test(platform + ' ' + arch + ' binds the standalone CLI and the installed ASAR to one clean Rust build', async t => {
    const {candidate, verifyKernel, verifyAssets, installedRoot, desktopFiles} = await import('./rust-riu-candidate.mjs');
    const target = candidate(platform, arch, version, commit);
    assert.equal(target.asset, name);
    assert.equal(target.native, native);
    const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'rv-riu-'));
    t.after(() => fs.rmSync(temp, {recursive:true, force:true}));
    const install = native === 'darwin' ? path.join(temp, 'Reverie.app', 'Contents') : temp;
    const resources = path.join(install, native === 'darwin' ? 'Resources' : 'resources');
    fs.mkdirSync(resources, {recursive:true});
    assert.equal(installedRoot(temp, target), install);
    const bytes = Buffer.from('test fixture: not a real executable');
    const sha256 = createHash('sha256').update(bytes).digest('hex');
    const kernel = {schema:'reverie.kernel.v1', implementation:'rust', bridge_protocol:'sdk-bridge.v1',
      version, platform:native, arch};
    const stamp = {schema:'reverie.kernel-build.v1', kernel, source_dirty:false, source_sha:commit, sha256, size:bytes.length};
    const build = {source_sha:commit, source_dirty:false, platform:native, arch, version};
    const meta = path.join(install, 'reverie-kernel-build.json');
    const exe = path.join(install, native === 'win32' ? 'reverie.exe' : 'reverie');
    fs.writeFileSync(meta, JSON.stringify(stamp));
    fs.writeFileSync(exe, bytes);
    const source = path.join(temp, 'fixture');
    const dist = path.join(source, 'dist-electron');
    fs.mkdirSync(dist, {recursive:true});
    fs.writeFileSync(path.join(dist, 'reverie-build.json'), JSON.stringify(build));
    fs.writeFileSync(path.join(dist, 'reverie-trusted-kernels.json'),
      JSON.stringify({schema:'reverie.trusted-kernels.v1', kernels:[{...kernel, sha256}]}));
    // The pinned ASAR writer returns the output stream before its final write has flushed.
    await finished(await require('@electron/asar').createPackage(source, path.join(resources, 'app.asar')));
    const record = verifyKernel(target, install, true);
    assert.deepEqual(record, {schema:'reverie.kernel.release.v1', asset_name:name, sha256, size:bytes.length, commit, kernel});
    const assets = path.join(temp, 'release-assets');
    fs.mkdirSync(assets);
    fs.writeFileSync(path.join(assets, target.manifest), JSON.stringify(record));
    fs.writeFileSync(path.join(assets, target.asset), bytes);
    for (const [input, destination] of target.desktop) {
      fs.writeFileSync(path.join(temp, input), 'fixture');
      fs.copyFileSync(path.join(temp, input), path.join(assets, destination));
    }
    const desktop = desktopFiles(target, temp);
    const validate = proof => verifyAssets(target, assets, record, proof, desktop);
    let proof;
    if (native === 'win32') {
      const file = path.join(assets, target.portable);
      const wrapper = Buffer.from('portable fixture');
      assert.throws(() => validate(), /asset set/);
      fs.writeFileSync(file, wrapper);
      proof = {passed:true, asset_name:target.portable, commit, kernel_sha256:sha256, size:wrapper.length,
        sha256:createHash('sha256').update(wrapper).digest('hex')};
      for (const invalid of [undefined, {...proof, passed:false}, {...proof, commit:'c'.repeat(40)},
        {...proof, kernel_sha256:'b'.repeat(64)}, {...proof, size:1}]) {
        assert.throws(() => validate(invalid));
      }
      fs.writeFileSync(file, Buffer.alloc(wrapper.length));
      assert.throws(() => validate(proof), /Portable launcher bytes differ/);
      fs.writeFileSync(file, wrapper);
    }
    validate(proof);
    for (const [, destination] of target.desktop) {
      const installer = path.join(assets, destination);
      fs.writeFileSync(installer, 'changed');
      assert.throws(() => validate(proof), /Desktop package differs/);
      fs.writeFileSync(installer, 'fixture');
    }
    fs.writeFileSync(path.join(assets, target.asset), Buffer.alloc(bytes.length));
    assert.throws(() => validate(proof), /Standalone kernel bytes differ/);
    fs.writeFileSync(path.join(assets, target.asset), bytes);
    fs.writeFileSync(path.join(assets, target.manifest), JSON.stringify({...record, commit:'b'.repeat(40)}));
    assert.throws(() => validate(proof), /records differ/);
    fs.writeFileSync(path.join(assets, 'unexpected-file'), 'extra');
    assert.throws(() => validate(proof), /asset set/);
    for (const invalid of [{source_dirty:true}, {source_sha:'c'.repeat(40)}, {kernel:{...kernel, version:'2.5.5'}},
      {kernel:{...kernel, arch:'wrong'}}, {kernel:{...kernel, implementation:'python'}}, {kernel:{...kernel, platform:'wrong'}}]) {
      fs.writeFileSync(meta, JSON.stringify({...stamp, ...invalid}));
      assert.throws(() => verifyKernel(target, install, true));
    }
    fs.writeFileSync(meta, JSON.stringify(stamp));
    fs.writeFileSync(exe, Buffer.alloc(bytes.length));
    assert.throws(() => verifyKernel(target, install, true), /bytes differ/);
    const tampered = createHash('sha256').update(Buffer.alloc(bytes.length)).digest('hex');
    fs.writeFileSync(meta, JSON.stringify({...stamp, sha256:tampered}));
    assert.throws(() => verifyKernel(target, install, true), /trusted kernel/);
  });
}

test('a portable launch must pass the packaged probe and extract the exact Windows payload and marker', async t => {
  const {verifyPortablePayload} = await import('./rust-riu-candidate.mjs');
  const {portableBuildId} = await import('../../ReverieCli-ui/scripts/build-portable-hash.mjs');
  const {PROBE_CHECKS, PROBE_METRICS, PROBE_REPORT_VERSION} = require('./electron/view-isolation-probe.ts');
  const report = {version:PROBE_REPORT_VERSION, platform:'win32', packaged:true,
    metrics:Object.fromEntries(PROBE_METRICS.map(metric => [metric, 1])),
    checks:PROBE_CHECKS.map(id => ({id, passed:true})), evaluation:{passed:true, failures:[], missing:[]}};
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'rv-riu-portable-'));
  t.after(() => fs.rmSync(temp, {recursive:true, force:true}));
  const unpacked = path.join(temp, 'win-unpacked');
  const cache = path.join(temp, 'app-runtime');
  const files = ['ReverieUI.exe', 'reverie.exe', 'resources/app.asar', 'locales/zh-CN.pak'].map(name => {
    const file = path.join(unpacked, name);
    fs.mkdirSync(path.dirname(file), {recursive:true});
    fs.writeFileSync(file, name);
    return file;
  });
  fs.cpSync(unpacked, cache, {recursive:true});
  const launcher = fs.readFileSync(path.join(root, 'ReverieCli-ui/scripts/build-portable.mjs'));
  const id = await portableBuildId(unpacked, files, launcher, version);
  const marker = path.join(cache, '.reverie-build-' + id);
  const check = (probe = report, buildId = id) => verifyPortablePayload(unpacked, cache, version, buildId, probe);
  await assert.rejects(check(), /marker|file set/);
  fs.writeFileSync(marker, 'obsolete');
  await assert.rejects(check(), /marker/);
  fs.writeFileSync(marker, version + '\n' + id + '\n');
  assert.equal(await check(), files.length);
  await assert.rejects(check(report, 'f'.repeat(16)), /build ID/);
  for (const bad of [{packaged:false}, {platform:'linux'}, {checks:report.checks.slice(1)}, {metrics:{}}, {evaluation:{passed:false}}]) {
    await assert.rejects(check({...report, ...bad}));
  }
  for (const file of files) {
    const extracted = path.join(cache, path.relative(unpacked, file));
    fs.writeFileSync(extracted, Buffer.alloc(fs.statSync(file).size));
    await assert.rejects(check(), /Portable payload bytes differ/);
    fs.copyFileSync(file, extracted);
  }
  fs.writeFileSync(path.join(cache, '.reverie-build-obsolete'), 'extra');
  await assert.rejects(check(), /file set/);
  fs.unlinkSync(files[0]);
  await assert.rejects(check(), /Missing unpacked Windows file/);
});

test('reject unknown targets, partial source identities, or unsafe release names', async () => {
  const {candidate} = await import('./rust-riu-candidate.mjs');
  assert.throws(() => candidate('windows', 'arm64', version, commit));
  assert.throws(() => candidate('linux', 'x64', '../../bad', commit));
  assert.throws(() => candidate('macos', 'x64', version, 'a'.repeat(7)));
  assert.throws(() => candidate('macos', 'wrong', version, commit));
});

test('offline verification binds all ten programs and four manifests to the downloaded native receipts', async t => {
  const {candidate, verifyMatrix} = await import('./rust-riu-candidate.mjs');
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'rv-riu-matrix-'));
  t.after(() => fs.rmSync(temp, {recursive:true, force:true}));
  const identity = bytes => ({size:Buffer.byteLength(bytes), sha256:createHash('sha256').update(bytes).digest('hex')});
  const files = {};
  const receipts = [];
  const check = () => verifyMatrix(temp, version, commit);
  for (const [platform, arch, native] of cases) {
    const target = candidate(platform, arch, version, commit);
    const suffix = [platform, arch, commit].join('-');
    const assets = path.join(temp, 'riu-validation-' + suffix);
    const report = path.join(temp, 'riu-digests-' + suffix);
    fs.mkdirSync(assets);
    fs.mkdirSync(report);
    const put = (name, bytes = name) => {
      files[name] = path.join(assets, name);
      fs.writeFileSync(files[name], bytes);
      return identity(bytes);
    };
    const kernel = {schema:'reverie.kernel.v1', implementation:'rust', bridge_protocol:'sdk-bridge.v1', version, platform:native, arch};
    const record = {schema:'reverie.kernel.release.v1', asset_name:target.asset, commit, kernel, ...put(target.asset)};
    const manifest = put(target.manifest, JSON.stringify(record));
    const desktop = Object.fromEntries(target.desktop.map(([, name]) => [name, put(name)]));
    const portable = target.portable ? {passed:true, commit, kernel_sha256:record.sha256,
      asset_name:target.portable, ...put(target.portable)} : null;
    const proof = {schema:'reverie.riu-digests.v1', record, portable, manifest, desktop};
    const file = path.join(report, 'digests.json');
    fs.writeFileSync(file, JSON.stringify(proof));
    receipts.push({file, proof, target});
    if (receipts.length < 4) assert.throws(check, /artifact set/);
  }
  const result = check();
  assert.equal(result.commit, commit);
  assert.equal(result.version, version);
  assert.equal(Object.keys(result.programs).length, 10);
  assert.equal(Object.keys(result.manifests).length, 4);
  for (const [name, file] of Object.entries(files)) {
    const bytes = fs.readFileSync(file);
    assert.deepEqual(result.programs[name] ?? result.manifests[name], identity(bytes));
    fs.writeFileSync(file, Buffer.alloc(bytes.length));
    assert.throws(check, /differ/);
    fs.writeFileSync(file, bytes);
  }
  const {file, proof, target} = receipts[3];
  const manifestFile = files[target.manifest];
  for (const invalid of [{commit:'b'.repeat(40)}, {size:42}, {asset_name:'reverie'}, {schema:'bogus'},
    ...[{arch:'arm64'}, {platform:'linux'}, {version:'2.5.5'}, {implementation:'python'}, {bridge_protocol:'unknown'}]
      .map(changes => ({kernel:{...proof.record.kernel, ...changes}}))]) {
    const record = {...proof.record, ...invalid};
    const bytes = JSON.stringify(record);
    fs.writeFileSync(manifestFile, bytes);
    fs.writeFileSync(file, JSON.stringify({...proof, record, manifest:identity(bytes)}));
    assert.throws(check, 'A consistent but incorrect record must fail');
  }
  fs.writeFileSync(manifestFile, JSON.stringify(proof.record));
  fs.writeFileSync(file, JSON.stringify(proof));
  assert.deepEqual(check(), result);
  fs.writeFileSync(path.join(path.dirname(manifestFile), 'extra'), 'unexpected');
  assert.throws(check, /asset set/);
});
