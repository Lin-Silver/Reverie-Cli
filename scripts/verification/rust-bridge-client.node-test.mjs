import assert from 'node:assert/strict';
import {once} from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import {startBridge} from './rust-bridge-client.mjs';

test('real bridge consumes its flushed shutdown response before rejecting pending requests on pipe closure', {timeout: 15000}, async () => {
  const executable = path.resolve(process.env.REVERIE_BRIDGE_TEST_EXE || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
  const directory = path.resolve('.runtime/rust-3.0/bridge-client-pipe-tests');
  fs.mkdirSync(directory, {recursive: true});
  const root = fs.mkdtempSync(path.join(directory, 'case-'));
  const project = path.join(root, 'project'), application = path.join(root, 'application');
  fs.mkdirSync(project); fs.mkdirSync(application);
  const bridge = startBridge(executable, project, application);
  try {
    await bridge.ready;
    bridge.child.stdout.pause();
    const exited = once(bridge.child, 'exit');
    const reply = bridge.request('shutdown', {}, 5000);
    reply.catch(() => {});
    const [code, signal] = await exited;
    bridge.child.stdout.resume();
    assert.equal(code, 0); assert.equal(signal, null);
    assert.equal((await reply).type, 'shutdown');
    assert.equal((await bridge.closed).code, 0);
    assert(bridge.events.some(event => event.type === 'shutdown' && event.id === 1));
  } finally {
    bridge.child.stdout.resume();
    if (bridge.child.exitCode === null && bridge.child.signalCode === null) bridge.child.kill();
  }
});
