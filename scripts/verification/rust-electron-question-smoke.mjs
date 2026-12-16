import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {spawn, execFileSync} from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {createRequire} from 'node:module';

const require = createRequire(import.meta.url), repository = path.resolve('.');
const uiRoot = path.join(repository, 'ReverieCli-ui');
const directory = path.resolve(process.argv[2] || '.runtime/rust-3.0/electron-question');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'project'), appRoot = path.join(root, 'application'), runtimeRoot = path.join(root, 'desktop-runtime');
for (const folder of [projectRoot, path.join(appRoot, '.reverie'), runtimeRoot]) fs.mkdirSync(folder, {recursive: true});
fs.writeFileSync(path.join(projectRoot, '.gitignore'), '.reverie/\n');
fs.writeFileSync(path.join(projectRoot, 'fixture.txt'), 'Independent user-question verification workspace.\n');
// Only the disposable fixture receives Git history; the product checkout is untouched.
for (const args of [['init', '--initial-branch=main'], ['add', '.gitignore', 'fixture.txt'], ['-c', 'user.name=Reverie verification', '-c', 'user.email=verification@localhost', 'commit', '-m', 'Independent question fixture']]) execFileSync('git', args, {cwd: projectRoot, windowsHide: true, stdio: 'ignore'});
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const requests = [], processes = [], checks = [];
let fixtureFailure;
const server = http.createServer(async (req, res) => {
  try {
    if (req.method === 'GET' && ['/_count', '/_requests'].includes(req.url)) {
      res.writeHead(200, {'content-type': 'application/json'});
      res.end(JSON.stringify(req.url === '/_count' ? {count: requests.length} : requests));
      return;
    }
    assert.equal(req.method, 'POST');
    let bytes = ''; for await (const chunk of req) bytes += chunk;
    const body = JSON.parse(bytes);
    assert.equal(req.url, '/v1/chat/completions');
    assert.equal(req.headers.authorization, 'Bearer question-fixture');
    assert.equal(body.model, 'question-fixture');
    const user = body.messages.findLast(message => message.role === 'user');
    const prompt = user?.content;
    assert.equal(typeof prompt, 'string');
    requests.push({id: requests.length + 1, utc: new Date().toISOString(), path: req.url, body});
    fs.writeFileSync(path.join(root, 'http-requests.json'), JSON.stringify(requests, null, 2));
    const last = body.messages.at(-1);
    const delta = last.role === 'tool'
      ? {content: `QUESTION_RESULT ${prompt}\n${last.content}`}
      : {tool_calls: [{index: 0, id: `question-${requests.length}`, type: 'function', function: {name: 'userInput', arguments: JSON.stringify({question: `Question ${prompt}`, options: ['A', 'B', 'C'], reason: 'Explicit fixture preference'})}}]};
    res.writeHead(200, {'content-type': 'text/event-stream'});
    res.end(`data: ${JSON.stringify({choices: [{index: 0, delta, finish_reason: last.role === 'tool' ? 'stop' : 'tool_calls'}]})}\n\ndata: [DONE]\n\n`);
  } catch (error) { fixtureFailure = error; res.destroy(error); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({models: [{model: 'question-fixture', profile_id: 'question-profile', provider: 'openai-chat', model_display_name: 'Question fixture', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'question-fixture', max_context_tokens: 65536}], active_model_source: 'standard', active_model_index: 0, mode: 'reverie', auto_index: false, stream_responses: true, security: {permission_mode: 'normal', permission_level: 'full_control'}}));
fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot, coreAppRoot: appRoot, ui: {language: 'zh-CN', startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
const optionsFile = path.join(root, 'options.json');
const common = {uiRoot, projectRoot, appRoot, runtimeRoot, outputRoot: root, base: `http://127.0.0.1:${server.address().port}`};
const buildFiles = [];
function collect(folder) { for (const entry of fs.readdirSync(folder, {withFileTypes: true})) { const file = path.join(folder, entry.name); if (entry.isDirectory()) collect(file); else if (entry.isFile()) buildFiles.push({path: path.relative(uiRoot, file), sha256: sha(file)}); } }
collect(path.join(uiRoot, 'dist')); collect(path.join(uiRoot, 'dist-electron'));
fs.writeFileSync(path.join(root, 'ui-build-manifest.json'), JSON.stringify(buildFiles, null, 2));
async function phase(name, extra = {}) {
  fs.writeFileSync(optionsFile, JSON.stringify({...common, phase: name, ...extra}));
  const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-question-probe.cjs'), optionsFile], {cwd: uiRoot, windowsHide: true, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(','), no_proxy: [process.env.no_proxy, '127.0.0.1', 'localhost'].filter(Boolean).join(',')}, stdio: ['ignore', 'pipe', 'pipe']});
  const chunks = []; child.stdout.on('data', data => chunks.push(data)); child.stderr.on('data', data => chunks.push(data));
  const timer = setTimeout(() => child.kill(), 100_000);
  let code;
  try { code = await new Promise((resolve, reject) => {child.once('exit', resolve); child.once('error', reject);}); } finally {clearTimeout(timer);}
  fs.writeFileSync(path.join(root, `electron-${name}.log`), Buffer.concat(chunks));
  processes.push({phase: name, pid: child.pid, exit_code: code});
  fs.writeFileSync(path.join(root, 'processes.json'), JSON.stringify(processes, null, 2));
  if (fixtureFailure) throw fixtureFailure;
  assert.equal(code, 0, `Electron ${name} failed; see ${path.join(root, `${name}-failed.json`)}`);
  const failureFile = path.join(root, `${name}-failed.json`);
  assert(!fs.existsSync(failureFile), fs.existsSync(failureFile) ? fs.readFileSync(failureFile, 'utf8') : '');
  const record = JSON.parse(fs.readFileSync(path.join(root, `${name}.json`), 'utf8'));
  checks.push(...record.checks);
  return record;
}
try {
  await phase('ordinary');
  await phase('aio');
  const pending = await phase('pending');
  const count = requests.length;
  const recovered = await phase('restart', {pending, requestCount: count});
  assert.notEqual(pending.pid, recovered.pid);
  for (const file of buildFiles) assert.equal(sha(path.join(uiRoot, file.path)), file.sha256, `Built UI changed during verification: ${file.path}`);
  const paths = recovered.paths;
  const report = {passed: true, scope: 'Actual Electron renderer/preload/host and Rust; loopback protocol evidence only.', checks, processes, requests: requests.length, paths, kernel_sha256: sha(paths.kernelPath), uiBuildManifestSha256: sha(path.join(root, 'ui-build-manifest.json')), runner_sha256: sha(new URL(import.meta.url)), probe_sha256: sha(path.join(repository, 'scripts/verification/rust-electron-question-probe.cjs')), limitations: ['No external provider/model quality or physical clipboard/IME acceptance.', 'Normal pending question restart only; AiO restart and abnormal process termination are not covered.']};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failed.json'), JSON.stringify({passed: false, error: String(error.stack || error), checks, processes, requests: requests.length}, null, 2));
  console.error(error); process.exitCode = 1;
} finally { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); }
