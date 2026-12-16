import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const executable = path.resolve(process.argv[2] || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
const reportPath = process.argv[3];
const checks = [];
const evidenceRoot=path.resolve(reportPath?path.dirname(reportPath):'.runtime/rust-basic-sdk');
fs.mkdirSync(evidenceRoot,{recursive:true});
const isolated=fs.mkdtempSync(path.join(evidenceRoot,'sdk-basic-'));
const appRoot=path.join(isolated,'app'),projectRoot=path.join(isolated,'project');
fs.mkdirSync(appRoot);fs.mkdirSync(projectRoot);
function run(name, args, input, expectedExit = 0) {
  const started = performance.now();
  const result = spawnSync(executable, args, { input, encoding: 'utf8', timeout: 15000, windowsHide: true,
    cwd:projectRoot,env:{...process.env,REVERIE_APP_ROOT:appRoot} });
  fs.writeFileSync(path.join(isolated,name+'.stdout'),result.stdout??'');
  fs.writeFileSync(path.join(isolated,name+'.stderr'),result.stderr??'');
  assert.ifError(result.error);
  assert.equal(result.status, expectedExit, `${name}: ${result.stderr}`);
  checks.push({ name, exit_code: result.status, milliseconds: performance.now() - started });
  return result.stdout;
}

function controlReplies(stdout) {
  const frames=stdout.trim().split('\n').map(line=>JSON.parse(line));
  const automatic=frames.filter(frame=>frame.type==='prompt.event');
  assert.equal(automatic.length,3,'A fresh bridge must settle its one automatic startup check');
  const progress=automatic.filter(frame=>frame.event?.type==='extension.progress');
  const terminal=automatic.filter(frame=>frame.event?.type==='plugin.startup_check');
  assert.equal(progress.length,2);assert.equal(terminal.length,1);
  const operation=progress[0].event.operation_id;
  assert.match(operation,/^startup-[0-9a-f]{32}$/);
  for(const frame of automatic){
    assert.equal(frame.id,undefined);assert.equal(frame.event.automatic,true);
    assert.equal(fs.realpathSync(frame.event.project_root),fs.realpathSync(projectRoot));
  }
  assert.equal(progress[0].event.phase,'started');
  assert.equal(progress[1].event.operation_id,operation);
  assert(['completed','cancelled'].includes(progress[1].event.phase));
  const result=terminal[0].event.result;
  if(progress[1].event.phase==='completed'){
    assert.equal(result.type,'plugins');assert.equal(result.operation_id,operation);
    assert.deepEqual(result.checks,[]);assert.deepEqual(result.plugins.records,[]);
  }else{
    assert.equal(result.type,'error');assert.match(result.error,/cancelled/i);
  }
  return frames.filter(frame=>frame.type!=='prompt.event');
}

const info = JSON.parse(run('kernel-info', ['--kernel-info']));
assert.equal(info.schema, 'reverie.kernel.v1');
assert.equal(info.bridge_protocol, 'sdk-bridge.v1');
assert.equal(info.platform, process.platform);
assert.equal(info.arch, process.arch);
assert.equal(info.implementation, 'rust');
assert.equal(info.release_status, 'development');
assert.match(run('version', ['--version']), /Kernel: rust/);
assert.match(run('help', ['--help']), /--sdk-bridge/);
run('unknown-option', ['--not-an-option'], undefined, 1);

const requests = '\ufeff' + [
  JSON.stringify({ id: '中文😀', action: 'hello' }),
  '{invalid json',
  '[]',
  JSON.stringify({ id: 9, action: 'unimplemented-action' }),
  JSON.stringify({ id: 'close', action: 'shutdown' }),
  JSON.stringify({ id: 'after-close', action: 'hello' }),
].join('\n') + '\n';
const replies = controlReplies(run('jsonl-errors-unicode-shutdown', ['--sdk-bridge'], requests));
assert.equal(replies.length, 6);
assert.equal(replies[0].type, 'ready');
assert.equal(replies[0].protocol_version, 1);
assert.equal(replies[1].id, '中文😀');
assert.equal(replies[1].type, 'ready');
assert.equal(replies[2].type, 'error');
assert.equal(replies[3].type, 'error');
assert.equal(replies[4].id, 9);
assert.equal(replies[4].type, 'error');
assert.equal(replies[5].id, 'close');
assert.equal(replies[5].type, 'shutdown');
const eofReplies=controlReplies(run('eof-close', ['--sdk-bridge'], ''));
assert.equal(eofReplies.length,1);assert.equal(eofReplies[0].type,'ready');

const report = { schema: 'reverie.rust-basic-smoke.v1', passed: true,
  verified_at: new Date().toISOString(), executable,
  executable_bytes: fs.statSync(executable).size,
  executable_sha256: crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex'),
  kernel_info: info, checks, isolation_root:isolated,
  scope: 'Actual native entry, JSONL handshake, malformed input, Unicode IDs, explicit unknown actions, shutdown and EOF; not complete product acceptance.' };
if (reportPath) {
  fs.mkdirSync(path.dirname(path.resolve(reportPath)), { recursive: true });
  fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + '\n');
}
console.log(JSON.stringify({ passed: report.passed, bytes: report.executable_bytes, checks: checks.length, report: reportPath || null }));
