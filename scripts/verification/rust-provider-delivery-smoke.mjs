// Real Rust SDK bridge; all traffic stays on ephemeral loopback listeners.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie' + (process.platform === 'win32' ? '.exe' : ''));
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/provider-delivery');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, 'project');
const app = path.join(root, 'app');
for (const folder of [project, path.join(app, '.reverie')]) fs.mkdirSync(folder, {recursive: true});

const cases = ['disconnect', 'redirect307', 'redirect308', 'ratelimit', 'unavailable', 'truncated429', 'oversize429', 'stream503', 'partial', 'tool', 'cancelRetry', 'cancelStream'];
const checks = [];
const failures = [];
let current;
let fixtureError;
let bridge;
let readyToCancel;
const key = 'synthetic-only-local-credential';
const listen = async server => {
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
  return 'http://127.0.0.1:' + server.address().port;
};
const destination = http.createServer((req, res) => {
  current.redirects++;
  req.resume();
  res.writeHead(403).end();
});
const redirected = await listen(destination);
const upstream = http.createServer(async (req, res) => {
  try {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks).toString());
    assert(req.headers['x-api-key'] === key, 'Expected synthetic Anthropic key');
    assert.equal(req.method, 'POST');
    assert.equal(req.url, '/v1/messages');
    assert.equal(body.model, 'delivery-fixture');
    assert.equal(body.stream, true);
    assert(JSON.stringify(body.messages).includes(current.scenario));
    current.requests++;
    const scenario = current.scenario;
    if (scenario === 'disconnect') return req.socket.destroy(); // Full POST received, no headers.
    if (scenario === 'cancelRetry') {
      res.writeHead(429, {'content-length': '1000'});
      res.write('{');
      res.on('close', () => { current.socketClosed = true; });
      readyToCancel();
      return;
    }
    if (scenario === 'truncated429') {
      res.writeHead(429, {'content-length': '500', connection: 'close'});
      return res.end('short');
    }
    if (scenario === 'oversize429') return res.writeHead(429).end('!'.repeat(65537));
    if (scenario === 'stream503') {
      return res.writeHead(503, {'content-type': 'Text/Event-Stream; charset=utf-8'})
        .end('data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":"partial"}}\n\n');
    }
    if (scenario.startsWith('redirect')) {
      return res.writeHead(Number(scenario.slice(-3)), {location: redirected + '/other'}).end();
    }
    if (current.requests === 1 && (scenario === 'ratelimit' || scenario === 'unavailable')) {
      return res.writeHead(scenario === 'ratelimit' ? 429 : 503, {'retry-after': '0'}).end();
    }
    res.writeHead(200, {'content-type': 'Text/Event-Stream; charset=utf-8'});
    const event = record => res.write('event: ' + record.type + '\r\ndata: ' + JSON.stringify(record) + '\r\n\r\n');
    event({type: 'message_start', message: {usage: {input_tokens: 7}}});
    if (scenario === 'tool') {
      event({type: 'content_block_start', index: 0, content_block: {type: 'tool_use', id: 't1', name: 'create_file', input: {}}});
      event({type: 'content_block_delta', index: 0, delta: {type: 'input_json_delta', partial_json: '{"path":"unexpected.txt","content":"no"}'}});
    } else {
      event({type: 'content_block_start', index: 0, content_block: {type: 'text', text: ''}});
      event({type: 'content_block_delta', index: 0, delta: {type: 'text_delta', text: 'received-once'}});
    }
    if (scenario === 'cancelStream') {
      res.on('close', () => { current.socketClosed = true; });
      readyToCancel();
      return;
    }
    if (scenario === 'partial' || scenario === 'tool') {
      event({type: 'error', error: {type: 'overloaded_error', message: 'not safe to replay'}});
    } else {
      event({type: 'content_block_stop', index: 0});
      event({type: 'message_delta', delta: {stop_reason: 'end_turn'}, usage: {output_tokens: 2}});
      event({type: 'message_stop'});
    }
    res.end();
  } catch (error) {
    fixtureError ||= error;
    res.writeHead(400).end();
  }
});
const origin = await listen(upstream);
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({
  models: [{model: 'delivery-fixture', provider: 'anthropic', base_url: origin + '/v1', api_key_env: 'REVERIE_DELIVERY_KEY'}],
  active_model_source: 'standard', active_model_index: 0, auto_index: false, stream_responses: true,
  mode: 'reverie', api_max_retries: 2, api_initial_backoff: 0, api_timeout: 10,
}));
try {
  bridge = startBridge(executable, project, app, {REVERIE_DELIVERY_KEY: key, NO_PROXY: 'localhost,127.0.0.1'});
  await bridge.ready;
  const call = async (action, payload = {}) => {
    const result = await bridge.request(action, {projectRoot: project, ...payload}, 30_000);
    if (fixtureError) throw fixtureError;
    assert.notEqual(result.type, 'error', result.error);
    assert(!JSON.stringify(result).includes(key), 'API key echoed by bridge');
    return result;
  };
  await call('initialize');
  for (const scenario of cases) {
    current = {scenario, requests: 0, redirects: 0};
    const sessionId = (await call('createSession', {name: scenario})).session.id;
    const cancellable = scenario.startsWith('cancel');
    const ready = new Promise(resolve => { readyToCancel = resolve; });
    const pending = call('runPrompt', {sessionId, runId: scenario, prompt: scenario, noIndex: true});
    if (cancellable) {
      await Promise.race([ready, pending.then(() => { throw new Error('Prompt completed before stop'); })]);
      const stop = await call('stopPrompt', {sessionId, runId: scenario});
      assert.equal(stop.type, 'run.control');
    }
    const reply = await pending;
    if (cancellable) {
      for (let n = 0; !current.socketClosed && n < 100; n++) {
        await new Promise(resolve => setTimeout(resolve, 20));
      }
      assert.equal(reply.result.state, 'cancelled');
      assert.equal(current.socketClosed, true, 'stopPrompt did not close the pending socket');
    }
    const retriable = scenario === 'ratelimit' || scenario === 'unavailable';
    current.retries = reply.events.filter(item => item.event?.type === 'model.retry').length;
    current.success = reply.result.success;
    checks.push(current);
    try {
      assert.equal(current.requests, retriable ? 2 : 1, 'unexpected number of upstream requests');
      assert.equal(current.redirects, 0, 'generation request was silently redirected');
      assert.equal(current.retries, retriable ? 1 : 0, 'unexpected retry event count');
      assert.equal(current.success, retriable);
      if (retriable) assert.equal(reply.result.output_text, 'received-once');
      if (scenario === 'partial') {
        const page = (await call('getSession', {sessionId, select: false})).session;
        assert(page.interrupted_streams.some(item => item.content === 'received-once'));
      }
      if (scenario === 'tool') assert(!fs.existsSync(path.join(project, 'unexpected.txt')));
    } catch (error) {
      failures.push({scenario, error: error.message});
    }
  }
  await bridge.request('shutdown');
  assert.equal((await bridge.closed).code, 0);
  const report = {sha256: createHash('sha256').update(fs.readFileSync(executable)).digest('hex'), checks, failures};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({root, ...report}));
  assert.deepEqual(failures, []);
} finally {
  if (bridge?.child.exitCode === null) bridge.child.kill();
  upstream.closeAllConnections();
  upstream.close();
  destination.close();
}
