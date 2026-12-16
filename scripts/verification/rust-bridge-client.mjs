import {spawn} from 'node:child_process';
import path from 'node:path';
import {createInterface} from 'node:readline';

export function startBridge(executable, cwd, appRoot, environment = {}) {
  const child = spawn(executable, ['--sdk-bridge'], {cwd: path.toNamespacedPath(cwd), windowsHide: true,
    env: {...process.env, ...environment, REVERIE_APP_ROOT: appRoot}, stdio: ['pipe', 'pipe', 'pipe']});
  const pending = new Map();
  const events = [];
  let sequence = 0;
  let stderr = '';
  let readyResolve;
  let readyReject;
  let failure;
  let childClosed = false;
  const ready = new Promise((resolve, reject) => {readyResolve = resolve; readyReject = reject;});
  function rejectPending(error) {
    for(const waiter of pending.values()) {clearTimeout(waiter.timer); waiter.reject(error);}
    pending.clear();
  }
  function fail(error) {
    failure ||= error;
    readyReject(failure);
    rejectPending(failure);
  }
  const lines = createInterface({input: child.stdout});
  lines.on('line', line => {
    if(failure) return;
    let value;
    try {value = JSON.parse(line);} catch(error) {fail(error); return;}
    events.push(value);
    if(value.type === 'ready' && value.id === undefined) {readyResolve(value); return;}
    const waiter = pending.get(value.id);
    if(!waiter) return;
    if(value.type === 'event' || value.type === 'prompt.event') {waiter.events.push(value); return;}
    pending.delete(value.id);
    clearTimeout(waiter.timer);
    waiter.resolve({...value, events: waiter.events});
  });
  child.stderr.on('data', bytes => {stderr += bytes.toString();});
  child.stdin.on('error', fail);
  child.on('error', fail);
  const closed = new Promise((resolve, reject) => child.once('close', (code, signal) => {
    childClosed = true;
    const error = failure || new Error(`Bridge exited ${code}/${signal}: ${stderr}`);
    readyReject(error);
    rejectPending(error);
    if(failure) reject(failure);
    else resolve({code,signal,stderr});
  }));
  // Drivers may only await closure in finally; retain its rejection without an unhandled event.
  closed.catch(() => {});
  const readyTimer = setTimeout(() => readyReject(new Error('Bridge ready timeout.')), 15000);
  ready.finally(() => clearTimeout(readyTimer)).catch(() => {});
  function request(action, payload = {}, timeout = 15000) {
    if(failure) return Promise.reject(failure);
    if(childClosed) return Promise.reject(new Error(`Bridge is closed: ${stderr}`));
    const id = ++sequence;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {pending.delete(id); reject(new Error(`Bridge ${action} timed out: ${stderr}`));}, timeout);
      pending.set(id, {resolve,reject,timer,events: []});
      try {child.stdin.write(JSON.stringify({id,action,payload}) + '\n');}
      catch(error) {fail(error);}
    });
  }
  return {child, ready, request, closed, events};
}
