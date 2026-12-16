import assert from 'node:assert/strict';
import {test} from 'node:test';
import {patchWindowsPtyAgent} from './patch-node-pty.mjs';

const original = "license header\n        this._inSocket.setEncoding('utf8');\nconstructor end\n";
test('patches the pinned constructor once and preserves surrounding dependency source', () => {
  const patched = patchWindowsPtyAgent(original);
  assert(patched.startsWith('license header\n'));
  assert(patched.endsWith('\nconstructor end\n'));
  assert.equal(patched.split("this._outSocket.once('close'").length, 2);
  assert.equal(patchWindowsPtyAgent(patched), patched);
});
test('output close releases the input pipe and drains the worker exactly once', () => {
  let listener;
  const calls=[];
  const host={_inSocket:{setEncoding:()=>{},destroy:()=>calls.push('input')},
    _outSocket:{once:(event,callback)=>{assert.equal(event,'close');listener=callback;}},
    _conoutSocketWorker:{dispose:()=>calls.push('drain worker')}};
  const patched=patchWindowsPtyAgent("        this._inSocket.setEncoding('utf8');");
  new Function('_this',patched).call(host,host);
  assert.deepEqual(calls,[]);
  listener();
  assert.deepEqual(calls,['input','drain worker']);
});
test('refuses unknown or ambiguous dependency source rather than silently skipping cleanup', () => {
  assert.throws(()=>patchWindowsPtyAgent('changed constructor'),/Unexpected node-pty/);
  assert.throws(()=>patchWindowsPtyAgent(original+original),/Unexpected node-pty/);
  assert.throws(()=>patchWindowsPtyAgent(original+'// Reverie: a closed output pipe'),/Unexpected node-pty/);
});
