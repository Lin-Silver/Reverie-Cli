// Intel macOS has no native library in the pinned NuGet. Build from the same Git tree.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const source = {
  repository:'https://github.com/microsoft/onnxruntime',
  commit:'402979ac1bef89dcd55add41eaa7277c407599eb',
  submodules:{
    emsdk:'c0bb220cb6e6f4e0fabb6f6db9efd53390ef5e56',
    'libprotobuf-mutator':'7a2ed51a6b682a83e345ff49fc4cfd7ca47550db',
    onnx:'2bb50465112feca9003e1ed654d77f01ff1415ca',
  },
};
// Git blob contents (LF). The NuGet uses different line endings for these notices.
const fixed = {
  'deps.txt':'ff3ae70274f3f4e1c8dec41acde16fffa2b904965e390795f771100b20646c2c',
  LICENSE:'2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
  'ThirdPartyNotices.txt':'143764b952fdb1a7c69ce653bfba74a7744d6a8a573bfb73e235fba356c83de3',
};
const library = 'libonnxruntime.dylib';
const schema = 'reverie.intel-ort.v1';
const sha = (bytes, algorithm = 'sha256') => createHash(algorithm).update(bytes).digest('hex');
const command = (exe, args, cwd) => execFileSync(exe, args, {cwd, encoding:'utf8', windowsHide:true}).trim();
const regular = file => {
  assert(fs.lstatSync(file).isFile(), 'Expected a regular Intel ORT file: ' + file);
  return fs.readFileSync(file);
};

function deploymentVersion(target) {
  assert.match(target, /^(?:[1-9]\d{0,4})\.(?:0|[1-9]\d{0,2})$/);
  const [major, minor] = target.split('.').map(Number);
  assert(major <= 65535 && minor <= 255, 'Invalid macOS deployment target');
  return major * 65536 + minor * 256;
}

// Inspect the actual load commands, independent of the build host or filename.
export function checkIntelDylib(bytes, target) {
  const expected = deploymentVersion(target);
  const word = offset => bytes.readUInt32LE(offset);
  assert(bytes.length >= 32 && word(0) === 0xfeedfacf && word(4) === 0x01000007 && word(12) === 6,
    'Expected a thin x86_64 Mach-O dynamic library');
  const end = 32 + word(20);
  assert(end <= bytes.length, 'Truncated Mach-O commands');
  let cursor = 32, platforms = 0;
  for (let index = 0; index < word(16); index++) {
    assert(cursor + 8 <= end, 'Truncated Mach-O command');
    const id = word(cursor), size = word(cursor + 4);
    assert(size >= 8 && size % 8 === 0 && cursor + size <= end, 'Invalid Mach-O command size');
    if (id === 0x32) { // LC_BUILD_VERSION
      assert(size >= 24 && size === 24 + word(cursor + 20) * 8 && word(cursor + 8) === 1,
        'Expected a macOS build version');
      assert.equal(word(cursor + 12), expected, 'Wrong macOS deployment target');
      platforms++;
    } else if (id === 0x24) { // LC_VERSION_MIN_MACOSX
      assert.equal(size, 16);
      assert.equal(word(cursor + 8), expected, 'Wrong macOS deployment target');
      platforms++;
    } else assert(![0x25, 0x2f, 0x30].includes(id), 'Unexpected non-macOS platform');
    cursor += size;
  }
  assert(cursor === end && platforms === 1, 'Expected one macOS deployment target');
}

// FetchContent names differ from the keys in upstream cmake/deps.txt.
const dependencies = ['abseil_cpp', 'date', 'eigen', 'flatbuffers', 'json', 'microsoft_gsl', 'mp11', 'onnx',
  'protobuf', 'protoc_mac_universal', 'pytorch_cpuinfo', 're2', 'safeint'];
const cmakeNames = {eigen:'eigen3', json:'nlohmann_json', microsoft_gsl:'gsl', protoc_mac_universal:'protoc_binary'};

function dependencyPins(bytes) {
  assert.equal(sha(bytes), fixed['deps.txt'], 'Intel ORT dependency list differs from the fixed source');
  const pins = {};
  for (const line of bytes.toString('utf8').split('\n')) {
    const [name, url, sha1] = line.split(';');
    if (dependencies.includes(name)) pins[name] = {url, sha1};
  }
  assert.deepEqual(Object.keys(pins).sort(), dependencies);
  return pins;
}

export function checkIntelArchives(root, pins) {
  const result = {};
  for (const [name, pin] of Object.entries(pins)) {
    const id = cmakeNames[name] ?? name;
    const locations = [id + '-tmp', id + '-subbuild/' + id + '-populate-prefix/src'];
    const archives = [];
    for (const part of locations) {
      const dir = path.join(root, part);
      if (!fs.existsSync(dir)) continue;
      assert(fs.lstatSync(dir).isDirectory(), 'Invalid archive directory: ' + name);
      for (const entry of fs.readdirSync(dir, {withFileTypes:true})) {
        if (entry.isFile() && /\.(zip|tar|tar\.gz|tgz|tar\.xz)$/i.test(entry.name)) archives.push(path.join(dir, entry.name));
      }
    }
    assert.equal(archives.length, 1, 'Missing or ambiguous CMake archive: ' + name);
    const bytes = regular(archives[0]);
    assert.equal(sha(bytes, 'sha1'), pin.sha1, 'Wrong CMake archive: ' + name);
    result[name] = {...pin, sha256:sha(bytes)};
  }
  return result;
}

export function verifyIntelSource(root) {
  const git = (dir, ...args) => command('git', ['-C', dir, ...args]);
  for (const [dir, commit] of [[root, source.commit], ...Object.entries(source.submodules)
    .map(([name, id]) => [path.join(root, 'cmake/external', name), id])]) {
    assert.equal(fs.realpathSync(git(dir, 'rev-parse', '--show-toplevel')), fs.realpathSync(dir));
    assert.equal(git(dir, 'rev-parse', 'HEAD'), commit, 'Unexpected Intel ORT source tree: ' + dir);
    assert.equal(git(dir, 'status', '--porcelain', '--untracked-files=all', '--ignore-submodules=none'), '',
      'Modified Intel ORT source: ' + dir);
  }
  assert.equal(git(root, 'rev-parse', 'v1.31.0^{commit}'), source.commit);
  assert.equal(regular(path.join(root, 'VERSION_NUMBER')).toString().trim(), '1.31.0');
  const files = {};
  for (const [name, expected] of Object.entries(fixed)) {
    const relative = name === 'deps.txt' ? 'cmake/deps.txt' : name;
    const data = execFileSync('git', ['-C', root, 'show', 'HEAD:' + relative], {windowsHide:true});
    assert.equal(sha(data), expected, 'Intel ORT source file mismatch: ' + name);
    files[name] = data;
  }
  return {files, pins:dependencyPins(files['deps.txt'])};
}

// Require an independent pin. A digest read from the same unverified directory is insufficient.
export function verifiedIntelOrtInputs(receiptFile, pin) {
  assert(typeof pin === 'string' && /^[a-f0-9]{64}$/.test(pin), 'Expected a trusted Intel ORT receipt SHA-256');
  const receipt = regular(receiptFile);
  assert.equal(sha(receipt), pin, 'Intel ORT receipt SHA-256 mismatch');
  const proof = JSON.parse(receipt);
  assert(proof?.schema === schema && proof.version === '1.31.0' && proof.api_version === 24 &&
    proof.platform === 'macos' && proof.architecture === 'x86_64' && proof.api_verified === true,
  'Invalid Intel ORT receipt');
  assert.deepEqual(proof.source, source, 'Wrong Intel ORT source');
  const root = path.dirname(path.resolve(receiptFile));
  const pins = dependencyPins(regular(path.join(root, 'deps.txt')));
  assert.deepEqual(Object.keys(proof.archives).sort(), dependencies, 'Incomplete Intel ORT dependency set');
  for (const [id, expected] of Object.entries(pins)) {
    const {sha256, ...identity} = proof.archives[id];
    assert.deepEqual(identity, expected, 'Intel ORT upstream archive changed: ' + id);
    assert.match(sha256, /^[a-f0-9]{64}$/);
  }
  const files = [];
  for (const name of [library, 'LICENSE', 'ThirdPartyNotices.txt']) {
    const file = path.join(root, name);
    const bytes = regular(file);
    if (name === library) checkIntelDylib(bytes, proof.deployment_target);
    else assert.equal(sha(bytes), fixed[name], 'Wrong Intel ORT notice: ' + name);
    assert.equal(sha(bytes), proof.files[name], 'Intel ORT SHA-256 mismatch: ' + name);
    files.push({name, source:file, target:name === library ? 'runtime/' + name : 'licenses/ort-' + name});
  }
  assert.deepEqual(Object.keys(proof.files).sort(), files.map(item => item.name).sort());
  return {files, provenance:{...proof, receipt_sha256:pin}};
}

function build(dir, output, target) {
  assert(process.platform === 'darwin' && process.arch === 'x64' &&
    command('sysctl', ['-n', 'machdep.cpu.vendor']) === 'GenuineIntel' &&
    command('sysctl', ['-in', 'sysctl.proc_translated']) !== '1', 'Requires native Intel macOS');
  deploymentVersion(target);
  const root = fs.realpathSync(dir);
  const {files, pins} = verifyIntelSource(root);
  const work = path.resolve(output);
  assert(!work.startsWith(root + path.sep), 'Use a new output directory outside the ORT checkout');
  fs.mkdirSync(work);
  const buildDir = path.join(work, 'build');
  const run = args => execFileSync('cmake', args, {cwd:work, stdio:'inherit'});
  run(['-S', path.join(root, 'cmake'), '-B', buildDir, '-G', 'Ninja', '-DCMAKE_BUILD_TYPE=Release',
    '-DCMAKE_OSX_ARCHITECTURES=x86_64', '-DCMAKE_OSX_DEPLOYMENT_TARGET=' + target,
    '-Donnxruntime_BUILD_SHARED_LIB=ON', '-Donnxruntime_BUILD_UNIT_TESTS=OFF',
    '-DFETCHCONTENT_TRY_FIND_PACKAGE_MODE=NEVER', '-Donnxruntime_CMAKE_DEPS_MIRROR_DIR=' + path.join(work, 'mirror')]);
  const archives = checkIntelArchives(path.join(buildDir, '_deps'), pins);
  run(['--build', buildDir, '--target', 'onnxruntime', '--parallel', '2']);
  verifyIntelSource(root);
  assert.deepEqual(checkIntelArchives(path.join(buildDir, '_deps'), pins), archives, 'ORT dependencies drifted');
  const linked = fs.realpathSync(path.join(buildDir, library));
  assert.equal(path.dirname(linked), fs.realpathSync(buildDir));
  files[library] = regular(linked);
  checkIntelDylib(files[library], target);
  for (const [name, bytes] of Object.entries(files)) fs.writeFileSync(path.join(work, name), bytes, {flag:'wx'});
  // Invoke the C API of the copied CPU build, not a Python wheel or a system installation.
  const probe = [
    'import ctypes as c, sys',
    'class Base(c.Structure):',
    '    _fields_ = [("api", c.CFUNCTYPE(c.c_void_p, c.c_uint32)), ("version", c.CFUNCTYPE(c.c_char_p))]',
    'lib = c.CDLL(sys.argv[1])',
    'lib.OrtGetApiBase.restype = c.POINTER(Base)',
    'base = lib.OrtGetApiBase().contents',
    'if base.version() != b"1.31.0" or not base.api(24): raise SystemExit("Intel ORT C API mismatch")',
    'print("1.31.0 API 24")',
  ].join('\n');
  assert.equal(command('python3', ['-I', '-c', probe, path.join(work, library)], work), '1.31.0 API 24');
  const proof = {schema, version:'1.31.0', platform:'macos', architecture:'x86_64', deployment_target:target,
    source, archives, api_version:24, api_verified:true, files:{},
    tools:{cmake:command('cmake', ['--version']).split('\n')[0], xcode:command('xcodebuild', ['-version'])}};
  for (const name of [library, 'LICENSE', 'ThirdPartyNotices.txt']) proof.files[name] = sha(files[name]);
  const file = path.join(work, 'intel-ort.json');
  const bytes = JSON.stringify(proof, null, 2) + '\n';
  fs.writeFileSync(file, bytes, {flag:'wx'});
  verifiedIntelOrtInputs(file, sha(bytes));
  console.log(JSON.stringify({receipt:file, sha256:sha(bytes)}));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const [mode, dir, output, target] = process.argv.slice(2);
  if (mode === 'source' && process.argv.length === 4) {
    const {pins} = verifyIntelSource(dir);
    console.log(JSON.stringify({source, pins}));
  } else if (mode === 'build' && process.argv.length === 6) build(dir, output, target);
  else throw Error('Usage: ort-macos-intel.mjs source SOURCE | build SOURCE NEW_OUTPUT MACOS_DEPLOYMENT_TARGET');
}
