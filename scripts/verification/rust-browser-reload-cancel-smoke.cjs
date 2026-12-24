// Real Chromium; no real profiles, windows or remote pages. Deliberately runs the 45 s deadline.
const { app, BrowserWindow, session } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled, destination] = process.argv.slice(2).map(p => path.resolve(p));
assert(compiled && destination, "Usage: electron rust-browser-reload-cancel-smoke.cjs <compiled electron modules> <evidence directory>");
const { BrowserHost } = require(path.join(compiled, "browser-host.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "reload-cancel-"));
app.setPath("userData", path.join(root, "user"));
app.disableHardwareAcceleration();
app.on("window-all-closed", () => {});

let host, parent;
const report = { chromium: process.versions.chrome, requests: [], checks: [] };
const server = http.createServer((req, res) => {
  const entry = { method: req.method, route: req.url };
  report.requests.push(entry);
  if (req.method !== "GET") return res.writeHead(405).end();
  if (req.url === "/slow" || (req.url === "/first" && report.requests.length > 1)) {
    res.once("close", () => { entry.disconnected = !res.writableEnded; });
    return; // Only the client can end this request.
  }
  if (!["/first", "/next"].includes(req.url)) return res.writeHead(404).end();
  res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" });
  res.end("<!doctype html><title>Fixture</title><p>" + req.url + "</p><button>Target</button>");
});

async function until(ready, message) {
  const deadline = Date.now() + 5000;
  while (!ready()) {
    assert(Date.now() < deadline, message);
    await delay(20);
  }
}

async function run() {
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const origin = "http://127.0.0.1:" + server.address().port;
  const partition = session.fromPartition("reload-cancel-" + randomUUID());
  const identity = { host_id: "host-reload", generation: "generation-reload" };
  parent = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true } });
  host = new BrowserHost({
    parent, host: identity, resolveSession: () => partition,
    onInvalidated() {}, onChanged() {},
  });
  const request = action => ({
    protocol: "reverie.browser.v1", request_id: "req-" + randomUUID(), host: identity,
    scope: { project_root: root, session_id: "session-reload", run_id: "run-reload" },
    profile: { mode: "ephemeral", profile_id: "profile-reload" }, action,
  });
  const first = await host.receive(request({ action: "open", url: origin + "/first" }));
  assert.equal(first.outcome.result?.type, "opened", JSON.stringify(first.outcome));
  const tab_id = first.outcome.result.tab.tab_id;
  const contents = parent.contentView.children[0].webContents;
  host.setVisible(true, tab_id);
  const observe = async () => {
    const reply = await host.receive(request({ action: "observe", tab_id }));
    assert.equal(reply.outcome.result?.type, "observed", JSON.stringify(reply.outcome));
    const observation = reply.outcome.result.observation;
    assert.equal(observation.tab.tab_id, tab_id);
    assert.equal(observation.tab.url, origin + "/first");
    return { tab_id, observation_id: reply.request_id, revision: observation.tab.revision };
  };

  for (const kind of ["reload", "navigate", "deadline"]) {
    const target = await observe();
    const action = kind === "navigate" ? { action: "navigate", target, url: origin + "/slow" } : { action: "reload", target };
    const operation = request(action);
    const index = report.requests.length;
    const pending = host.receive(operation);
    await until(() => report.requests.length > index, kind + " never reached the server");
    const entry = report.requests[index];
    assert.equal(entry.route, kind === "navigate" ? "/slow" : "/first");
    assert.equal(entry.disconnected, undefined);
    assert.equal(host.state().busy, 1);
    assert.deepEqual((await host.receive(request({ action: "list" }))).outcome, { status: "failed", delivery: "not_started" });
    const start = Date.now();
    if (kind !== "deadline") {
      host.cancel(operation.request_id);
      host.cancel(operation.request_id);
    }
    assert.deepEqual((await pending).outcome, { status: "failed", delivery: "unknown" });
    await until(() => entry.disconnected, kind + " did not disconnect");
    await until(() => !host.state().busy && !contents.isLoadingMainFrame(), kind + " did not settle");
    entry.disconnectAndReleaseMs = Date.now() - start;
    assert.equal(host.state().tabs.length, 1);
    assert.equal(host.state().tabs[0].active, true);
    assert.equal(await contents.executeJavaScript("document.querySelector('p').textContent"), "/first");
    assert.deepEqual((await host.receive(request(action))).outcome, { status: "failed", delivery: "not_started" });
    assert.equal(report.requests.length, index + 1);
    report.checks.push(kind + ": disconnected once, no replay, rejected stale target, preserved prior document");
  }
  const target = await observe();
  const next = await host.receive(request({ action: "navigate", target, url: origin + "/next" }));
  assert.equal(next.outcome.result?.tab.tab_id, tab_id);
  assert.equal(next.outcome.result?.tab.url, origin + "/next");
  assert.equal(await contents.executeJavaScript("document.querySelector('p').textContent"), "/next");
  assert.deepEqual(report.requests.map(item => item.route), ["/first", "/first", "/slow", "/first", "/next"]);
  report.checks.push("A fresh authorized navigation succeeded in the same tab");
}

const timeout = setTimeout(() => { console.error(root, "Timed out"); app.exit(1); }, 75000);
app.whenReady().then(async () => {
  try {
    await run();
    report.passed = true;
  } catch (error) {
    report.passed = false;
    report.error = String(error.stack || error);
  } finally {
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ root, ...report }));
    await host?.dispose();
    if (parent && !parent.isDestroyed()) parent.destroy();
    server.closeAllConnections();
    server.close();
    clearTimeout(timeout);
    app.exit(report.passed ? 0 : 1);
  }
});
