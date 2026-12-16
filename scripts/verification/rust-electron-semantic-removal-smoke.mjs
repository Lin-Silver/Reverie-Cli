import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {execFileSync, spawn} from 'node:child_process';

const require = createRequire(import.meta.url), repository = path.resolve('.');
const uiRoot = path.join(repository, 'ReverieCli-ui');
const executable = path.resolve(process.argv[2]);
const output = path.resolve(process.argv[3]);
assert.equal(process.platform, 'win32');
assert.equal(path.basename(path.dirname(executable)), 'release');
fs.mkdirSync(output, {recursive: true});
const disk = fs.statfsSync(output);
assert(disk.bavail * disk.bsize >= 64 * 1024 * 1024, 'Electron verification needs 64 MiB of free space for its isolated profile.');
const root = fs.mkdtempSync(path.join(output, 'case-'));
const projectRoot = path.join(root, 'workspace'), appRoot = path.join(root, 'application'), runtimeRoot = path.join(root, 'desktop');
for (const directory of [projectRoot, path.join(appRoot, '.reverie'), runtimeRoot]) fs.mkdirSync(directory, {recursive: true});
execFileSync('git', ['init', '-q', projectRoot], {windowsHide: true});
assert.equal(path.resolve(execFileSync('git', ['-C', projectRoot, 'rev-parse', '--show-toplevel'], {encoding: 'utf8', windowsHide: true}).trim()), projectRoot);
fs.writeFileSync(path.join(projectRoot, 'source.md'), '# Explicit semantic cleanup fixture\n');
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  active_model_source: 'standard', active_model_index: 0,
  models: [{model: 'cleanup-gui-fixture', profile_id: 'cleanup-gui', provider: 'openai-chat', base_url: 'http://127.0.0.1:1/v1', api_key: 'fixture-only'}]}));
const digest = 'a'.repeat(64), version = 'partial-cleanup-gui-fixture';
const store = path.join(appRoot, '.reverie/resources/semantic'), directory = 'removing-' + 'b'.repeat(32);
const target = path.join(store, 'versions', directory), registryFile = path.join(store, 'active.json');
fs.mkdirSync(path.join(target, 'embedding'), {recursive: true});
fs.writeFileSync(path.join(target, 'embedding/model.onnx'), 'leftover fixture');
fs.writeFileSync(registryFile, JSON.stringify({schema: 'reverie.semantic-activation.v1', revision: 7, current: null, previous: null, pending_removal: [],
  pending_cleanup: {[digest]: {directory, version, platform: 'windows', architecture: 'x86_64', bytes: 16}}}));
fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, coreAppRoot: appRoot,
  ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const kernelHash = hash(fs.readFileSync(executable));
const options = {root, uiRoot, executable, kernelHash, projectRoot, appRoot, runtimeRoot, digest, version, target, registryFile,
  beforeRegistry: fs.readFileSync(registryFile).toString('base64'), beforeRemaining: hash(fs.readFileSync(path.join(target, 'embedding/model.onnx')))};
const optionsFile = path.join(root, 'options.json'); fs.writeFileSync(optionsFile, JSON.stringify(options));
try {
  for (const phase of ['cancel', 'confirm']) {
    const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-semantic-removal-probe.cjs'), optionsFile, phase], {
      cwd: uiRoot, windowsHide: false, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, ELECTRON_ENABLE_LOGGING: '1',
        CARGO_TARGET_DIR: path.dirname(path.dirname(executable))}, stdio: ['ignore', 'pipe', 'pipe'],
    });
    const chunks = []; child.stdout.on('data', bytes => chunks.push(bytes)); child.stderr.on('data', bytes => chunks.push(bytes));
    const timer = setTimeout(() => child.kill(), 190000);
    const code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);}); clearTimeout(timer);
    fs.writeFileSync(path.join(root, `${phase}-electron.log`), Buffer.concat(chunks));
    assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2500));
    const report = JSON.parse(fs.readFileSync(path.join(root, `${phase}-report.json`), 'utf8'));
    assert.equal(report.passed, true);
  }
  assert.equal(hash(fs.readFileSync(executable)), kernelHash);
  const report = {passed: true, verified_at: new Date().toISOString(), executable_sha256: kernelHash,
    phases: ['cancel', 'confirm'].map(phase => JSON.parse(fs.readFileSync(path.join(root, `${phase}-report.json`), 'utf8'))),
    scope: 'Production Electron renderer, preload, main and exact Rust release kernel; native pointer input, persisted partial-cleanup startup, cancel, restart and explicit retry. Not a packaged build or ONNX inference test.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({passed: true, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'harness-failure.json'), JSON.stringify({passed: false, error: String(error.stack || error)}, null, 2)); throw error;
}
