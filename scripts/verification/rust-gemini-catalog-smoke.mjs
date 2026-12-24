// Exercise only the Gemini model catalog in the native SDK bridge.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [exe, output] = process.argv.slice(2).map(value => path.resolve(value));
assert(exe && output, 'Usage: node rust-gemini-catalog-smoke.mjs <reverie.exe> <output>');
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'catalog-'));
const app = path.join(root, 'app');
const project = path.join(root, 'project');
const configuration = path.join(app, '.reverie', 'config.json');
for (const directory of [path.dirname(configuration), project]) fs.mkdirSync(directory, {recursive: true});

const traffic = [];
const nextToken = 'opaque+cursor/2=&';
const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  traffic.push({
    pathname: url.pathname,
    query: [...url.searchParams.entries()],
    method: req.method,
    hasCredentials: ['authorization', 'x-api-key', 'x-goog-api-key'].some(name => name in req.headers),
  });
  const page = traffic.length;
  if (req.method !== 'GET' || url.pathname !== '/fixture/v1beta3/models' || page > 2) {
    res.writeHead(404).end();
    return;
  }
  const id = page === 1 ? 'gemini-fixture-a' : 'gemini-fixture-b';
  res.writeHead(200, {'content-type': 'application/json'});
  res.end(JSON.stringify({
    models: [{name: 'models/' + id, displayName: id, supportedGenerationMethods: ['generateContent']}],
    ...(page === 1 ? {nextPageToken: nextToken} : {}),
  }));
});
await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
const origin = 'http://127.0.0.1:' + server.address().port;
fs.writeFileSync(configuration, JSON.stringify({
  auto_index: false,
  models: [],
  custom_providers: {providers: [{
    id: 'fixture-page-isolated-04bc',
    name: 'Hermetic paged Gemini',
    base_url: origin + '/fixture/v1beta3/models?pageSize=1&pageToken=start',
    format: 'gemini',
    api_key_env: 'REVERIE_PAGE_ISOLATED_NO_KEY_04BC',
  }]},
}));
let bridge;
let report = {sha256: createHash('sha256').update(fs.readFileSync(exe)).digest('hex'), traffic};
try {
  bridge = startBridge(exe, project, app, {
    REVERIE_PAGE_ISOLATED_NO_KEY_04BC: '',
    FIXTURE_PAGE_ISOLATED_04BC_API_KEY: '',
    HTTP_PROXY: 'http://127.0.0.1:1',
    HTTPS_PROXY: 'http://127.0.0.1:1',
    NO_PROXY: '127.0.0.1,localhost',
  });
  await bridge.ready;
  await bridge.request('initialize');
  const result = await bridge.request('refreshCustomProviderModels', {providerId: 'fixture-page-isolated-04bc'});
  report = {...report, resultType: result.type, error: result.error};
  assert.deepEqual(traffic, [
    {pathname: '/fixture/v1beta3/models', query: [['pageSize', '1'], ['pageToken', 'start']], method: 'GET', hasCredentials: false},
    {pathname: '/fixture/v1beta3/models', query: [['pageSize', '1'], ['pageToken', nextToken]], method: 'GET', hasCredentials: false},
  ]);
  assert.notEqual(result.type, 'error', result.error);
  const models = result.provider?.models;
  assert(Array.isArray(models), 'SDK response did not include the resolved provider catalog');
  assert.deepEqual(models.map(row => row.id).sort(), ['gemini-fixture-a', 'gemini-fixture-b']);
  assert(!JSON.stringify(result).includes('pageSize'), 'directory query leaked through SDK URL fields');
  assert(!JSON.stringify(result).includes(nextToken));
  await bridge.request('shutdown');
  assert.equal((await bridge.closed).code, 0);
  report.passed = true;
} catch (error) {
  report.passed = false;
  report.assertion = error.message;
  throw error;
} finally {
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({root, ...report}));
  if (bridge?.child.exitCode === null) {
    bridge.child.stdin.end();
    await bridge.closed;
  }
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
}

