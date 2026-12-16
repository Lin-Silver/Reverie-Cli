import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { afterEach, test } from "vitest";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf("let coreStoppedForQuit = false;");
const end = source.indexOf('app.on("will-quit",', start);
assert.ok(start >= 0 && end > start, "Locate the actual main.ts shutdown handler.");
const createHandler = new Function("deps", `
  let bridge = deps.bridge;
  let quitRequested = false;
  const { app, aioHost, coordinator, terminals, workerPool } = deps;
  ${source.slice(start, end)}
  return { isQuitting: () => quitRequested, currentBridge: () => bridge };
`);

const turn = () => new Promise<void>(resolve => setImmediate(resolve));
function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>(done => { resolve = done; });
  return { promise, resolve };
}

const cleanups: Array<() => Promise<void>> = [];
afterEach(async () => {
  for (const cleanup of cleanups.splice(0)) await cleanup();
});

function harness() {
  const native = deferred(), terminal = deferred(), worker = deferred();
  const calls: Array<[string, ...unknown[]]> = [];
  let handler!: (event: { prevented: number; preventDefault(): void }) => void;
  const queued = { state: "queued", projectRoot: "owned-project", sessionId: "queued-session", assistantId: "aio" };
  const state = createHandler({
    app: {
      on(name: string, callback: typeof handler) {
        assert.equal(name, "before-quit");
        handler = callback;
      },
      quit() { calls.push(["app.quit"]); },
    },
    bridge: { stop(...args: unknown[]) { calls.push(["bridge.stop", ...args]); return native.promise; } },
    aioHost: { stop() { calls.push(["aio.stop"]); } },
    coordinator: {
      list() { return [queued, { ...queued, state: "running", sessionId: "running-session" }]; },
      cancelQueued(...args: unknown[]) { calls.push(["cancelQueued", ...args]); },
    },
    terminals: { closeAll() { calls.push(["terminals.closeAll"]); return terminal.promise; } },
    workerPool: { close() { calls.push(["workerPool.close"]); return worker.promise; } },
  });
  cleanups.push(async () => { native.resolve(); terminal.resolve(); worker.resolve(); await turn(); });
  return {
    ...state, native, terminal, worker, calls,
    count: (name: string) => calls.filter(call => call[0] === name).length,
    fire() {
      const event = { prevented: 0, preventDefault() { this.prevented += 1; } };
      handler(event);
      return event;
    },
  };
}

test("normal quit waits for the original native, terminal and worker cleanup", async () => {
  const h = harness();
  assert.equal(h.fire().prevented, 1);
  assert.equal(h.isQuitting(), true);
  assert.equal(h.currentBridge(), null);
  assert.deepEqual(h.calls.filter(call => call[0] === "bridge.stop"), [
    ["bridge.stop", "Application is closing.", true, true],
  ]);
  assert.deepEqual(h.calls.filter(call => call[0] === "cancelQueued"), [
    ["cancelQueued", "owned-project", "queued-session", "aio"],
  ]);
  h.native.resolve();
  await turn();
  assert.equal(h.count("app.quit"), 0);
  h.terminal.resolve();
  await turn();
  assert.equal(h.count("app.quit"), 0);
  h.worker.resolve();
  await turn();
  assert.equal(h.count("app.quit"), 1);
}, 15000);

test("reentrant quit cannot bypass the first native cleanup or start a second cleanup", async () => {
  const h = harness();
  assert.equal(h.fire().prevented, 1);
  h.terminal.resolve();
  h.worker.resolve();
  assert.equal(h.fire().prevented, 1);
  await turn();
  assert.equal(h.count("app.quit"), 0, "The first native stop is still pending.");
  assert.equal(h.count("bridge.stop"), 1);
  assert.equal(h.count("terminals.closeAll"), 1);
  assert.equal(h.count("workerPool.close"), 1);
  assert.equal(h.count("aio.stop"), 1);
  assert.equal(h.count("cancelQueued"), 1);
  h.native.resolve();
  await turn();
  assert.equal(h.count("app.quit"), 1);
}, 15000);

test("completed cleanup lets the final before-quit proceed without reopening resources", async () => {
  const h = harness();
  h.fire();
  h.native.resolve(); h.terminal.resolve(); h.worker.resolve();
  await turn();
  assert.equal(h.fire().prevented, 0);
  assert.equal(h.count("bridge.stop"), 1);
  assert.equal(h.count("terminals.closeAll"), 1);
  assert.equal(h.count("workerPool.close"), 1);
  assert.equal(h.count("app.quit"), 1);
}, 15000);
