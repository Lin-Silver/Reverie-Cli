import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {createRequire} from 'node:module';
import {stripVTControlCharacters} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie.exe');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/nvidia-terminal');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '工作区😀');
const appRoot = path.join(root, 'application');
fs.mkdirSync(project, {recursive: true});
fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true});
const configFile = path.join(appRoot, '.reverie/config.json');
const config = () => JSON.parse(fs.readFileSync(configFile, 'utf8'));
const builtin = JSON.parse(fs.readFileSync('ReverieCli-rs/resources/nvidia-catalog.json', 'utf8'));
const checks = [], catalogRequests = [];
const secrets = ['literal-nvidia-private-fixture', 'cancelled-nvidia-private-fixture', 'inline-nvidia-private-fixture'];
const server = http.createServer((request, response) => {
  catalogRequests.push({url: request.url, authorization: request.headers.authorization});
  response.writeHead(200, {'content-type': 'application/json'});
  response.end(JSON.stringify({data: (request.url.startsWith('/nvidia/') ? builtin : [{id: 'Qwen/Qwen3.8-27B'}]).map(row => ({id: row.id}))}));
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const origin = `http://127.0.0.1:${server.address().port}`;
fs.writeFileSync(configFile, JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false,
  active_model_source: 'standard', active_model_index: 0,
  models: [{model: 'terminal-fixture', profile_id: 'terminal-fixture', provider: 'openai-chat', base_url: origin + '/manual/v1', api_key: 'manual-fixture'}],
  nvidia: {api_url: origin + '/nvidia/v1', api_key_env: 'REVERIE_NVIDIA_TERMINAL_KEY'},
  modelscope: {api_url: origin + '/modelscope/v1', api_key_env: 'REVERIE_NVIDIA_TERMINAL_KEY'}}));
const environment = {...process.env, REVERIE_NVIDIA_TERMINAL_KEY: 'environment-fixture', REVERIE_APP_ROOT: appRoot,
  NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')};
const require = createRequire(import.meta.url);
const pty = require(path.resolve('ReverieCli-ui/node_modules/node-pty'));
const {Terminal} = require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display = new Terminal({allowProposedApi: true, cols: 120, rows: 36, scrollback: 2000});
let terminal, terminalExit, bridge, output = '', report;
const replies = display.onData(bytes => terminal?.write(bytes));
const viewport = () => Array.from({length: display.rows}, (_, index) => display.buffer.active.getLine(display.buffer.active.viewportY + index)?.translateToString(true) || '').join('\n');
async function until(condition, label) {
  fs.writeFileSync(path.join(root, 'last-phase.txt'), label);
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {if (await condition()) return; await delay(25);}
  throw new Error(`Timed out: ${label}; exit=${JSON.stringify(terminalExit)}`);
}
async function command(text, condition, label = text) {
  terminal.write(text + '\r');
  await until(condition, label);
}
async function sdk(action, payload = {}, type) {
  const reply = await bridge.request(action, {projectRoot: project, ...payload});
  if (type) assert.equal(reply.type, type, JSON.stringify(reply));
  else assert.notEqual(reply.type, 'error', JSON.stringify(reply));
  return reply;
}
try {
  bridge = startBridge(executable, project, appRoot, environment);
  await bridge.ready;
  await sdk('initialize');
  const older = (await sdk('createSession', {name: 'Independent standard'}, 'session.created')).session.id;
  const current = (await sdk('createSession', {name: 'NVIDIA terminal'}, 'session.created')).session.id;
  const snapshot = async id => (await sdk('getConversationConfig', {sessionId: id})).configuration;
  const preserved = await snapshot(older);
  const currentConfig = async () => await snapshot(current);
  terminal = pty.spawn(executable, ['--project', project, '--session', current, '--no-index'], {
    name: 'xterm-256color', cols: display.cols, rows: display.rows, cwd: project, env: environment,
  });
  terminal.onData(bytes => {output += bytes; display.write(bytes);});
  terminal.onExit(event => {terminalExit = event;});
  await until(() => stripVTControlCharacters(output).includes('Use /help for commands'), 'terminal startup');
  await command('/nvidia status', () => stripVTControlCharacters(output).includes('API key: environment'), 'NVIDIA status resolves environment credential');
  checks.push('Real ConPTY NVIDIA status with resolved credential and source identity');
  await command('/nvidia endpoint /custom/chat/completions', () => config().nvidia.endpoint === '/custom/chat/completions');
  assert.equal(config().nvidia.api_url, origin + '/nvidia/v1');
  await command('/nvidia endpoint clear', () => config().nvidia.endpoint === '');
  await command('/nvidia endpoint', () => viewport().includes('endpoint override'));
  terminal.write('/native/chat/completions\r');
  await until(() => config().nvidia.endpoint === '/native/chat/completions', 'endpoint editor saved');
  checks.push('NVIDIA endpoint overrides preserve its independent API base URL and clear/editor semantics');
  await command('/nvidia APIKEY ' + secrets[2], () => viewport().includes('Use /nvidia'), 'inline credential arguments rejected');
  terminal.write('\x1b[A');
  await until(() => viewport().includes('/nvidia endpoint'), 'private command excluded from prompt recall');
  terminal.write('\x15/nvidia LOGIN\r');
  await until(() => viewport().includes('Input masked'), 'NVIDIA credential panel');
  terminal.write(secrets[0]);
  await until(() => viewport().includes('********'), 'literal key masked');
  terminal.write('\r');
  await until(() => config().nvidia.api_key === secrets[0] && !config().nvidia.api_key_env, 'literal replaces environment key');
  await command('/nvidia key', () => viewport().includes('Input masked'));
  terminal.write(secrets[1] + '\x03');
  await until(() => !viewport().includes('Input masked'), 'credential edit cancelled');
  assert.equal(config().nvidia.api_key, secrets[0]);
  await command('/nvidia key-env REVERIE_NVIDIA_TERMINAL_KEY', () => config().nvidia.api_key_env === 'REVERIE_NVIDIA_TERMINAL_KEY' && !config().nvidia.api_key);
  checks.push('NVIDIA literal/env credentials, cancellation and private recall preserve secret boundaries');
  await command('/nvidia model minimaxai/minimax-m3.1-flash xhigh', async () => (await currentConfig()).provider_settings.reasoning_effort === 'xhigh');
  await command('/nvidia thinking', () => viewport().includes('NVIDIA thinking'));
  terminal.write('\x1b');
  await until(() => !viewport().includes('NVIDIA thinking'), 'thinking picker cancelled');
  await command('/nvidia effort high', async () => (await currentConfig()).provider_settings.reasoning_effort === 'high');
  await command('/nvidia use', () => config().active_model_source === 'nvidia');
  assert.equal((await currentConfig()).model_ref.source, 'nvidia');
  assert.equal((await currentConfig()).model_ref.model, 'minimaxai/minimax-m3.1-flash');
  assert.deepEqual(await snapshot(older), preserved);
  const future = (await sdk('createSession', {name: 'After NVIDIA activation'})).session.id;
  assert.equal((await snapshot(future)).model_ref.source, 'nvidia');
  checks.push('MiniMax xhigh/thinking controls and activation preserve older sessions and future defaults');
  for (const source of ['modelscope', 'nvidia']) {
    await command('/' + source + ' refresh', () => catalogRequests.some(request => request.url === `/${source}/v1/models`));
    await until(() => viewport().includes('Choose model'), source + ' refreshed picker');
    terminal.write('\x1b');
    await until(() => !viewport().includes('Choose model'), source + ' picker cancelled');
  }
  assert.deepEqual(catalogRequests.map(request => request.url), ['/modelscope/v1/models', '/nvidia/v1/models']);
  assert(catalogRequests.every(request => request.authorization === 'Bearer environment-fixture'));
  assert.equal((await currentConfig()).model_ref.source, 'nvidia');
  checks.push('Each named source refreshes its own authenticated HTTP catalog while NVIDIA is active');
  await command('/quit', () => terminalExit);
  assert.equal(terminalExit.exitCode, 0);
  const history = (await sdk('getSession', {sessionId: current, select: false, limit: 1000})).session;
  for (const secret of secrets) {
    assert(!stripVTControlCharacters(output).includes(secret), 'credential in terminal output');
    assert(!JSON.stringify(history).includes(secret), 'credential in conversation history');
  }
  await sdk('shutdown');
  assert.equal((await bridge.closed).code, 0);
  report = {schema: 'reverie.nvidia-terminal-smoke.v1', passed: true, root, executable,
    executable_sha256: crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex'),
    checks, catalogRequests: catalogRequests.map(({url}) => ({url})),
    scope: 'Actual Windows ConPTY, Rust kernel, stored configuration/session ownership and loopback HTTP; not real NVIDIA inference or physical keyboard/IME.'};
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, checks, error: String(error), stack: error.stack}, null, 2));
  console.error(String(error));
  process.exitCode = 1;
} finally {
  fs.writeFileSync(path.join(root, 'terminal.txt'), output);
  fs.writeFileSync(path.join(root, 'screen.txt'), viewport());
  replies.dispose();
  display.dispose();
  if (terminal && !terminalExit) terminal.kill();
  if (bridge?.child.exitCode === null) {await bridge.request('shutdown').catch(() => {}); await bridge.closed;}
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}
if (report) {fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2)); console.log(JSON.stringify({passed: true, checks: checks.length, root}));}
if (process.platform === 'win32') process.exit(process.exitCode || 0);
