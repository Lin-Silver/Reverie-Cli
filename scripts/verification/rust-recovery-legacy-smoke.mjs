// Read-only P08 inspection through two real --sdk-bridge processes. Uses a new
// synthetic app only. No prompt, rollback, import or operation-log discovery.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {isDeepStrictEqual} from 'node:util';
import {startBridge} from './rust-bridge-client.mjs';

const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const fileHash = file => sha(fs.readFileSync(file));
const marker = 'LEGACY_PRIVATE_FIXTURE';
const phases = ['live', 'repeat', 'restart'];
const scopes = ['owner', 'foreign'];

// Python 2.5.5 checkpoint.py at 070fa25 uses json.dump(indent=2), ensure_ascii
// and local naive datetime.isoformat(). Match the Windows CRLF bytes as well.
function pythonJson(value) {
  return Buffer.from(JSON.stringify(value, null, 2)
    .replace(/[^\x20-\x7e\n]/g, c => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'))
    .replaceAll('\n', '\r\n'));
}

export function makeLegacyFixture(ownerId, foreignId) {
  assert([ownerId, foreignId].every(id => typeof id === 'string' && id.trim()) && ownerId !== foreignId,
    'Two distinct synthetic sessions required');
  const files = [];
  const view = session_id => ({session_id, recoverable:false, truncated:false, checkpoints:[]});
  const owner = view(ownerId), foreign = view(foreignId);
  function seed(scope, id, created_at, condition) {
    const messages = pythonJson([{role:'user', content:marker + ' 正文 😀 ' + id}]);
    const message_count = condition === 'mismatch' ? 2 : 1;
    const meta = pythonJson({id:condition === 'unbound' ? 'f0f0f0f0' : id, session_id:scope.session_id,
      description:marker + ' 描述 ' + id, created_at, message_count, file_checkpoints:[]});
    const prefix = 'checkpoints/' + id + '/';
    files.push({path:prefix + 'meta.json', bytes:meta});
    if (condition !== 'missing') files.push({path:prefix + 'messages.json', bytes:messages});
    if (condition === 'unbound') return;
    const diagnostics = ['legacy_operation_chain_unverified', 'legacy_file_association_missing'];
    if (condition === 'missing') diagnostics.push('legacy_messages_missing');
    if (condition === 'mismatch') diagnostics.push('legacy_message_count_mismatch');
    scope.checkpoints.push({id, created_at, message_count, recoverable:false, diagnostics,
      source_sha256:{meta:sha(meta), messages:condition === 'missing' ? null : sha(messages)}});
  }
  seed(owner, '0123abcd', '2026-01-01T00:00:05.645321');
  seed(foreign, 'deadbeef', '2026-01-01T00:00:06');
  seed(owner, '89abcdef', '2026-01-01T00:00:05', 'missing');
  seed(owner, 'aabbccdd', '2026-01-01T00:00:04.123456', 'mismatch');
  seed(owner, 'bad00bad', '2026-01-01T00:00:07', 'unbound');
  return {files, owner, foreign};
}

export function verifyLegacyViews(fixture, observations) {
  for (const phase of phases) {
    for (const scope of scopes) {
      const label = phase + '/' + scope + ' ';
      const snapshot = observations[phase]?.[scope];
      assert(snapshot, label + 'missing getRecovery observation');
      assert(!JSON.stringify(snapshot).includes(marker), label + 'private legacy text exposed');
      const summary = snapshot.summary;
      assert(snapshot.available === false && snapshot.diagnostic?.code === 'missing_native_ledger'
        && summary?.available === false && summary.can_undo === false && summary.can_redo === false
        && summary.checkpoint_count === 0 && summary.total_operations === 0
        && [snapshot.operations, snapshot.checkpoints, snapshot.journals].every(a => Array.isArray(a) && !a.length),
      label + 'native recovery eligibility or ledger state changed');
      assert(snapshot.legacy, label + 'missing legacy diagnostics (native code missing_native_ledger)');
      assert(snapshot.legacy.session_id === fixture[scope].session_id, label + 'wrong legacy session');
      assert(snapshot.legacy.recoverable === false && Array.isArray(snapshot.legacy.checkpoints)
        && snapshot.legacy.checkpoints.every(c => c?.recoverable === false), label + 'unverified rollback eligibility');
      assert(isDeepStrictEqual(snapshot.legacy.checkpoints.map(c => c.id), fixture[scope].checkpoints.map(c => c.id)),
        label + 'checkpoint identity, ordering or session isolation mismatch');
      assert(isDeepStrictEqual(snapshot.legacy, fixture[scope]), label + 'legacy digest, fields or diagnostics mismatch');
    }
  }
}

function checkSources(data, files) {
  const top = path.join(data, 'checkpoints');
  const expected = files.map(file => file.path).sort();
  const actual = [];
  assert(fs.lstatSync(top).isDirectory(), 'Legacy root replaced');
  for (const entry of fs.readdirSync(top, {withFileTypes:true})) {
    assert(entry.isDirectory() && /^[a-f0-9]{8}$/.test(entry.name), 'Unexpected checkpoint entry');
    const dir = path.join(top, entry.name);
    for (const name of fs.readdirSync(dir)) actual.push('checkpoints/' + entry.name + '/' + name);
  }
  assert(isDeepStrictEqual(actual.sort(), expected), 'Legacy source list changed');
  for (const file of files) {
    const filename = path.join(data, file.path);
    const st = fs.lstatSync(filename);
    assert(st.isFile() && st.nlink === 1 && fileHash(filename) === sha(file.bytes), 'Legacy source modified');
  }
}

// Store only the known synthetic records on a match. A failing implementation
// must not be able to copy arbitrary SDK, model or checkpoint text to a log.
function receipt(snapshot, expected) {
  const code = snapshot?.diagnostic?.code;
  const legacy = snapshot?.legacy;
  return {native_code:code === 'missing_native_ledger' ? code : 'unexpected',
    native_checkpoints:snapshot?.checkpoints?.length, native_operations:snapshot?.operations?.length,
    legacy_present:!!legacy, legacy_count:legacy?.checkpoints?.length,
    legacy:isDeepStrictEqual(legacy, expected) ? legacy : null,
    response_sha256:sha(JSON.stringify(snapshot ?? null))};
}

async function run([binary, digest, destination, ...extra]) {
  assert(binary && destination && !extra.length && /^[a-f0-9]{64}$/i.test(digest),
    'Usage: node rust-recovery-legacy-smoke.mjs <executable> <expected-sha256> <fresh-directory>');
  const exe = path.resolve(binary), root = path.resolve(destination);
  assert(fs.lstatSync(exe).isFile() && fileHash(exe) === digest.toLowerCase(), 'Executable SHA-256 mismatch');
  const scripts = [fileURLToPath(import.meta.url), fileURLToPath(new URL('./rust-bridge-client.mjs', import.meta.url))];
  const hashes = scripts.map(fileHash);
  assert(!fs.existsSync(root), 'Fresh evidence directory required');
  fs.mkdirSync(root);
  const app = path.join(root, 'app'), project = path.join(root, 'project');
  const home = path.join(root, 'home'), tmp = path.join(root, 'tmp'), stateRoot = path.join(app, '.reverie');
  const ids = {}, initial = {}, observations = {};
  const report = {passed:false, executable_sha256:digest.toLowerCase(),
    script_sha256:hashes[0], bridge_sha256:hashes[1], platform:process.platform, node:process.version,
    session_ids:ids, initial, observations:{}, processes:[], model_requests:0,
    scope:'Python 2.5.5 synthetic checkpoint inspection in two Rust SDK processes. No rollback or migration.'};
  const server = http.createServer((_req, res) => { report.model_requests++; res.writeHead(403).end(); });
  // startBridge merges process.env. Explicitly omit credentials, profile
  // overrides, proxy settings and user-specific Reverie paths from the child.
  const env = Object.fromEntries(Object.keys(process.env).map(key => [key,
    /^(SystemRoot|windir|ComSpec|PATH|PATHEXT)$/i.test(key) ? process.env[key] : undefined]));
  Object.assign(env, {HOME:home, USERPROFILE:home, TEMP:tmp, TMP:tmp, TMPDIR:tmp, APPDATA:home, LOCALAPPDATA:home,
    XDG_CONFIG_HOME:home, XDG_CACHE_HOME:tmp, NO_PROXY:'127.0.0.1,localhost'});
  let fixture, data;
  try {
    for (const dir of [stateRoot, project, home, tmp]) fs.mkdirSync(dir, {recursive:true});
    await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
    fs.writeFileSync(path.join(stateRoot, 'config.json'), JSON.stringify({mode:'reverie', auto_index:false,
      stream_responses:false, api_max_retries:0, active_model_source:'standard', active_model_index:0,
      models:[{provider:'openai-chat', model:'recovery-legacy-fixture', profile_id:'recovery-legacy-profile',
        base_url:'http://127.0.0.1:' + server.address().port + '/v1', max_context_tokens:32000}],
      security:{permission_level:'workspace_write', permission_mode:'strict'}}), {flag:'wx'});
    for (const stage of ['live', 'restart']) {
      report.step = stage + '/ready';
      assert(fileHash(exe) === report.executable_sha256, 'Executable changed before launch');
      const bridge = startBridge(exe, project, app, env);
      const processRecord = {stage, pid:bridge.child.pid};
      report.processes.push(processRecord);
      const request = async (action, type, payload = {}) => {
        report.step = stage + '/' + action;
        const reply = await bridge.request(action, {projectRoot:project, ...payload}, 30000);
        assert(reply.type === type, report.step + ' unexpected SDK response');
        assert(!JSON.stringify(reply).includes(marker), report.step + ' exposed private legacy text');
        return reply;
      };
      const readSession = async scope => {
        const {session} = await request('getSession', 'session', {sessionId:ids[scope], select:false});
        assert(session.id === ids[scope] && Number.isSafeInteger(session.revision) && session.total === 0
          && Array.isArray(session.messages) && !session.messages.length, 'Empty native session required');
        return {revision:session.revision, total:session.total, messages_sha256:sha(JSON.stringify(session.messages))};
      };
      try {
        await bridge.ready;
        const {state} = await request('initialize', 'state');
        assert(state.core.implementation === 'rust', 'Rust SDK bridge required');
        const real = fs.realpathSync.native;
        const current = real(state.workspace.project_data_dir);
        assert(real(state.workspace.project_root) === real(project)
          && path.dirname(current) === path.join(real(app), '.reverie', 'projects')
          && (!data || data === current), 'Unexpected workspace or project storage root');
        data = report.project_data_dir = current;
        if (stage === 'live') {
          for (const scope of scopes) {
            const {session} = await request('createSession', 'session.created', {name:'Legacy fixture ' + scope});
            ids[scope] = session.id;
          }
          fixture = makeLegacyFixture(ids.owner, ids.foreign);
          for (const scope of scopes) initial[scope] = await readSession(scope);
          const before = (await request('getRecovery', 'recovery', {sessionId:ids.owner})).recovery;
          assert(before.diagnostic?.code === 'missing_native_ledger' && !before.legacy, 'Unexpected initial history');
          fs.mkdirSync(path.join(data, 'checkpoints'));
          for (const file of fixture.files) {
            const filename = path.join(data, file.path);
            fs.mkdirSync(path.dirname(filename), {recursive:true});
            fs.writeFileSync(filename, file.bytes, {flag:'wx'});
          }
          report.sources = fixture.files.map(f => ({path:f.path, sha256:sha(f.bytes)}));
        }
        for (const phase of stage === 'live' ? ['live', 'repeat'] : ['restart']) {
          observations[phase] = {};
          report.observations[phase] = {};
          for (const scope of scopes) {
            const {recovery} = await request('getRecovery', 'recovery', {sessionId:ids[scope]});
            observations[phase][scope] = recovery;
            report.observations[phase][scope] = receipt(recovery, fixture[scope]);
            assert(isDeepStrictEqual(await readSession(scope), initial[scope]), 'Native session changed');
          }
          checkSources(data, fixture.files);
          assert(!fs.existsSync(path.join(stateRoot, 'recovery')), 'Native recovery ledger created');
        }
        await request('shutdown', 'shutdown');
      } finally {
        bridge.child.stdin.end();
        const timer = setTimeout(() => { processRecord.timed_out = true; bridge.child.kill(); }, 15000);
        try {
          const {code, signal} = await bridge.closed;
          Object.assign(processRecord, {code, signal});
          assert(!processRecord.timed_out && code === 0 && signal === null, 'SDK bridge failed to exit naturally');
        } finally { clearTimeout(timer); }
      }
    }
    report.step = 'readback';
    checkSources(data, fixture.files);
    assert(!fs.existsSync(path.join(stateRoot, 'recovery')), 'Native recovery ledger created on shutdown');
    assert(!report.model_requests, 'Unexpected request to the fixture model');
    assert(fileHash(exe) === report.executable_sha256 && isDeepStrictEqual(scripts.map(fileHash), hashes),
      'Binary or verification scripts changed');
    verifyLegacyViews(fixture, observations);
    report.passed = true;
  } catch (error) {
    report.error = error instanceof assert.AssertionError ? error.message : 'Failure during ' + (report.step || 'setup');
    process.exitCode = 1;
  } finally {
    server.closeAllConnections();
    if (server.listening) await new Promise(resolve => server.close(resolve));
    fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n', {flag:'wx'});
    console.log(JSON.stringify({root, passed:report.passed, error:report.error, step:report.step}));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await run(process.argv.slice(2)).catch(error => {
    console.error(error instanceof assert.AssertionError ? error.message : 'Failed to prepare isolated SDK inspection');
    process.exitCode = 1;
  });
}
