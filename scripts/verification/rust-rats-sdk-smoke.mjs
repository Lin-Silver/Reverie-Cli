// P02. Run the real SDK against a local RTP process and a scripted chat endpoint.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const exe = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie' + (process.platform === 'win32' ? '.exe' : ''));
const base = path.resolve(process.argv[3] || '.runtime/rust-3.0/rats-sdk');
const nodeName = process.platform === 'win32' ? 'node.exe' : 'node';

// Discovery roots must be relative to a live provider image. Never create files in the Node installation.
if (process.argv[4] !== '--fixture') {
  fs.mkdirSync(base, {recursive: true});
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(base, 'case-')));
  const node = path.join(root, nodeName);
  fs.copyFileSync(process.execPath, node, fs.constants.COPYFILE_EXCL);
  try {
    execFileSync(node, [process.argv[1], exe, root, '--fixture'], {stdio: 'inherit', windowsHide: true});
  } finally {
    fs.unlinkSync(node);
  }
} else {
  assert.equal(process.execPath, path.join(base, nodeName));
  await exercise(base);
}

async function exercise(root) {
  const project = path.join(root, 'project'), app = path.join(root, 'app');
  const discovery = path.join(root, 'Services');
  for (const directory of [project, path.join(app, '.reverie'), discovery]) fs.mkdirSync(directory, {recursive: true});
  const protocol = 'reverie.rtp/1', product = 'Native Fixture';
  const providerId = 'fixture.native', serviceId = 'rats-' + process.pid + '-fixture';
  const executable = process.execPath;
  const location = {providerId, serviceId};
  const identity = {provider_id: providerId, service_id: serviceId, service_kind: 'synthetic', product, protocol};
  const control = randomBytes(32).toString('hex'), session = randomBytes(32).toString('hex');
  const checkPrivacy = text => assert.ok(!text.includes(control) && !text.includes(session), 'RTP credentials exposed');
  const operations = ['hello', 'session.open', 'session.close', 'status', 'catalog.index', 'catalog.describe',
    'tool.call', 'task.status', 'task.events', 'task.cancel'].map(role => ({
    role, operation: role === 'hello' ? role : 'native/' + role,
    auth: role === 'hello' ? 'none' : role === 'session.open' ? 'control' : 'session',
    effects: role === 'tool.call' ? 'mutating' : ['session.open', 'session.close', 'task.cancel'].includes(role) ? 'idempotent' : 'none',
  }));
  const capabilities = {
    protocol, contract: 'reverie.rtp.capabilities/1', operations,
    roles: Object.fromEntries(operations.map(row => [row.role, row.operation])),
    auth_headers: {control: 'X-Fixture-Control', session: 'X-Fixture-Session'},
    permissions: ['read', 'run'], constraints: ['single_active_session'],
    features: ['catalog.progressive_disclosure', 'tool.deadline', 'task.events', 'task.cancel', 'audit.sha256'],
    limits: {task_events: 7, deadline_ms: 2000},
  };
  const tools = [
    {name: 'run.start', permission: 'run', summary: 'Start local task', request_schema: {
      type: 'object', properties: {value: {type: 'integer'}}, required: ['value'], additionalProperties: false}},
    {name: 'logs.read', permission: 'read', summary: 'Read task logs', request_schema: {
      type: 'object', properties: {task_id: {type: 'string'}, cursor: {type: 'integer'}, limit: {type: 'integer'}},
      required: ['task_id', 'cursor', 'limit'], additionalProperties: false}},
  ];
  const taskId = 'native-task-1', name = 'rats_fixture_native_run_start';
  const requests = [], calls = [], actions = new Set();
  const count = role => requests.filter(op => op === role).length;
  let fixtureError, chats = 0, active = false;
  function rtp({op, args, protocol: version}, headers) {
    assert.equal(version, protocol);
    const row = operations.find(row => row.operation === op);
    assert.ok(row, 'unknown RTP operation');
    const {role, auth} = row;
    assert.ok(headers['x-fixture-control'] === (auth === 'control' ? control : undefined), 'control header');
    assert.ok(headers['x-fixture-session'] === (auth === 'session' ? session : undefined), 'session header');
    if (auth === 'session') assert.ok(active, 'no active service session');
    requests.push(role);
    switch (role) {
      case 'hello': return {...identity, capabilities};
      case 'session.open':
        assert.ok(!active, 'second concurrent session');
        active = true;
        return {session_token: session, bootstrap_tools: []};
      case 'session.close': active = false; return {closed: true};
      case 'status': return {connected: true};
      case 'catalog.index': return {tools: tools.map(({name, permission, summary}) => ({name, permission, summary, schema: 'inline'}))};
      case 'catalog.describe': return {tools: tools.filter(tool => args.names.includes(tool.name))};
      case 'tool.call':
        calls.push(args.name);
        if (args.name === 'run.start') {
          assert.deepEqual(args.arguments, {value: 42});
          return {task: {task_id: taskId, tool: args.name, next_event_sequence: 1}, output: {running: true}};
        }
        assert.equal(args.name, 'logs.read');
        assert.equal(args.arguments.task_id, taskId);
        return {output: {text: '进度', next_cursor: args.arguments.cursor + 2}};
      case 'task.status':
        assert.equal(args.task_id, taskId);
        return {task_id: taskId, state: 'running', running: true};
      case 'task.events':
        assert.equal(args.task_id, taskId);
        assert.ok(args.limit > 0 && args.limit <= capabilities.limits.task_events);
        return {events: [{sequence: args.cursor + 1, type: 'progress'}], next_cursor: args.cursor + 1};
      case 'task.cancel':
        assert.equal(args.task_id, taskId);
        return {cancelled: true, output: {running: false, state: 'cancelled'}};
    }
  }
  function chat(body) {
    chats++;
    const offered = body.tools.map(tool => tool.function.name);
    assert.ok(offered.includes('rats_catalog'));
    assert.ok(offered.includes(name), 'RATS function absent from model request');
    assert.ok(chats <= 2, 'unexpected model retry');
    if (chats === 2) {
      assert.ok(body.messages.some(m => m.role === 'tool' && m.content.includes(taskId)), 'missing task result');
    }
    const message = chats === 1 ? {role: 'assistant', content: null, tool_calls: [{id: 'native-call', type: 'function',
      function: {name, arguments: JSON.stringify({value: 42})}}]} : {role: 'assistant', content: 'done'};
    return {id: 'fixture-chat', model: 'fixture', choices: [{index: 0, message, finish_reason: chats === 1 ? 'tool_calls' : 'stop'}]};
  }
  const server = http.createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const text = Buffer.concat(chunks).toString('utf8');
      checkPrivacy(text);
      const body = JSON.parse(text);
      let response;
      if (req.url === '/rtp') {
        const result = rtp(body, req.headers);
        const result_sha256 = createHash('sha256').update(JSON.stringify(result)).digest('hex');
        response = {id: body.id, protocol, ok: true, result, result_sha256};
      } else {
        assert.equal(req.url, '/v1/chat/completions');
        response = chat(body);
      }
      const data = JSON.stringify(response);
      res.writeHead(200, {'content-type': 'application/json', 'content-length': Buffer.byteLength(data), connection: 'close'});
      res.end(data);
    } catch (error) {
      fixtureError ||= error;
      res.writeHead(500).end();
    }
  });
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
  const port = server.address().port, origin = 'http://127.0.0.1:' + port;
  const descriptor = path.join(discovery, serviceId + '.json');
  const metadata = {...identity, schema: 'reverie.rats.discovery/1', executable, pid: process.pid,
    bind_address: '127.0.0.1', port, endpoint: origin + '/rtp', control_token: control};
  let bridge, createdDescriptor = false;
  async function request(action, payload, type) {
    const reply = await bridge.request(action, payload, 30000);
    if (fixtureError) throw fixtureError;
    checkPrivacy(JSON.stringify(reply));
    if (type) assert.equal(reply.type, type, action + ' returned ' + reply.type + ' ' + (reply.error || ''));
    if (action.startsWith('rats')) actions.add(action);
    return reply;
  }
  const state = async (action, payload) => (await request(action, payload, 'rats.state')).rats;
  async function open() {
    bridge = startBridge(exe, project, app, {REVERIE_RATS_DISCOVERY_ROOTS: '', REVERIE_RATS_FIXTURE_KEY: 'fixture',
      NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost'});
    await bridge.ready;
    await request('initialize');
  }
  async function close() {
    if (!bridge) return;
    const current = bridge;
    let timer;
    try {
      await request('shutdown');
      current.child.stdin.end();
      const exit = await Promise.race([current.closed, new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error('SDK failed to shut down')), 10000);
      })]);
      checkPrivacy(exit.stderr + JSON.stringify(current.events));
      assert.equal(exit.code, 0);
      assert.equal(exit.signal, null);
      if (fixtureError) throw fixtureError;
      assert.equal(active, false, 'service session not closed');
    } finally {
      clearTimeout(timer);
      if (current.child.exitCode === null && current.child.signalCode === null) current.child.kill();
      await current.closed.catch(() => {});
      bridge = undefined;
    }
  }
  try {
    fs.writeFileSync(path.join(app, '.reverie', 'config.json'), JSON.stringify({
      models: [{model: 'fixture', provider: 'openai-chat', base_url: origin + '/v1', api_key_env: 'REVERIE_RATS_FIXTURE_KEY', tool_calling: true}],
      active_model_source: 'standard', active_model_index: 0, auto_index: false, stream_responses: false, api_max_retries: 0, mode: 'reverie',
      security: {permission_level: 'workspace_write', permission_mode: 'full_access'},
    }));
    fs.writeFileSync(descriptor, JSON.stringify(metadata), {flag: 'wx', mode: 0o600});
    createdDescriptor = true;
    await open();
    assert.deepEqual((await state('ratsStateCached')).services, []);
    await state('ratsDefineCustomProvider', {definition: {providerId, product, serviceKinds: ['synthetic'],
      permissionClasses: ['read', 'run'], discoveryRoot: ['Services'], executableIdentity: 'path'}});
    const registered = await state('ratsRegisterProvider', {providerId, executable});
    assert.equal(registered.services[0]?.connection, 'available');
    assert.equal(count('session.open'), 0);
    const enable = permissions => state('ratsSetProviderEnabled', {providerId, executable, enabled: true, permissions});
    const readOnly = await enable(['read']);
    assert.deepEqual(readOnly.services[0].permissions, ['read']);
    const describe = async () => (await request('ratsDescribe', {...location, names: tools.map(t => t.name)}, 'rats.definitions')).definitions;
    assert.deepEqual((await describe()).map(t => t.name), ['logs.read']);
    const enabled = await enable(['read', 'run']);
    assert.equal(enabled.services[0].connection, 'connected');
    assert.deepEqual(enabled.services[0].loadedToolNames, []);
    assert.deepEqual((await describe()).map(t => t.name).sort(), ['logs.read', 'run.start']);
    const probes = requests.length;
    const cached = await state('ratsStateCached');
    assert.equal(requests.length, probes);
    assert.ok(cached.generation > enabled.generation);
    assert.ok(cached.services[0].loadedToolNames.includes('run.start'));
    const created = await request('createSession', {name: 'RATS fixture', projectRoot: project}, 'session.created');
    const run = await request('runPrompt', {projectRoot: project, sessionId: created.session.id, prompt: 'Start the local fixture.', noIndex: true});
    assert.equal(run.result?.state, 'completed', run.error || run.result?.error);
    assert.equal(chats, 2);
    assert.deepEqual(calls, ['run.start']);
    const task = {...location, taskId, deadlineMs: 2000};
    const beforeInvalid = requests.length;
    await request('ratsTaskStatus', {...task, taskId: 'unknown'}, 'error');
    await request('ratsTaskStatus', {...task, deadlineMs: 5000}, 'error');
    await request('ratsTaskEvents', {...task, limit: 32}, 'error');
    assert.equal(requests.length, beforeInvalid, 'invalid request reached service');
    assert.equal((await request('ratsTaskStatus', task, 'rats.task.status')).result.state, 'running');
    const tasks = async () => (await request('ratsTasks', location, 'rats.tasks')).tasks;
    assert.equal((await tasks())[0].cursor, 1);
    const events = await request('ratsTaskEvents', {...task, limit: 7}, 'rats.task.events');
    assert.equal(events.result.next_cursor, 2);
    const logs = await request('ratsTaskLogs', task, 'rats.task.logs');
    assert.equal(logs.result.text, '进度');
    assert.equal((await request('ratsTaskLogs', task, 'rats.task.logs')).result.next_cursor, 4);
    assert.equal((await request('ratsTaskCancel', task, 'rats.task.cancelled')).result.cancelled, true);
    const afterCancel = requests.length;
    assert.equal((await tasks())[0].cancelled, true);
    assert.equal(requests.length, afterCancel, 'terminal task was polled');
    await close();
    await open();
    const restored = await state('ratsState');
    assert.deepEqual(restored.services[0].permissions, ['read', 'run']);
    assert.equal(restored.services[0].connection, 'connected');
    assert.deepEqual(await tasks(), [], 'process-local tasks survived restart');
    checkPrivacy(fs.readFileSync(restored.statePath, 'utf8'));
    const lines = fs.readFileSync(restored.diagnosticsPath, 'utf8').trim().split(/\r?\n/);
    checkPrivacy(lines.join(''));
    assert.deepEqual(lines.map(line => JSON.parse(line)), restored.diagnostics);
    assert.ok(restored.diagnostics.some(d => d.operation === 'task.cancel' && d.providerId === providerId &&
      d.serviceId === serviceId && Number.isInteger(d.durationMs)), 'restart lost RTP operation identity or timing');
    const disabled = await state('ratsSetProviderEnabled', {providerId, executable, enabled: false});
    assert.equal(disabled.services[0].sessionActive, false);
    assert.deepEqual((await state('ratsRemoveRoot', {root: discovery})).services, []);
    assert.deepEqual((await state('ratsRemoveCustomProvider', {providerId})).customProviders, []);
    const pe = process.platform === 'win32' && process.env.REVERIE_RATS_PE_FIXTURE_ROOT;
    if (pe) {
      const engine = path.join(root, 'fixture-engine.exe');
      fs.copyFileSync(path.join(pe, 'fixture-engine.exe'), engine, fs.constants.COPYFILE_EXCL);
      await state('ratsAddEngine', {executable: engine});
      const selected = await state('ratsSetEnabled', {executable: engine, enabled: true, permissions: ['read']});
      assert.equal(selected.enabledEngines.length, 1);
      assert.deepEqual((await state('ratsSetEnabled', {executable: engine, enabled: false})).enabledEngines, []);
      fs.unlinkSync(engine);
    } else {
      const missing = path.join(root, 'absent-engine');
      await request('ratsAddEngine', {executable: missing}, 'error');
      await request('ratsSetEnabled', {executable: missing, enabled: true}, 'error');
    }
    await close();
    assert.equal(actions.size, 15);
    assert.equal(count('session.open'), count('session.close'));
    assert.equal(count('task.cancel'), 1);
    assert.deepEqual(calls, ['run.start', 'logs.read', 'logs.read']);
    console.log(JSON.stringify({ok: true, actions: actions.size, chats, calls, sessions: count('session.open'),
      engineAliases: pe ? 'PE fixture' : 'missing executable', root}));
  } finally {
    try { await close(); } finally {
      server.close();
      if (createdDescriptor) fs.unlinkSync(descriptor);
    }
  }
}
