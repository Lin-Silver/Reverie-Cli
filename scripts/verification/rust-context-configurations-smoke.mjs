import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument || !outputArgument) throw Error('Usage: rust-context-configurations-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(exeArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, '项目😀'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const xml = '<?xml version="1.0"?>\n<!-- <fake title="wrong"/> -->\n<game>\n  <renderer\n      title="中文😀 &amp; Vulkan">\n    <![CDATA[literal <not_a_node>]]>\n    <path>assets/world.tmx</path>\n  </renderer>\n</game>\n';
const ini = '[DEFAULT]\nregion = 原始默认\n[renderer]\nTITLE = 中文😀 Vulkan\nscript = first\n  second\n';
const toml = 'title = "配置😀"\n"engine.mode" = "safe"\n[renderer]\nname = "Vulkan"\nscript = """\nline one\n[fake_table]\nline three"""\n[[renderer.layers]]\nname = "background"\n[[renderer.layers]]\nname = "foreground"\n[renderer.options]\nsize = { width = 1280, height = 720 }\n';
const yaml = 'title: 配置😀\nrenderer: &render\n  backend: Vulkan\n  script: |-\n    source one\n    fake_key: scalar text\n  options: {width: 1280, height: 720}\npasses:\n  - name: geometry\n    enabled: true\ncopy: *render\nold: &old {name: 原始}\nold: {name: 当前}\nalias: *old\n';
const fixtures = {
  'settings.xml': xml, 'render.ini': ini,
  'graphics.toml': toml, 'broken.toml': 'engine.mode = "safe"\nengine.mode = "duplicate"\n',
  'encoding.toml': Buffer.from([0x78, 0x3d, 0x22, 0xff, 0x22, 0x0a]),
  'scene.yaml': yaml,
  'broken.yaml': 'first: &x old\nsecond: &x new\nuse: *x\n',
  'encoding.yml': Buffer.from('7469746c653a20ff0a', 'hex'),
  'broken.xml': '<game>\n<renderer>broken</wrong>\n</game>\n',
  'tiles.tsx': '<tileset name="地形"><tile id="0"/><tile id="1"/></tileset>\n',
  'view.tsx': 'export function View() { return <div title="native TSX">hello</div>; }\n',
};
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
for (const [filename, body] of Object.entries(fixtures)) fs.writeFileSync(path.join(project, filename), body);
const checks = [], invocations = [], requests = [], exits = [], readbacks = [];
let bridge, data, stage, providerFailure;
const server = http.createServer(async (request, response) => {
  try {
    let bytes = ''; for await (const chunk of request) bytes += chunk;
    const body = JSON.parse(bytes); requests.push(body);
    let message;
    if (body.messages.at(-1).role === 'tool') {
      stage.actual = body.messages.at(-1).content;
      assert(stage.actual.includes('[REVERIE CONTEXT ENGINE]'));
      assert(stage.actual.includes(stage.expectedBody));
      assert(stage.actual.includes(stage.expectedSha));
      assert(Math.floor(Array.from(stage.actual).length / 4) <= 1200);
      message = {role: 'assistant', content: stage.actual};
    } else {
      assert(body.tools.some(tool => tool.function.name === 'codebase-retrieval'));
      message = {role: 'assistant', content: null, tool_calls: [{id: crypto.randomUUID(), type: 'function', function: {
        name: stage.alias, arguments: JSON.stringify(stage.arguments),
      }}]};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {providerFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  stream_responses: false, api_max_retries: 0,
  models: [{model: 'config-fixture', profile_id: 'config-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'LOCAL_CONFIG_FIXTURE'}],
  active_model_source: 'standard', active_model_index: 0,
  security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
function cli(...args) {
  const result = spawnSync(executable, ['--context-engine', ...args], {encoding: 'utf8', windowsHide: true, timeout: 30000});
  invocations.push({args, exit_code: result.status, stdout: result.stdout, stderr: result.stderr, error: result.error?.message});
  assert.ifError(result.error); assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout);
}
async function open() {
  bridge = startBridge(executable, project, app, {NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const state = await bridge.request('initialize', {projectRoot: project});
  assert.equal(state.type, 'state'); data = state.state.workspace.project_data_dir;
}
async function close() {
  await bridge.request('shutdown'); const exit = await bridge.closed; exits.push(exit);
  assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
  fs.writeFileSync(path.join(root, `events-${exits.length}.json`), JSON.stringify(bridge.events, null, 2));
  bridge = undefined;
}
async function agent(alias, arguments_, expectedBody, expectedSha) {
  const session = (await bridge.request('createSession', {name: 'Configuration source identity'})).session;
  stage = {alias, arguments: {...arguments_, max_tokens: 1200, include_body: true}, expectedBody, expectedSha};
  const reply = await bridge.request('runPrompt', {sessionId: session.id, runId: crypto.randomUUID(),
    prompt: 'Read this explicitly requested configuration source.', stream: false}, 60000);
  assert.ifError(providerFailure); assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true);
  const db = new DatabaseSync(path.toNamespacedPath(path.join(data, 'conversations.sqlite3')), {readOnly: true});
  try {
    const rows = db.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(session.id);
    const original = rows.map(row => JSON.parse(row.payload)).findLast(message => message.role === 'tool');
    assert(original); const result = JSON.parse(original.content), details = JSON.parse(result.output);
    assert.equal(result.success, true); const projection = result.data.model_context;
    assert.equal(projection.content, stage.actual); assert.equal(reply.result.output_text, stage.actual);
    assert.equal(projection.characters, Array.from(stage.actual).length);
    assert.equal(projection.estimated_tokens, Math.floor(projection.characters / 4));
    assert(details.evidence.some(item => item.content.includes(expectedBody) && item.content_hash === expectedSha));
    for (const fragment of projection.fragments) {
      const actual = Buffer.from(stage.actual).subarray(fragment.context_start_byte, fragment.context_end_byte).toString('utf8');
      assert.equal(actual, fragment.rendered_text); assert.equal(hash(Buffer.from(actual)), fragment.fragment_sha256);
      assert(fragment.end_line - fragment.start_line < 72);
    }
    assert(projection.fragments.length); readbacks.push({session: session.id, original, details, projection});
    return details;
  } finally {db.close();}
}
try {
  const database = path.join(root, 'context.sqlite3');
  assert.equal(cli('index', project, database).indexed, Object.keys(fixtures).length);
  const lookup = request => cli('lookup', database, JSON.stringify(request));
  const file = lookup({query_type: 'file', query: 'settings.xml'});
  assert.equal(file.structural_parse?.backend, 'reverie_xml'); assert.equal(file.structural_parse.status, 'ready');
  const attribute = lookup({query_type: 'symbol', query: 'settings.game.renderer.@title'});
  assert.equal(attribute.symbol.start_line, 5); assert.equal(attribute.symbol.end_line, 5);
  assert(attribute.symbol.signature.includes('中文😀 & Vulkan'));
  assert.equal(attribute.evidence[0].content_hash, hash(Buffer.from(xml)));
  assert(attribute.evidence[0].content.includes('&amp;'));
  const option = lookup({query_type: 'symbol', query: 'render.renderer.script'});
  assert.equal(option.symbol.start_line, 5); assert.equal(option.symbol.end_line, 6);
  assert.equal(lookup({query_type: 'file', query: 'render.ini'}).structural_parse.backend, 'native_ini');
  assert.equal(lookup({query_type: 'file', query: 'broken.xml'}).structural_parse.status, 'syntax_error');
  assert.equal(lookup({query_type: 'file', query: 'tiles.tsx'}).structural_parse.backend, 'reverie_xml');
  assert.equal(lookup({query_type: 'symbol', query: 'view.View'}).symbol.language, 'typescript');
  assert.equal(lookup({query_type: 'file', query: 'graphics.toml'}).structural_parse.backend, 'reverie_toml');
  for (const [query, first, last] of [
    ['graphics."engine.mode"', 2, 2], ['graphics.renderer.script', 5, 8],
    ['graphics.renderer.layers.name', 10, 10], ['graphics.renderer.layers[2].name', 12, 12],
    ['graphics.renderer.options.size.height', 14, 14],
  ]) {
    const value = lookup({query_type: 'symbol', query});
    assert.equal(value.symbol.start_line, first); assert.equal(value.symbol.end_line, last);
    assert.equal(value.evidence[0].content_hash, hash(Buffer.from(toml)));
  }
  for (const [query, status] of [['broken.toml', 'syntax_error'], ['encoding.toml', 'invalid_encoding']]) {
    const value = lookup({query_type: 'file', query});
    assert.equal(value.structural_parse.status, status); assert.equal(value.symbols.length, 0);
  }
  const yamlFile = lookup({query_type: 'file', query: 'scene.yaml'});
  assert(yamlFile.structural_parse, 'Actual product is missing the self-developed YAML structural lane');
  assert.equal(yamlFile.structural_parse.backend, 'reverie_yaml');
  assert.equal(yamlFile.structural_parse.status, 'ready');
  assert.equal(yamlFile.structural_parse.tag_construction, 'disabled');
  for (const [query, first, last] of [
    ['scene.renderer.script', 4, 6], ['scene.renderer.options.width', 7, 7],
    ['scene.passes', 8, 10], ['scene.old.name', 13, 13], ['scene.alias', 14, 14],
  ]) {
    const value = lookup({query_type: 'symbol', query});
    assert.equal(value.symbol.start_line, first); assert.equal(value.symbol.end_line, last);
    assert.equal(value.evidence[0].content_hash, hash(Buffer.from(yaml)));
    assert.equal(value.evidence[0].content, yaml.split('\n').slice(first - 1, last).join('\n'));
  }
  assert.equal(lookup({query_type: 'file', query: 'broken.yaml'}).structural_parse.status, 'syntax_error');
  const yamlEncoding = lookup({query_type: 'file', query: 'encoding.yml'});
  assert.equal(yamlEncoding.structural_parse.status, 'ready');
  assert.equal(yamlEncoding.structural_parse.source_decoding, 'legacy_latin1');
  assert.equal(yamlEncoding.content_hash, hash(fixtures['encoding.yml']));
  const alias = lookup({query_type: 'dependencies', query: 'scene.alias', direction: 'outgoing'});
  assert.equal(alias.references.length, 1); assert.equal(alias.references[0].dep_type, 'yaml_alias');
  assert.equal(alias.references[0].line, 14);
  const anchorSymbol = alias.references[0].to_symbol; assert(anchorSymbol);
  const anchor = lookup({query_type: 'symbol', query: anchorSymbol});
  assert.equal(anchor.symbol.name, '&old'); assert.equal(anchor.symbol.start_line, 12);
  assert.equal(anchor.evidence[0].content, 'old: &old {name: 原始}');
  assert(!lookup({query_type: 'search', query: 'scene.renderer.fake_key'}).symbols.length);
  assert(!lookup({query_type: 'search', query: 'scene.passes.name'}).symbols.length);
  const outline = lookup({query_type: 'outline', query: 'settings.xml'});
  assert(!JSON.stringify(outline).includes('settings.fake'));
  checks.push('Actual CLI exposes self-developed XML/INI/TOML/YAML spans, alias identities, syntax/decoding status, original bytes and TSX disambiguation');
  const db = new DatabaseSync(path.toNamespacedPath(database), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    assert(db.prepare('SELECT analysis_version FROM state').get().analysis_version >= 7);
    const row = db.prepare("SELECT start_line,end_line,parent_symbol FROM chunks WHERE symbol='settings.game.renderer.@title'").get();
    assert.deepEqual({...row}, {start_line: 5, end_line: 5, parent_symbol: 'settings.game.renderer'});
    const tomlRow = db.prepare("SELECT start_line,end_line,parent_symbol FROM chunks WHERE symbol='graphics.renderer.layers[2].name'").get();
    assert.deepEqual({...tomlRow}, {start_line: 12, end_line: 12, parent_symbol: 'graphics.renderer.layers[2]'});
    const yamlRow = db.prepare("SELECT start_line,end_line,parent_symbol FROM chunks WHERE symbol='scene.renderer.script'").get();
    assert.deepEqual({...yamlRow}, {start_line: 4, end_line: 6, parent_symbol: 'scene.renderer'});
    const yamlEdge = db.prepare("SELECT target_symbol,line FROM symbol_references WHERE source_symbol='scene.alias' AND kind='yaml_alias'").get();
    assert.deepEqual({...yamlEdge}, {target_symbol: anchorSymbol, line: 14});
  } finally {db.close();}
  checks.push('Independent SQLite readback verifies structural persistence, parent, analysis version and integrity');
  await open(); assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  for (const alias of ['codebase-retrieval', 'codebase_retrieval']) {
    const details = await agent(alias, {query_type: 'symbol', query: 'settings.game.renderer.@title'},
      '      title="中文😀 &amp; Vulkan">', hash(Buffer.from(xml)));
    assert.equal(details.symbol.start_line, 5);
    const tomlDetails = await agent(alias, {query_type: 'symbol', query: 'graphics.renderer.script'},
      'script = """\nline one\n[fake_table]\nline three"""', hash(Buffer.from(toml)));
    assert.equal(tomlDetails.symbol.start_line, 5); assert.equal(tomlDetails.symbol.end_line, 8);
    const yamlDetails = await agent(alias, {query_type: 'symbol', query: 'scene.renderer.script'},
      '  script: |-\n    source one\n    fake_key: scalar text', hash(Buffer.from(yaml)));
    assert.equal(yamlDetails.symbol.start_line, 4); assert.equal(yamlDetails.symbol.end_line, 6);
    const yamlAnchor = await agent(alias, {query_type: 'symbol', query: anchorSymbol},
      'old: &old {name: 原始}', hash(Buffer.from(yaml)));
    assert.equal(yamlAnchor.symbol.start_line, 12);
  }
  checks.push('Both real Agent tool aliases pass original configuration body through renderer into the next Provider request');
  await close(); await open();
  const recalled = await bridge.request('queryContext', {query: 'Vulkan', strategy: 'basic'});
  assert.equal(recalled.type, 'context.results'); assert(recalled.results.some(hit => hit.file_path === 'settings.xml'));
  await agent('codebase-retrieval', {query_type: 'symbol', query: 'graphics.renderer.layers[2].name'},
    'name = "foreground"', hash(Buffer.from(toml)));
  await agent('codebase_retrieval', {query_type: 'symbol', query: 'scene.alias'},
    'alias: *old', hash(Buffer.from(yaml)));
  const changed = '<game>\n  <renderer title="新的 Direct3D"/>\n</game>\n';
  fs.writeFileSync(path.join(project, 'settings.xml'), changed);
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  const latest = await agent('codebase-retrieval', {query_type: 'symbol', query: 'settings.game.renderer.@title'},
    '  <renderer title="新的 Direct3D"/>', hash(Buffer.from(changed)));
  assert.equal(latest.symbol.start_line, 2); assert(!latest.evidence.some(item => item.content_hash === hash(Buffer.from(xml))));
  const changedToml = '[renderer]\nname = "新的 Direct3D"\n';
  fs.writeFileSync(path.join(project, 'graphics.toml'), changedToml);
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  const latestToml = await agent('codebase_retrieval', {query_type: 'symbol', query: 'graphics.renderer.name'},
    'name = "新的 Direct3D"', hash(Buffer.from(changedToml)));
  assert.equal(latestToml.symbol.start_line, 2);
  assert(!latestToml.evidence.some(item => item.content_hash === hash(Buffer.from(toml))));
  const changedYaml = 'renderer:\n  backend: 新的 Direct3D\n';
  fs.writeFileSync(path.join(project, 'scene.yaml'), changedYaml);
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  const latestYaml = await agent('codebase_retrieval', {query_type: 'symbol', query: 'scene.renderer.backend'},
    '  backend: 新的 Direct3D', hash(Buffer.from(changedYaml)));
  assert.equal(latestYaml.symbol.start_line, 2);
  assert(!latestYaml.evidence.some(item => item.content_hash === hash(Buffer.from(yaml))));
  fs.unlinkSync(path.join(project, 'scene.yaml'));
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  assert(!(await bridge.request('queryContext', {query: 'scene.yaml', strategy: 'basic'})).results.some(hit => hit.file_path === 'scene.yaml'));
  fs.unlinkSync(path.join(project, 'broken.xml'));
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  assert(!(await bridge.request('queryContext', {query: 'broken.xml', strategy: 'basic'})).results.some(hit => hit.file_path === 'broken.xml'));
  await close(); assert.ifError(providerFailure);
  checks.push('Second Rust process reads persistent structures; edit and deletion refresh evidence without returning the old source identity');
  const report = {schema: 'reverie.context-configurations-smoke.v3', passed: true, finished_at: new Date().toISOString(),
    executable, executable_sha256: hash(fs.readFileSync(executable)), script_sha256: hash(fs.readFileSync(new URL(import.meta.url))),
    fixtures: Object.entries(fixtures).map(([file, body]) => ({file, sha256: hash(Buffer.from(body))})),
    checks, invocations, requests: requests.length, exits,
    scope: 'Actual configuration CLI/JSONL SDK/Agent/Provider/SQLite/restart slice; not full-format conformance, formal quality/performance or other platforms.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, provider_error: providerFailure?.stack, checks, invocations, exits}, null, 2));
  throw error;
} finally {
  fs.writeFileSync(path.join(root, 'provider-requests.json'), JSON.stringify(requests, null, 2));
  fs.writeFileSync(path.join(root, 'independent-readback.json'), JSON.stringify(readbacks, null, 2));
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
