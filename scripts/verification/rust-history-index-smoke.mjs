import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument || !outputArgument) throw Error('Usage: rust-history-index-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(exeArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, 'project'), app = path.join(root, 'app');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(project, 'journal.txt'), 'A separate workspace file.\n');
const marker = `ARCHIVE_${crypto.randomUUID().replaceAll('-', '')}`;
const sourceText = `The silver ferry ${marker} raised a violet flag at dawn. 归档原始消息😀。`;
const hash = text => crypto.createHash('sha256').update(text).digest('hex');
const checks = [], requests = [], exits = [], readbacks = [];
let bridge, data, stage, providerFailure;
const server = http.createServer(async (request, response) => {
  try {
    let bytes = ''; for await (const chunk of request) bytes += chunk;
    const body = JSON.parse(bytes); requests.push(body);
    let message;
    if (stage?.kind === 'lookup' && body.messages.at(-1).role !== 'tool') {
      message = {role: 'assistant', content: null, tool_calls: [{id: crypto.randomUUID(), type: 'function', function: {
        name: stage.alias, arguments: JSON.stringify({query_type: 'memory', query: marker, max_tokens: 3000}),
      }}]};
    } else {
      if (stage?.kind === 'lookup') stage.actual = body.messages.at(-1).content;
      message = {role: 'assistant', content: 'Archive request acknowledged.'};
    }
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {providerFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false,
  stream_responses: false, api_max_retries: 0,
  models: [{model: 'history-fixture', profile_id: 'history-fixture', provider: 'openai-chat',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'LOCAL_HISTORY_FIXTURE'}],
  active_model_source: 'standard', active_model_index: 0,
  security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
async function open() {
  bridge = startBridge(executable, project, app, {NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const initialized = await bridge.request('initialize', {projectRoot: project});
  assert.equal(initialized.type, 'state'); data = initialized.state.workspace.project_data_dir;
}
async function close() {
  await bridge.request('shutdown'); const exit = await bridge.closed; exits.push(exit);
  assert.equal(exit.code, 0); assert.equal(exit.stderr, '');
  fs.writeFileSync(path.join(root, `events-${exits.length}.json`), JSON.stringify(bridge.events, null, 2));
  bridge = undefined;
}
function rows(session) {
  const db = new DatabaseSync(path.toNamespacedPath(path.join(data, 'conversations.sqlite3')), {readOnly: true});
  try {return db.prepare('SELECT id,sequence,digest,payload FROM messages WHERE session_id=? ORDER BY sequence').all(session);}
  finally {db.close();}
}
async function lookup(alias, sourceSession, sourceRow) {
  const session = (await bridge.request('createSession', {name: 'Independent history lookup'})).session;
  stage = {kind: 'lookup', alias};
  const reply = await bridge.request('runPrompt', {sessionId: session.id, runId: crypto.randomUUID(),
    prompt: 'Locate the earlier archive marker.', stream: false}, 60000);
  assert.ifError(providerFailure); assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, true);
  const original = rows(session.id).map(row => JSON.parse(row.payload)).findLast(message => message.role === 'tool');
  assert(original); const result = JSON.parse(original.content), details = JSON.parse(result.output);
  assert.equal(result.success, true); assert.equal(details.backend, 'session_memory_indexer');
  const historical = details.session_history;
  assert.equal(historical.source, 'session_history');
  const fragment = historical.fragments.find(item => item.session_id === sourceSession && item.content.includes(marker));
  assert(fragment, 'MemoryOS empty-result fallback did not return the existing source message');
  assert.equal(fragment.content, sourceText); assert.equal(fragment.source_kind, 'session_history');
  assert.equal(fragment.source_record_id, sourceRow.id); assert.equal(fragment.source_record_sequence, sourceRow.sequence);
  assert.equal(fragment.source_record_digest, sourceRow.digest);
  assert.equal(sourceRow.digest, hash(sourceRow.payload));
  assert.equal(fragment.message_identity_kind, 'host_bound_original_record');
  assert.match(fragment.model_message_sha256, /^[a-f0-9]{64}$/);
  assert.equal(fragment.fragment_sha256, hash(sourceText));
  assert.equal(typeof stage.actual, 'string');
  const delivered = JSON.parse(stage.actual);
  assert.deepEqual(delivered, result, 'Actual Provider tool JSON must match the independently read durable original');
  const deliveredHistory = JSON.parse(delivered.output).session_history;
  assert.deepEqual(deliveredHistory, historical);
  assert.equal(deliveredHistory.fragments.find(item => item.id === fragment.id).content, sourceText);
  assert(stage.actual.includes(marker)); assert(Math.floor(Array.from(stage.actual).length / 4) <= 3000);
  assert.equal(details.memories.length, 0, 'session history cannot be relabelled as ordinary durable project memory');
  readbacks.push({session: session.id, sourceRow, original, details, actual: stage.actual});
  stage = undefined;
}
try {
  await open();
  const source = (await bridge.request('createSession', {name: 'Original history evidence'})).session;
  const saved = await bridge.request('runPrompt', {sessionId: source.id, runId: crypto.randomUUID(), prompt: sourceText, stream: false});
  assert.equal(saved.type, 'prompt.result'); assert.equal(saved.result.success, true);
  const sourceRow = rows(source.id).find(row => JSON.parse(row.payload).content === sourceText);
  assert(sourceRow); assert.equal(sourceRow.digest, hash(sourceRow.payload));
  const derivedPath = path.join(data, 'indexes/rust-history-3.0.sqlite3');
  assert(!fs.existsSync(derivedPath));
  await lookup('codebase-retrieval', source.id, sourceRow);
  assert(!fs.existsSync(derivedPath), 'ordinary lookup must not persist a history rebuild');
  assert.equal((await bridge.request('indexWorkspace')).type, 'workspace.indexed');
  assert(!fs.existsSync(derivedPath), 'default structure indexing must not import history');
  checks.push('Actual source run and empty-MemoryOS tool fallback use original record identity while all ordinary paths remain history-write-free');
  const explicit = await bridge.request('indexWorkspace', {rebuildHistory: true}, 60000);
  assert.equal(explicit.type, 'workspace.indexed', JSON.stringify(explicit)); assert(fs.existsSync(derivedPath));
  const db = new DatabaseSync(path.toNamespacedPath(derivedPath), {readOnly: true});
  try {
    assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    assert.equal(db.prepare("SELECT value FROM history_meta WHERE key='revision'").get().value, '1');
    const fragments = db.prepare('SELECT payload FROM history_fragments').all().map(row => JSON.parse(row.payload));
    const record = fragments.find(item => item.session_id === source.id && item.content === sourceText);
    assert(record); assert.equal(record.source_record_digest, sourceRow.digest);
  } finally {db.close();}
  checks.push('Only explicit rebuild writes an independently readable derived SQLite generation with correct raw source digest');
  await close(); await open();
  await lookup('codebase_retrieval', source.id, sourceRow);
  const second = await bridge.request('indexWorkspace', {rebuildHistory: true}, 60000);
  assert.equal(second.type, 'workspace.indexed');
  const backups = path.join(data, 'indexes/backups');
  const backupNames = fs.readdirSync(backups).filter(name => name.endsWith('.sqlite3'));
  assert.equal(backupNames.length, 1);
  for (const [file, revision] of [[derivedPath, '2'], [path.join(backups, backupNames[0]), '1']]) {
    const independent = new DatabaseSync(path.toNamespacedPath(file), {readOnly: true});
    try {
      assert.equal(independent.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
      assert.equal(independent.prepare("SELECT value FROM history_meta WHERE key='revision'").get().value, revision);
      const records = independent.prepare('SELECT payload FROM history_fragments').all().map(row => JSON.parse(row.payload));
      const original = records.find(item => item.session_id === source.id && item.content === sourceText);
      assert(original); assert.equal(original.source_record_id, sourceRow.id);
      assert.equal(original.source_record_sequence, sourceRow.sequence);
      assert.equal(original.source_record_digest, sourceRow.digest);
      readbacks.push({database: file, revision, source_record: original});
    } finally {independent.close();}
  }
  assert.deepEqual({...rows(source.id).find(row => row.id === sourceRow.id)}, {...sourceRow});
  await close();
  checks.push('Second Rust process restores source-bound history through the compatible alias; explicit replacement keeps a readable backup and original rows unchanged');
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({schema: 'reverie.history-process.v1', passed: true,
    finished_at: new Date().toISOString(), executable, executable_sha256: hash(fs.readFileSync(executable)),
    script_sha256: hash(fs.readFileSync(new URL(import.meta.url))), source_session: source.id, checks,
    requests: requests.length, exits,
    scope: 'Actual history fallback/explicit rebuild/identity/backup/restart slice; logical rewind/compaction selection, legacy import, full faults and other acceptance remain separate.'}, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, provider_error: providerFailure?.stack,
    executable, executable_sha256: hash(fs.readFileSync(executable)), script_sha256: hash(fs.readFileSync(new URL(import.meta.url))),
    checks, exits}, null, 2));
  throw error;
} finally {
  fs.writeFileSync(path.join(root, 'requests.json'), JSON.stringify(requests, null, 2));
  fs.writeFileSync(path.join(root, 'readbacks.json'), JSON.stringify(readbacks, null, 2));
  if (bridge) fs.writeFileSync(path.join(root, 'events-failure.json'), JSON.stringify(bridge.events, null, 2));
  if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
