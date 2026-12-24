// Hidden BrowserHost and one loopback server. Never reads an existing profile.
const { app, BrowserWindow, session } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled, destination] = process.argv.slice(2).map(item => path.resolve(item));
assert(compiled && destination, "Usage: electron rust-browser-open-cancel-smoke.cjs <compiled electron modules> <evidence directory>");
const { BrowserHost } = require(path.join(compiled, "browser-host.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "open-cancel-"));
app.setPath("userData", path.join(root, "user"));
app.disableHardwareAcceleration();
app.on("window-all-closed", () => {});

let host, parent;
const report = { chromium: process.versions.chrome, requests: [], checks: [] };
const server = http.createServer((req, res) => {
  report.requests.push([req.method, req.url]);
  if (req.method !== "GET") return res.writeHead(405).end();
  if (req.url === "/slow") {
    // Do not answer or close this request. Only a client disconnect can finish it.
    res.once("close", () => { report.clientAborted = !res.writableEnded; });
    return;
  }
  if (!["/first", "/next"].includes(req.url)) return res.writeHead(404).end();
  res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" });
  res.end("<!doctype html><title>Browser fixture</title><p>" + req.url + "</p>");
});

async function until(ready, message) {
  const deadline = Date.now() + 5000;
  while (!ready()) {
    assert(Date.now() < deadline, message);
    await delay(20);
  }
}

async function check() {
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const origin = "http://127.0.0.1:" + server.address().port;
  parent = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true } });
  const identity = { host_id: "host-cancel", generation: "generation-cancel" };
  const partition = session.fromPartition("open-cancel-" + randomUUID());
  host = new BrowserHost({
    parent, host: identity, resolveSession: () => partition,
    onInvalidated() {}, onChanged() {},
  });
  const request = action => ({
    protocol: "reverie.browser.v1", request_id: "req-" + randomUUID(), host: identity,
    scope: { project_root: root, session_id: "session-cancel", run_id: "run-cancel" },
    profile: { mode: "ephemeral", profile_id: "profile-cancel" }, action,
  });
  const open = route => request({ action: "open", url: origin + route });
  const first = await host.receive(open("/first"));
  assert.equal(first.outcome.result?.type, "opened", JSON.stringify(first.outcome));
  const id = first.outcome.result.tab.tab_id;
  host.setVisible(true, id);
  const previous = parent.contentView.children[0].webContents;
  const slow = open("/slow");
  const waiting = host.receive(slow);
  const slowRequests = () => report.requests.filter(([, url]) => url === "/slow").length;
  await until(() => slowRequests() === 1, "Slow request never reached server");
  assert.equal(host.state().busy, 1);
  assert.equal(report.clientAborted, undefined);
  const start = Date.now();
  host.cancel(slow.request_id);
  host.cancel(slow.request_id);
  const cancelled = await waiting;
  assert.deepEqual(cancelled.outcome, { status: "failed", delivery: "unknown" });
  report.checks.push("A started request is not reported as never sent");
  await until(() => report.clientAborted === true, "The browser did not disconnect from the pending response");
  await until(() => host.state().busy === 0, "Owner slot was not released");
  report.disconnectAndReleaseMs = Date.now() - start;
  report.checks.push("The server saw a client disconnect and the pending slot was released");
  const listed = await host.receive(request({ action: "list" }));
  assert.deepEqual(listed.outcome.result?.tabs.map(tab => tab.tab_id), [id]);
  assert.equal(host.state().tabs[0].active, true);
  assert.equal(previous.getURL(), origin + "/first");
  assert.equal(await previous.executeJavaScript("document.querySelector('p').textContent"), "/first");
  assert.equal(parent.contentView.children.length, 1);
  report.checks.push("The existing selected tab is still readable; the pending tab was retired");
  const next = await host.receive(open("/next"));
  assert.equal(next.outcome.result?.tab.url, origin + "/next", JSON.stringify(next.outcome));
  assert.equal(slowRequests(), 1);
  assert.equal(report.requests.filter(([, url]) => url === "/first").length, 1);
  assert.equal(report.requests.filter(([, url]) => url === "/next").length, 1);
  report.checks.push("The same owner opened a fresh tab without replaying any request");
}

const timeout = setTimeout(() => { console.error(root, "Timed out"); app.exit(1); }, 25000);
app.whenReady().then(async () => {
  try {
    await check();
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
