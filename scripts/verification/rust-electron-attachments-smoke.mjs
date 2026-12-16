import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn, execFileSync} from 'node:child_process';

const require = createRequire(import.meta.url);
const repository = path.resolve('.'), uiRoot = path.join(repository, 'ReverieCli-ui');
const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/electron-attachments-smoke');
const scenario = process.argv[4] || 'standard';
assert(['standard', 'nvidia-super-vl'].includes(scenario), `Unknown attachment scenario: ${scenario}`);
const superVl = scenario === 'nvidia-super-vl';
const expectedModel = superVl ? 'nvidia/nemotron-3.5-super-vl-120b-a12b' : 'source-fixture';
const expectedPath = superVl ? '/nvidia/v1/chat/completions' : '/source/v1/chat/completions';
assert.equal(process.platform, 'win32', 'This smoke drives the real Windows file picker.');
assert.equal(path.basename(path.dirname(executable)), 'release', 'Pass the coordinated release kernel.');
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const kernel = {executable, sha256: digest(fs.readFileSync(executable)), size: fs.statSync(executable).size};
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'project'), appRoot = path.join(root, 'application'), runtimeRoot = path.join(root, 'desktop-runtime'), executionRoot = path.join(root, 'isolated-execution');
for (const entry of [projectRoot, path.join(appRoot, '.reverie'), runtimeRoot, executionRoot]) fs.mkdirSync(entry, {recursive: true});
fs.writeFileSync(path.join(projectRoot, '.gitignore'), '.reverie/\n');
execFileSync('git', ['init', '-q', projectRoot], {windowsHide: true});
fs.mkdirSync(path.join(projectRoot, '.agents/skills/fixture-pin'), {recursive: true});
fs.writeFileSync(path.join(projectRoot, '.agents/skills/fixture-pin/SKILL.md'), '---\nname: fixture-pin\ndescription: Public fresh-session inheritance fixture.\n---\nKeep the fixture pin in the current configuration.\n');
const imageBase64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=';
const fixturePath = path.join(root, '输入 原图 😀.png'), imageBytes = Buffer.from(imageBase64, 'base64');
fs.writeFileSync(fixturePath, imageBytes);
const sharedAttachmentPath = '.reverie/attachments/shared.png', sharedAttachmentDirectory = path.dirname(path.join(projectRoot, sharedAttachmentPath));
const projectAttachmentBytes = imageBytes, executionAttachmentBytes = Buffer.concat([imageBytes, Buffer.from([0x52])]);
fs.mkdirSync(sharedAttachmentDirectory, {recursive: true});
fs.mkdirSync(path.dirname(path.join(executionRoot, sharedAttachmentPath)), {recursive: true});
fs.writeFileSync(path.join(projectRoot, sharedAttachmentPath), projectAttachmentBytes);
fs.writeFileSync(path.join(executionRoot, sharedAttachmentPath), executionAttachmentBytes);
const requests = [];
let serverFailure;
const server = http.createServer(async (request, response) => {
  try {
    if (request.method === 'GET' && request.url === '/audit') {
      response.setHeader('Content-Type', 'application/json'); response.end(JSON.stringify(requests)); return;
    }
    assert.equal(request.method, 'POST');
    assert(superVl
      ? request.url === expectedPath
      : ['/source/v1/chat/completions', '/alternate/v1/chat/completions'].includes(request.url), request.url);
    const chunks = []; for await (const chunk of request) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    assert.equal(body.stream, false);
    assert.equal(body.model, expectedModel);
    if (superVl) {
      assert.equal(body.temperature, 0.6, 'Super VL image requests must use its visual sampling profile.');
      assert.equal(body.top_p, 0.95);
    }
    requests.push({path: request.url, body});
    response.setHeader('Content-Type', 'application/json');
    response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: `ELECTRON_ATTACHMENT_REPLY_${requests.length}`}, finish_reason: 'stop'}], usage: {prompt_tokens: 9, completion_tokens: 6}}));
  } catch (error) {
    serverFailure = error; response.statusCode = 500; response.end(String(error));
  }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const base = `http://127.0.0.1:${server.address().port}`;
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({
  mode: 'reverie', auto_index: false, stream_responses: false, api_max_retries: 0, api_timeout: 10,
  active_model_source: superVl ? 'nvidia' : 'standard', active_model_index: 0,
  security: {permission_level: 'full_control', permission_mode: 'full_access'},
  models: ['source', 'alternate'].map(name => ({model: `${name}-fixture`, profile_id: `${name}-profile`, provider: 'openai-chat', model_display_name: `Electron ${name} fixture`, supports_vision: true, base_url: `${base}/${name}/v1`, api_key: 'fixture-only', max_context_tokens: 128000})),
  ...(superVl ? {nvidia: {enabled: true, api_key: 'fixture-only', api_url: `${base}/nvidia/v1`, selected_model_id: expectedModel}} : {}),
}));
fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, coreAppRoot: appRoot, ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
const optionsFile = path.join(root, 'probe-config.json');
const probeOptions = {uiRoot, projectRoot, appRoot, runtimeRoot, executionRoot, outputRoot: root, fixturePath, imageBase64, imageSha256: digest(imageBytes), sharedAttachmentPath, projectAttachmentSha256: digest(projectAttachmentBytes), executionAttachmentSha256: digest(executionAttachmentBytes), executionAttachmentBase64: executionAttachmentBytes.toString('base64'), base, kernel, scenario, expectedModel, expectedPath};
fs.writeFileSync(optionsFile, JSON.stringify({...probeOptions, phase: 'full'}));
let child, timer;
async function runElectronProbe(label) {
  child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-attachments-probe.cjs'), optionsFile], {
    cwd: uiRoot, windowsHide: true,
    env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, CARGO_TARGET_DIR: path.dirname(path.dirname(executable)), NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(','), no_proxy: [process.env.no_proxy, '127.0.0.1', 'localhost'].filter(Boolean).join(',')},
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const processId = child.pid;
  const chunks = []; child.stdout.on('data', bytes => chunks.push(bytes)); child.stderr.on('data', bytes => chunks.push(bytes));
  timer = setTimeout(() => { if (child?.pid === processId && child.exitCode === null) child.kill(); }, 180_000);
  const code = await new Promise((resolve, reject) => { child.once('error', reject); child.once('exit', resolve); });
  clearTimeout(timer); timer = undefined;
  const output = Buffer.concat(chunks).toString('utf8'); fs.writeFileSync(path.join(root, `electron-${label}.log`), output);
  child = undefined;
  assert.equal(code, 0, `Production Electron ${label} phase failed: ${output.slice(-2500)}`);
  const failureFile = path.join(root, 'failure.json');
  assert(!fs.existsSync(failureFile), `Production Electron ${label} phase recorded a failure: ${fs.existsSync(failureFile) ? fs.readFileSync(failureFile, 'utf8') : ''}`);
  return {processId, output};
}
try {
  const first = await runElectronProbe('full');
  if (serverFailure) throw serverFailure;
  const reportFile = path.join(root, 'report.json');
  assert(fs.existsSync(reportFile), 'The desktop did not produce a report.');
  const report = JSON.parse(fs.readFileSync(reportFile, 'utf8'));
  assert.equal(report.passed, true);
  const queuedRun = JSON.parse(fs.readFileSync(path.join(root, 'restart-queued.json'), 'utf8'));
  assert.equal(queuedRun.process_id, first.processId, 'The queued run must be persisted by the Electron process that is about to exit.');
  fs.writeFileSync(optionsFile, JSON.stringify({...probeOptions, phase: 'recover', queuedRun}, null, 2));
  const second = await runElectronProbe('recovery');
  if (serverFailure) throw serverFailure;
  const recovery = JSON.parse(fs.readFileSync(path.join(root, 'restart-recovered.json'), 'utf8'));
  assert.notEqual(first.processId, second.processId, 'Recovery must run in a new Electron process.');
  assert.equal(recovery.process_id, second.processId);
  assert.equal(requests.length, 5, 'The original four requests plus one recovered attachment-only request must reach the Provider.');
  const state = JSON.parse(fs.readFileSync(path.join(root, 'restart-recovered.json'), 'utf8'));
  assert.equal(state.user_message_count, 1);
  assert.equal(state.task_state, 'completed');
  const providerRequest = requests[4];
  report.checks.push('A persisted empty-prompt attachment run survived the first Electron process exit and was recovered exactly once by a second Electron process; Provider and SQLite were checked.');
  report.checks.push('The recovered Provider request contains the original project and isolated-execution image digests; every pre-restart SQLite message retains its exact payload, digest and identity.');
  report.restartRecovery = {seed_process_id: first.processId, recovery_process_id: second.processId, queued_run_id: queuedRun.run_id, session_id: queuedRun.session_id, provider_requests_before_restart: queuedRun.provider_request_count, provider_requests_after_recovery: requests.length, recovered_image_sha256: recovery.image_sha256, recovered_task_state: recovery.task_state, recovered_user_message_count: recovery.user_message_count};
  report.restartRecovery.historical_image_sha256 = recovery.historical_image_sha256;
  report.passed = true;
  fs.writeFileSync(reportFile, JSON.stringify(report, null, 2) + '\n');
  fs.writeFileSync(path.join(root, 'http-requests.json'), JSON.stringify(requests, null, 2) + '\n');
  assert.equal(digest(fs.readFileSync(executable)), kernel.sha256, 'The coordinated kernel changed during verification.');
  report.scenario = scenario;
  if (superVl) report.checks.push('Nemotron 3.5 Super VL image request uses the catalogued NVIDIA route, exact imported image bytes and visual temperature/top_p through native picker, Electron, Rust and SQLite recovery.');
  fs.writeFileSync(reportFile, JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, scenario, requests: requests.length, firstElectronProcess: first.processId, recoveryElectronProcess: second.processId, recoveredProviderPath: providerRequest.path, recoveredImageSha256: recovery.image_sha256, report: reportFile}));
} catch (error) {
  const reportFile = path.join(root, 'report.json');
  const partial = fs.existsSync(reportFile) ? JSON.parse(fs.readFileSync(reportFile, 'utf8')) : {};
  fs.writeFileSync(reportFile, JSON.stringify({...partial, passed: false, error: String(error.stack || error)}, null, 2) + '\n');
  throw error;
} finally {
  clearTimeout(timer); if (child?.exitCode === null) child.kill();
  await new Promise(resolve => server.close(resolve));
}
