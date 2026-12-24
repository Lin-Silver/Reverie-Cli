import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import readline from 'node:readline';
import {spawn} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const secret = 'fixture-private-secret';
const tools = ['echo', 'fail', 'progress', 'rotate', 'hang', 'rpc_error'].map(name => ({name, description: `Fixture ${name}`, inputSchema: {type: 'object'}}));
tools[0].inputSchema = {type: 'object', required: ['message'], $defs: {message: {type: 'string'}}, properties: {message: {$ref: '#/$defs/message'}}};
const business = {nested: [null, true, 7, '原文😀', []], label: secret};
const note = {uri: 'fixture://note', text: '  原文😀\r\n  ', _meta: {secret}, extra: business};
const resourceCases = {
  'bad-contents': {contents: {}},
  'bad-resource-item': {contents: [{uri: 7, text: 'fixture resource'}]},
  'bad-resource-payload': {contents: [{uri: 'fixture://bad-resource-payload'}]},
  'bad-missing': {},
  'bad-meta': {contents: [], _meta: null},
  'bad-second': {contents: [note, null]},
  'bad-uri': {contents: [{uri: 'relative/path', text: 'bad'}]},
  'bad-text': {contents: [{uri: note.uri, text: 7}]},
  'bad-blob': {contents: [{uri: note.uri, blob: '*'}]},
  'bad-mime': {contents: [{...note, mimeType: false}]},
  'bad-item-meta': {contents: [{...note, _meta: []}]},
  empty: {contents: []},
  text: {contents: [note, {uri: 'urn:fixture:empty', text: ''}], extra: business, _meta: {secret}},
  blob: {contents: [{uri: 'fixture://blob', blob: 'AQI=', mimeType: 'application/octet-stream'}, {uri: 'urn:fixture:both', text: 'kept', blob: ''}, {uri: 'urn:fixture:empty', blob: ''}], extra: {preserve: true}},
};
const promptCase = content => ({messages: [{role: 'user', content}]});
const link = {type: 'resource_link', name: 'fixture', uri: note.uri, description: 'linked resource'};
const icon = {src: 'https://example.test/icon.png', sizes: ['32x32'], theme: 'dark', mimeType: 'image/png', extra: true};
const novemberCases = {
  'bad-icon-src': promptCase({...link, icons: [{...icon, src: 'relative'}]}),
  'bad-icon-theme': promptCase({...link, icons: [icon, {...icon, theme: 'blue'}]}),
  icons: promptCase({...link, icons: [icon]}),
};
const promptCases = {
  'bad-messages': {messages: {}},
  'bad-message': {messages: [{role: 'system', content: {type: 'text', text: 'bad'}}]},
  'bad-content': promptCase({type: 'unknown'}),
  'bad-missing': {},
  'bad-second': {messages: [{role: 'assistant', content: link}, false]},
  'bad-meta': {messages: [], _meta: []},
  'bad-description': {messages: [], description: false},
  'bad-block': promptCase([]),
  'bad-text': promptCase({type: 'text', text: null}),
  'bad-image': promptCase({type: 'image', mimeType: 'image/png', data: '?'}),
  'bad-audio': promptCase({type: 'audio', data: 'AQI='}),
  'bad-link': promptCase({type: 'resource_link', uri: note.uri}),
  'bad-size': promptCase({...link, size: 1.5}),
  'bad-embedded': promptCase({type: 'resource', resource: {uri: note.uri, blob: 0}}),
  'bad-block-meta': promptCase({...link, _meta: 7}),
  'bad-audience': promptCase({...link, annotations: {audience: ['system']}}),
  'bad-priority': promptCase({...link, annotations: {priority: 1.1}}),
  empty: {messages: []},
  'resource-link': {description: 'fixture prompt', messages: [{role: 'assistant', content: {...link, title: 'Note', size: 2, icons: 'June extension'}}]},
  'embedded-resource': promptCase({type: 'resource', resource: {uri: 'fixture://embedded', text: 'embedded resource'}}),
  media: {extra: business, _meta: {secret}, messages: [
    {role: 'user', extra: 7, content: {type: 'text', text: note.text, _meta: {secret}, extra: business}},
    {role: 'assistant', content: {type: 'image', mimeType: 'image/png', data: 'AQI=', annotations: {audience: ['user', 'assistant'], priority: 0, extra: true}}},
    {role: 'user', content: {type: 'audio', mimeType: 'audio/wav', data: 'AwQ='}},
    {role: 'assistant', content: {type: 'resource', resource: {uri: 'fixture://part', blob: 'BQY=', _meta: {secret}, extra: business}}},
  ]},
};
function resultFor(message) {
  if (message.method === 'initialize') return {protocolVersion: process.argv.includes('--november') ? '2025-11-25' : '2025-06-18', serverInfo: {name: 'Node native MCP fixture', version: '1'}, capabilities: {tools: {listChanged: true}, resources: {}, prompts: {}}};
  if (message.method === 'tools/list') return message.params?.cursor ? {tools: [...tools.slice(2), {name: 'app_only', inputSchema: {type: 'object'}, _meta: {ui: {visibility: ['app']}}}, {name: 'broken', inputSchema: []}]} : {tools: tools.slice(0, 2), nextCursor: 'page-two'};
  if (message.method === 'resources/list') return {resources: [{uri: 'fixture://note', name: 'fixture note'}]};
  if (message.method === 'resources/templates/list') return {resourceTemplates: [{uriTemplate: 'fixture://{name}', name: 'fixture template'}]};
  if (message.method === 'resources/read') {
    const uri = message.params.uri;
    const shape = uri.slice('fixture://'.length).split('?')[0];
    if (uri.startsWith('fixture://') && Object.hasOwn(resourceCases, shape)) return resourceCases[shape];
    return {contents: [{uri, text: 'fixture resource'}], _meta: {secret}};
  }
  if (message.method === 'prompts/list') return {prompts: [{name: 'fixture-prompt', arguments: [{name: 'name', required: true}]}]};
  if (message.method === 'prompts/get') {
    const shape = message.params.arguments?._fixture_shape;
    if (Object.hasOwn(promptCases, shape)) return promptCases[shape];
    if (Object.hasOwn(novemberCases, shape)) return novemberCases[shape];
    return {messages: [{role: 'user', content: {type: 'text', text: `Hello ${message.params.arguments.name}`}}]};
  }
  if (message.method === 'tools/call') {
    if (message.params.name === 'hang') return undefined;
    if (message.params.name === 'fail' && message.params.arguments?._fixture_result) {
      const shapes = {object: {content: [{type: 'text', text: 'fixture object result'}], structuredContent: {nested: [null, true, 7, 'literal', []]}}, null: null, boolean: true, number: 7, string: 'malformed-result-string', array: [{content: []}]};
      assert(Object.hasOwn(shapes, message.params.arguments._fixture_result));
      return shapes[message.params.arguments._fixture_result];
    }
    if (message.params.name === 'fail') return {isError: true, content: [{type: 'text', text: 'fixture tool failure'}]};
    return {content: [{type: 'text', text: `${message.params.arguments.message || message.params.name} ${secret}`}], structuredContent: {fixture: true, _meta: {secret}}, _meta: {secret}};
  }
  throw new Error(`Unexpected MCP method ${message.method}`);
}
const packet = (message, result) => message.params?.name === 'rpc_error' || message.params?.uri === 'fixture://failure'
  || message.params?.uri?.split('?')[0] === 'fixture://rpc-failure' || message.params?.arguments?._fixture_shape === 'rpc-failure'
  ? {jsonrpc: '2.0', id: message.id, error: {code: -32603, message: 'Fixture RPC failure ' + secret}}
  : {jsonrpc: '2.0', id: message.id, result};
const event = message => `event: message\ndata: ${JSON.stringify(message)}\n\n`;
function notifications(message, send) {
  if (message.params?.name === 'progress') send({jsonrpc: '2.0', method: 'notifications/progress', params: {progressToken: 'fixture', progress: 1, message: secret, _meta: {secret}}});
  if (message.params?.name === 'rotate') send({jsonrpc: '2.0', method: 'notifications/tools/list_changed', params: {}});
}

function checkReadAudit(audit, root, expected) {
  const stdio = fs.readFileSync(path.join(root, 'stdio-audit.jsonl'), 'utf8').trim().split('\n').map(line => JSON.parse(line));
  for (const endpoint of ['stdio', '/http', '/messages']) {
    const rows = endpoint === 'stdio' ? stdio.map(row => ({...row, rpc: row.method})) : audit.filter(row => row.path === endpoint);
    const reads = rows.filter(row => row.rpc === 'resources/read' || row.rpc === 'prompts/get');
    const calls = ['fixture://note', ...expected, 'fixture://failure'];
    for (const encoding of endpoint === '/http' ? ['sse', 'json'] : ['sse']) {
      for (const shape of [...Object.keys(resourceCases), 'rpc-failure']) calls.push('fixture://' + shape + (encoding === 'json' ? '?json' : ''));
      for (const shape of [...Object.keys(promptCases), 'rpc-failure']) calls.push({name: 'reader', _fixture_shape: shape, _fixture_encoding: encoding});
    }
    if (endpoint === 'stdio') {
      for (const shape of ['resource-link', ...Object.keys(novemberCases)]) calls.push({name: 'reader', _fixture_shape: shape});
    }
    assert(reads.every(row => row.rpc !== 'prompts/get' || row.tool === 'fixture-prompt'));
    assert.deepEqual(reads.map(row => row.rpc === 'resources/read' ? row.resource_uri : row.arguments), calls, endpoint + ' read order, arguments or replay');
    if (endpoint === '/http') {
      for (const row of reads) {
        const json = row.resource_uri?.endsWith('?json') || row.arguments?._fixture_encoding === 'json';
        assert.equal(row.response_content_type, json ? 'application/json' : 'text/event-stream');
      }
    }
  }
}

if (process.argv.includes('--serve-stdio')) {
  const audit = process.env.MCP_FIXTURE_AUDIT;
  const log = value => {if (audit) fs.appendFileSync(audit, JSON.stringify(value) + '\n');};
  const send = value => process.stdout.write(JSON.stringify(value) + '\n');
  let initialize;
  log({event: 'started'});
  for await (const line of readline.createInterface({input: process.stdin, crlfDelay: Infinity})) {
    const message = JSON.parse(line);
    log({method: message.method, id: message.id, resource_uri: message.params?.uri, tool: message.params?.name, ...(message.method === 'prompts/get' ? {arguments: message.params.arguments} : {}), ...(message.method === 'tools/call' && message.params.arguments?._fixture_result ? {result_shape: message.params.arguments._fixture_result, result_encoding: message.params.arguments._fixture_encoding} : {})});
    if (message.method === 'initialize') {
      initialize = message;
      send({jsonrpc: '2.0', id: 'fixture-roots', method: 'roots/list', params: {}});
    } else if (message.id === 'fixture-roots') {
      assert(message.result.roots[0].uri.startsWith('file:'));
      send(packet(initialize, resultFor(initialize)));
    } else if (message.method?.startsWith('notifications/')) {
      continue;
    } else {
      notifications(message, send);
      const result = resultFor(message);
      if (result !== undefined) send(packet(message, result));
    }
  }
  process.exit(0);
}

const repository = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const directory = path.resolve(process.argv[2] || '.runtime/rust-3.0/mcp-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const audit = [];
let stream;
let serverFailure;
let session = 0;
let rootRequest = 0;
const pendingRoots = new Map();
const server = http.createServer(async (request, response) => {
  try {
    const item = {method: request.method, path: request.url};
    audit.push(item);
    assert.equal(request.headers.authorization, `Bearer ${secret}`);
    if (request.url === '/sse' && request.method === 'GET') {
      response.writeHead(200, {'content-type': 'text/event-stream'});
      response.write('event: endpoint\ndata: /messages\n\n');
      stream = response;
      return;
    }
    if (request.method === 'DELETE') {response.writeHead(200); response.end(); return;}
    let bytes = '';
    for await (const chunk of request) bytes += chunk;
    const message = JSON.parse(bytes);
    item.rpc = message.method;
    item.id = message.id;
    if (message.method === 'resources/read') item.resource_uri = message.params.uri;
    if (message.method === 'prompts/get') item.prompt_shape = message.params.arguments?._fixture_shape || null;
    item.tool = message.params?.name;
    if (message.params?.arguments?.message !== undefined) item.message_type = typeof message.params.arguments.message;
    if (message.method === 'prompts/get') item.arguments = message.params.arguments;
    if (message.method === 'tools/call' && message.params.arguments?._fixture_result) {
      item.result_shape = message.params.arguments._fixture_result;
      item.result_encoding = message.params.arguments._fixture_encoding;
    }
    if (!message.method && pendingRoots.has(message.id)) {
      assert(message.result.roots[0].uri.startsWith('file:'));
      item.rpc = 'roots/list response';
      const complete = pendingRoots.get(message.id);
      pendingRoots.delete(message.id);
      response.writeHead(202); response.end();
      complete();
      return;
    }
    if (message.method?.startsWith('notifications/')) {response.writeHead(202); response.end(); return;}
    assert.equal(message.jsonrpc, '2.0');
    const send = value => response.write(event(value));
    const result = resultFor(message);
    if (request.url === '/messages') {
      response.writeHead(202); response.end();
      if (message.method === 'initialize') {
        const id = `fixture-roots-${++rootRequest}`;
        pendingRoots.set(id, () => stream.write(event(packet(message, result))));
        stream.write(event({jsonrpc: '2.0', id, method: 'roots/list', params: {}}));
        return;
      }
      notifications(message, value => stream.write(event(value)));
      if (result !== undefined) stream.write(event(packet(message, result)));
    } else {
      if (message.params?.arguments?._fixture_encoding === 'json' || item.resource_uri?.endsWith('?json')) {
        assert.equal(request.url, '/http');
        item.response_content_type = 'application/json';
        response.writeHead(200, {'content-type': 'application/json'});
        response.end(JSON.stringify(packet(message, result)));
        return;
      }
      item.response_content_type = 'text/event-stream';
      const headers = {'content-type': 'text/event-stream'};
      if (message.method === 'initialize') headers['mcp-session-id'] = `fixture-${++session}`;
      response.writeHead(200, headers);
      if (message.method === 'initialize') {
        const id = `fixture-roots-${++rootRequest}`;
        pendingRoots.set(id, () => response.end(event(packet(message, result))));
        send({jsonrpc: '2.0', id, method: 'roots/list', params: {}});
        return;
      }
      notifications(message, send);
      if (result !== undefined) response.end(event(packet(message, result)));
    }
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const url = `http://127.0.0.1:${server.address().port}`;
try {
  const child = spawn(process.env.CARGO || 'cargo', ['test', '--manifest-path', 'ReverieCli-rs/Cargo.toml', '-p', 'reverie-core', 'mcp::tests::native_protocol_rpc', '--locked', '--', '--ignored', '--nocapture'], {
    cwd: repository, stdio: 'inherit', env: {...process.env, REVERIE_MCP_SMOKE_ROOT: root,
      REVERIE_MCP_FIXTURE_URL: url, REVERIE_MCP_NODE: process.execPath,
      NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')}, windowsHide: true,
  });
  const code = await new Promise((resolve, reject) => {child.on('error', reject); child.on('exit', resolve);});
  if (serverFailure) throw serverFailure;
  assert.equal(code, 0);
  const checks = JSON.parse(fs.readFileSync(path.join(root, 'native-result.json'), 'utf8')).checks;
  assert(audit.some(item => item.rpc === 'notifications/cancelled'));
  assert(audit.some(item => item.method === 'DELETE'));
  const echoes = audit.filter(item => item.rpc === 'tools/call' && item.tool === 'echo');
  assert.equal(echoes.length, 2, 'Invalid arguments must not reach HTTP or SSE.');
  assert(echoes.every(item => item.message_type === 'string'));
  const raw = '  reader\r\n中文😀 ${not_expanded} \\literal  ';
  const expected = [{name: 'reader'}, {name: raw, _meta: 'literal-prompt-argument', empty: ''}];
  for (const endpoint of ['/http', '/messages']) {
    const prompts = audit.filter(item => item.path === endpoint && item.rpc === 'prompts/get' && !item.prompt_shape);
    assert.equal(prompts.length, 2, endpoint + ': invalid prompt argument values must never reach the transport.');
    assert.deepEqual(prompts.map(item => item.arguments), expected);
  }
  checkReadAudit(audit, root, expected);
  const shapes = ['object', 'null', 'boolean', 'number', 'string', 'array', 'object'];
  for (const endpoint of ['/http', '/messages']) {
    for (const encoding of endpoint === '/http' ? ['sse', 'json'] : ['sse']) {
      const replies = audit.filter(item => item.path === endpoint && item.result_encoding === encoding);
      assert.equal(replies.length, 7, endpoint + '/' + encoding + ': malformed results must never be replayed.');
      assert.deepEqual(replies.map(item => item.result_shape), shapes);
      assert(replies.every(item => item.rpc === 'tools/call' && item.tool === 'fail'));
      if (endpoint === '/http') assert(replies.every(item => item.response_content_type === (encoding === 'json' ? 'application/json' : 'text/event-stream')));
    }
  }
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({status: 'passed', root, checks, audit,
    limitations: ['Loopback fixtures verify actual Rust protocol execution; external MCP services, real OAuth and non-Windows platforms remain unverified.']}, null, 2) + '\n');
  console.log(JSON.stringify({status: 'passed', root, checks}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({status: 'failed', root, error: String(error), audit}, null, 2) + '\n');
  throw error;
} finally {server.closeAllConnections(); await new Promise(resolve => server.close(resolve));}
