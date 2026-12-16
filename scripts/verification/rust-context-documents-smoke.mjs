import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArgument, outputArgument] = process.argv.slice(2);
if (!executableArgument || !outputArgument) throw Error('Usage: node rust-context-documents-smoke.mjs <new-release-exe> <new-output-directory>');
const executable = path.resolve(executableArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, '项目😀'), app = path.join(root, 'application');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const document = '# Guide\nOverview.\n## Save & Recover\nRestore the durable journal.\n```python\n# Pseudo\n```\n## 存档 恢复\n读取原始记录。\n';
fs.writeFileSync(path.join(project, 'guide.md'), document);
fs.writeFileSync(path.join(project, 'manual.rst'), 'Recovery\n========\nRead the journal.\nNext\n----\nProceed.\n');
fs.writeFileSync(path.join(project, 'novel.txt'), '第一章 归航\n飞船越过灯塔。\n第二章 余波\n她交出了坐标。\n');
const checks = [], invocations = [], requests = [], exits = [];
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
let bridge, serverFailure;
const server = http.createServer(async (request, response) => {
  try {
    assert.equal(request.url, '/v1/chat/completions');
    let bytes = ''; for await (const chunk of request) bytes += chunk;
    const body = JSON.parse(bytes); requests.push(body);
    const last = body.messages.at(-1);
    let message;
    if (last.role === 'tool') {
      const result = JSON.parse(last.content); assert.equal(result.success, true, JSON.stringify(result));
      message = {role: 'assistant', content: result.output};
    } else {
      assert(body.tools.some(tool => tool.function.name === 'codebase-retrieval'));
      const query = JSON.parse(body.messages.findLast(message => message.role === 'user').content);
      message = {role: 'assistant', content: null, tool_calls: [{id: `doc-${requests.length}`, type: 'function', function: {
        name: query.alias || 'codebase-retrieval', arguments: JSON.stringify(query.request)
      }}]};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: true, stream_responses: false,
  models: [{model: 'fixture', profile_id: 'documents', provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'DOCUMENTS_FIXTURE'}],
  active_model_source: 'standard', active_model_index: 0, security: {permission_level: 'read_only', permission_mode: 'default'}}));
function cli(...args) {
  const result = spawnSync(executable, ['--context-engine', ...args], {encoding: 'utf8', timeout: 15000, windowsHide: true});
  invocations.push({args, exit_code: result.status, stdout: result.stdout, stderr: result.stderr, error: result.error?.message});
  assert.ifError(result.error); assert.equal(result.status, 0, result.stderr); return JSON.parse(result.stdout);
}
async function open() {
  bridge = startBridge(executable, project, app, {NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')});
  await bridge.ready; const state = await bridge.request('initialize', {projectRoot: project}); assert.equal(state.type, 'state'); return state;
}
async function close() {
  if (!bridge) return;
  await bridge.request('shutdown'); const exit = await bridge.closed; exits.push(exit); assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
  fs.writeFileSync(path.join(root, `sdk-events-${exits.length}.json`), JSON.stringify(bridge.events, null, 2)); bridge = undefined;
}
try {
  const database = path.join(root, 'cli.sqlite3');
  assert.equal(cli('index', project, database).indexed, 3);
  const lookup = request => cli('lookup', database, JSON.stringify(request));
  const section = lookup({query_type: 'file', query: 'guide.md#save--recover'});
  assert.equal(section.evidence[0].start_line, 3); assert.equal(section.evidence[0].end_line, 7);
  assert(section.evidence[0].content.includes('durable journal')); assert.equal(section.content_hash, sha(Buffer.from(document)));
  const outline = lookup({query_type: 'outline', query: 'guide.md'});
  assert(!outline.symbols.some(item => item.name === 'Pseudo'));
  assert.equal(lookup({query_type: 'symbol', query: 'manual.Recovery'}).evidence[0].end_line, 3);
  assert.equal(lookup({query_type: 'symbol', query: 'novel.第一章 归航'}).evidence[0].end_line, 2);
  checks.push('New release CLI returns actual bounded Markdown/RST/chapter bodies, scope and hash, ignoring fenced pseudo headings');
  const db = new DatabaseSync(database, {readOnly: true});
  assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
  assert.equal(db.prepare('SELECT analysis_version FROM state').get().analysis_version, 3);
  const stored = db.prepare("SELECT start_line,end_line,parent_symbol FROM chunks WHERE symbol='guide.Save & Recover'").get();
  assert.deepEqual({...stored}, {start_line: 3, end_line: 7, parent_symbol: 'guide.Guide'}); db.close();
  checks.push('Independent SQLite readback confirms durable section range, parent, analysis version and integrity');
  await open(); assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  const session = (await bridge.request('createSession', {name: 'Document integration'})).session;
  let runId = 0;
  for (const alias of ['codebase-retrieval', 'codebase_retrieval']) {
    const reply = await bridge.request('runPrompt', {sessionId: session.id, runId: `documents-${++runId}`, stream: false,
      prompt: JSON.stringify({alias, request: {query_type: 'file', query: 'guide.md#存档-恢复'}})});
    assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true, JSON.stringify(reply));
    const result = JSON.parse(reply.result.output_text); assert.equal(result.evidence[0].start_line, 8);
    assert(result.evidence[0].content.includes('读取原始记录')); assert.equal(result.evidence[0].content_hash, sha(Buffer.from(document)));
  }
  checks.push('Actual Agent tool loop receives Unicode anchor evidence through both primary tool names');
  await close(); await open();
  const found = await bridge.request('queryContext', {query: 'durable journal', strategy: 'basic'});
  assert.equal(found.type, 'context.results'); assert(found.results.some(hit => hit.content.includes('durable journal')));
  fs.writeFileSync(path.join(project, 'guide.md'), '# Guide\n## 存档 恢复\n新的原始记录。\n');
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  const changed = await bridge.request('runPrompt', {sessionId: session.id, runId: `documents-${++runId}`, stream: false,
    prompt: JSON.stringify({request: {query_type: 'file', query: 'guide.md#存档-恢复'}})});
  assert.equal(changed.result.success, true); const latest = JSON.parse(changed.result.output_text);
  assert.equal(latest.evidence[0].start_line, 2); assert(latest.evidence[0].content.includes('新的原始记录'));
  assert.notEqual(latest.evidence[0].content_hash, sha(Buffer.from(document)));
  await close(); assert.ifError(serverFailure);
  checks.push('Second SDK process retains indexed sections and sessions, then actual edit/index/tool call returns only new source identity');
  const report = {schema: 'reverie.rust-context-documents-smoke.v1', passed: true, verified_at: new Date().toISOString(),
    executable, executable_sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url))),
    root, checks, requests: requests.length, exits, invocations, scope: 'Windows release CLI/SDK/Agent/document evidence slice. Does not certify full parser matrix, MemoryOS, semantic quality/performance or other platforms.'};
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, requests: requests.length, report: path.join(root, 'report.json')}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, checks, invocations, exits}, null, 2)); throw error;
} finally {
  if (bridge) {bridge.child.stdin.end(); await bridge.closed;}
  fs.writeFileSync(path.join(root, 'provider-requests.json'), JSON.stringify(requests, null, 2));
  await new Promise(resolve => server.close(resolve));
}
