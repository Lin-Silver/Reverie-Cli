import assert from 'node:assert/strict';
import {createHash, randomUUID} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

export function syntheticRecord(projectRoot) {
  const canonical = fs.realpathSync.native(projectRoot).replaceAll('\\', '/').replace(/\/$/, '').toLowerCase();
  const workspaceId = createHash('sha1').update(canonical).digest('hex').slice(0, 16);
  const now = new Date().toISOString();
  return {
    id:'mem_' + randomUUID().replaceAll('-', ''), scope:'project', type:'fact',
    content:'Original GUI management source 中😀', evidence:[{original:'  exact evidence\r\n中😀  '}],
    confidence:0.9, tags:['source','原标签'], decay:0.02, created_at:now, updated_at:now,
    source_event_ids:[], status:'active', metadata:{workspace_id:workspaceId},
    provenance:'explicit_statement', source:'user', version:1, valid_from:now,
  };
}

// Bootstrap a new project with the actual SDK. Keep this source app untouched
// after writing the one synthetic legacy item. ConPTY mutates a separate copy.
export async function createTuiSeed(executable, source, port) {
  const appRoot = path.join(source, 'app'), projectRoot = path.join(source, 'project');
  const home = path.join(source, 'home'), temp = path.join(source, 'tmp');
  fs.mkdirSync(source);
  for (const dir of [path.join(appRoot, '.reverie'), projectRoot, home, temp]) fs.mkdirSync(dir, {recursive:true});
  const save = (name, value) => fs.writeFileSync(path.join(source, name), JSON.stringify(value, null, 2) + '\n', {flag:'wx'});
  save('app/.reverie/config.json', {
    mode:'reverie', auto_index:false, stream_responses:false, api_max_retries:0,
    models:[{model:'memory-tui-no-http', provider:'openai-chat', base_url:'http://127.0.0.1:' + port + '/v1', max_context_tokens:32000}],
    active_model_source:'standard', active_model_index:0, security:{permission_level:'workspace_write'},
  });
  const bridge = startBridge(executable, projectRoot, appRoot, {
    HOME:home, USERPROFILE:home, TEMP:temp, TMP:temp, TMPDIR:temp, GIT_CEILING_DIRECTORIES:source,
    HTTP_PROXY:'', HTTPS_PROXY:'', ALL_PROXY:'', http_proxy:'', https_proxy:'', all_proxy:'',
    NO_PROXY:'127.0.0.1,localhost', no_proxy:'127.0.0.1,localhost',
  });
  let projectData;
  try {
    await bridge.ready;
    const initialized = await bridge.request('initialize', {projectRoot});
    assert.equal(initialized.type, 'state', initialized.error);
    assert.equal(initialized.state.core.implementation, 'rust');
    const {workspace} = initialized.state;
    assert.equal(fs.realpathSync.native(workspace.project_root), fs.realpathSync.native(projectRoot));
    projectData = fs.realpathSync.native(workspace.project_data_dir);
    assert(projectData.startsWith(fs.realpathSync.native(appRoot) + path.sep), 'Unexpected Memory workspace');
    const shutdown = await bridge.request('shutdown');
    assert.equal(shutdown.type, 'shutdown');
    bridge.child.stdin.end();
    const exit = await bridge.closed;
    assert.equal(exit.code, 0, exit.stderr);
    assert.equal(exit.signal, null);
    save('bootstrap.json', {workspace, pid:bridge.child.pid, exit});
  } finally {
    if (bridge.child.exitCode === null) {
      bridge.child.stdin.end();
      await bridge.closed;
    }
  }
  const memory = path.join(projectData, 'memory');
  fs.mkdirSync(memory);
  const record = syntheticRecord(projectRoot);
  const bytes = JSON.stringify({items:[record]}, null, 2) + '\r\n';
  fs.writeFileSync(path.join(memory, 'memory_items.json'), bytes, {flag:'wx'});
  save('seed.json', {record, legacy_sha256:createHash('sha256').update(bytes).digest('hex')});
  return {projectRoot, projectData, appRoot};
}
