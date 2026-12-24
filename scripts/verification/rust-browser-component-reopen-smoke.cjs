// Private loopback harness for the actual standalone Electron entrypoint.
// Only attach and list are sent: no window is shown and no website is opened.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { randomUUID } = require("node:crypto");
const { once } = require("node:events");
const fs = require("node:fs");
const net = require("node:net");
const path = require("node:path");

const [binary, entrypoint, destination] = process.argv.slice(2).map(item => path.resolve(item));
assert(binary && entrypoint && destination,
  "Usage: node rust-browser-component-reopen-smoke.cjs <Electron executable> <compiled browser-component.js> <evidence dir>");
assert(fs.statSync(binary).isFile() && fs.statSync(entrypoint).isFile());
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "component-reopen-"));
const scope = { project_root: root, session_id: "session-smoke", run_id: "run-smoke" };
const profile = { mode: "persistent", profile_id: "profile-smoke" };
const protocol = "reverie.browser.v1";
const children = [];
const report = { protocol, launches: [], checks: [] };

function timeout(promise, message, ms = 7000) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(message)), ms); }),
  ]).finally(() => clearTimeout(timer));
}

async function listen(label, dir) {
  const row = { label, connected: false, sent: [], received: [] };
  report.launches.push(row);
  const token = randomUUID().replaceAll("-", "");
  const server = net.createServer();
  const state = { server, child: null, socket: null, connection: null, row, exited: false };
  children.push(state);
  state.connection = new Promise((resolve, reject) => {
    server.on("connection", socket => {
      if (state.socket) { socket.destroy(); return; }
      state.socket = socket;
      socket.setEncoding("utf8");
      let buffer = "", proof = false;
      const queued = [];
      let receiver, terminated;
      // Each trial gets its own single-connection port and proof; don't log the token.
      socket.on("data", data => {
        buffer += data;
        try {
          if (!proof) {
            if (buffer.length < token.length) return;
            assert.equal(buffer.slice(0, token.length), token, "Unexpected loopback proof");
            proof = true;
            row.connected = true;
            buffer = buffer.slice(token.length);
            resolve({
              send(message) {
                row.sent.push(message.request_id ? [message.type, message.action.action, message.request_id] : [message.type]);
                socket.write(JSON.stringify(message) + "\n");
              },
              next() {
                if (queued.length) return Promise.resolve(queued.shift());
                if (terminated) return Promise.reject(terminated);
                assert(!receiver, "Only one pending message is allowed");
                return new Promise((accept, fail) => { receiver = { accept, fail }; });
              },
            });
          }
          assert(buffer.length < 262144, "Unexpected fixture frame length");
          let end;
          while ((end = buffer.indexOf("\n")) >= 0) {
            const line = buffer.slice(0, end);
            buffer = buffer.slice(end + 1);
            if (!line.trim()) continue;
            const message = JSON.parse(line);
            row.received.push([message.type ?? "ready", message.completion?.request_id ?? null]);
            if (receiver) {
              const { accept } = receiver;
              receiver = undefined;
              accept(message);
            } else queued.push(message);
          }
        } catch (error) { socket.destroy(error); }
      });
      function ended(error) {
        terminated = error;
        reject(error);
        if (receiver) {
          const { fail } = receiver;
          receiver = undefined;
          fail(error);
        }
      }
      socket.on("error", ended);
      socket.on("close", () => ended(terminated ?? new Error(label + " closed the channel")));
    });
  });
  // A competing child is supposed to exit without connecting.
  state.connection.catch(() => {});
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  server.unref();
  const env = { ...process.env,
    REVERIE_BROWSER_DATA: path.join(root, dir),
    REVERIE_BROWSER_PORT: String(server.address().port),
    REVERIE_BROWSER_TOKEN: token,
    REVERIE_BROWSER_ACTIONS: '["list"]',
  };
  delete env.ELECTRON_RUN_AS_NODE;
  const child = state.child = spawn(binary, [entrypoint, "--disable-gpu"], {
    env, windowsHide: true, stdio: ["ignore", "ignore", "pipe"],
  });
  row.pid = child.pid;
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", data => { row.stderr = ((row.stderr ?? "") + data).slice(-2000); });
  state.exit = once(child, "close").then(([code, signal]) => {
    state.exited = true;
    row.exit = { code, signal };
    return row.exit;
  });
  state.exit.catch(() => {});
  return state;
}

async function attach(state) {
  const pipe = await timeout(Promise.race([state.connection, state.exit.then(info => {
    throw new Error(state.row.label + " exited before connecting: " + JSON.stringify(info));
  })]), state.row.label + " did not connect");
  const ready = await timeout(pipe.next(), state.row.label + " did not send a descriptor");
  assert.equal(ready.protocol, protocol);
  assert.equal(ready.descriptor.engine, "Electron Chromium");
  assert.match(ready.descriptor.engine_version, /^\d+\.\d+/);
  assert.deepEqual(ready.descriptor.actions, ["list"]);
  assert(ready.descriptor.profile_modes.includes("persistent"));
  assert(ready.descriptor.profile_modes.includes("ephemeral"));
  const host = { host_id: ready.descriptor.host_id, generation: "generation-" + randomUUID() };
  state.row.host = host;
  state.row.engine = ready.descriptor.engine_version;
  pipe.send({ type: "browser.attach", host });
  return { pipe, host };
}

async function list(handshake, host = handshake.host) {
  const request_id = "request-" + randomUUID();
  handshake.pipe.send({ type: "browser.request", protocol, request_id, host, scope, profile, action: { action: "list" } });
  const wire = await timeout(handshake.pipe.next(), "No list completion");
  assert.equal(wire.type, "complete");
  const { completion } = wire;
  assert.equal(completion.protocol, protocol);
  assert.equal(completion.request_id, request_id, "No duplicate or stale response is expected");
  assert.deepEqual(completion.host, host);
  assert.deepEqual(completion.scope, scope);
  assert.deepEqual(completion.profile, profile);
  return completion.outcome;
}

async function disconnect(state) {
  assert(state.socket && !state.socket.destroyed);
  state.socket.end();
  const exit = await timeout(state.exit, state.row.label + " did not exit on controller disconnect");
  assert.deepEqual(exit, { code: 0, signal: null });
}

async function check() {
  const empty = { status: "completed", result: { type: "listed", tabs: [] } };
  const first = await listen("first", "primary-profile");
  const initial = await attach(first);
  assert.deepEqual(await list(initial), empty);

  const contender = await listen("same-profile-contender", "primary-profile");
  assert.deepEqual(await timeout(contender.exit, "Same-profile contender did not exit"), { code: 0, signal: null });
  assert.equal(contender.row.connected, false);
  assert.equal(contender.socket, null);
  assert.equal(first.exited, false);
  assert.deepEqual(await list(initial), empty);
  report.checks.push("Same-profile contender could not attach, and the holder remained responsive");

  const separate = await listen("separate-profile", "separate-profile");
  const isolated = await attach(separate);
  assert.notEqual(isolated.host.host_id, initial.host.host_id);
  assert.deepEqual(await list(isolated), empty);
  assert.equal(first.exited, false);
  await disconnect(separate);
  assert.equal(first.exited, false);
  report.checks.push("Another fresh profile could connect independently while the first retained its lock");

  await disconnect(first);
  const second = await listen("explicit-reopen", "primary-profile");
  const reopened = await attach(second);
  assert.notEqual(reopened.host.host_id, initial.host.host_id);
  assert.notEqual(reopened.host.generation, initial.host.generation);
  assert.deepEqual(await list(reopened, initial.host), { status: "failed", delivery: "not_started" });
  assert.deepEqual(await list(reopened), empty);
  await disconnect(second);
  report.checks.push("Closing the first channel exited its child; a new child explicitly reopened the profile");
  report.checks.push("Old host identity was refused, and a fresh list succeeded under the new identity");

  assert.equal(report.launches.filter(launch => launch.connected).length, 3);
  const sent = report.launches.flatMap(launch => launch.sent.filter(([type]) => type === "browser.request").map(([, action, id]) => [action, id]));
  const received = report.launches.flatMap(launch => launch.received.filter(([type]) => type === "complete").map(([, id]) => id));
  assert.equal(sent.length, 5);
  assert.equal(new Set(sent.map(([, id]) => id)).size, 5);
  assert(sent.every(([action]) => action === "list"));
  assert.deepEqual(received, sent.map(([, id]) => id));
  report.checks.push("Only the five new list IDs were completed, each exactly once; nothing was replayed");
}

(async () => {
  try {
    await check();
    report.passed = true;
  } catch (error) {
    report.passed = false;
    report.error = String(error.stack || error);
  } finally {
    for (const state of children) {
      state.socket?.destroy();
      if (state.server.listening) state.server.close();
      if (!state.child || state.exited) continue;
      // Test cleanup applies only to the specific child created above.
      try { await timeout(state.exit, "Waiting for test child cleanup", 2000); }
      catch {
        state.child.kill();
        await timeout(state.exit, "Waiting for test child exit", 2000).catch(error => {
          report.passed = false;
          report.cleanupError = String(error);
        });
      }
    }
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ root, ...report }));
    process.exitCode = report.passed ? 0 : 1;
  }
})();
