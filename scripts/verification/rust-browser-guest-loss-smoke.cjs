// Dedicated hidden Electron process, ephemeral test partitions and loopback pages only.
// Never crash a renderer shared with another webContents, including the hidden parent.
const { app, BrowserWindow, session, webContents } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled, destination] = process.argv.slice(2).map(item => path.resolve(item));
assert(compiled && destination, "Usage: electron rust-browser-guest-loss-smoke.cjs <compiled electron modules> <evidence directory>");
const { BrowserHost } = require(path.join(compiled, "browser-host.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "guest-loss-"));
app.setPath("userData", path.join(root, "user"));
fs.mkdirSync(path.join(root, "dumps"));
app.setPath("crashDumps", path.join(root, "dumps"));
app.disableHardwareAcceleration();
app.on("window-all-closed", () => {});

let host, parent;
const report = { chromium: process.versions.chrome, requests: [], losses: [], closed: [], checks: [] };
const routes = ["/survivor", "/other", "/recovered"];
const server = http.createServer((req, res) => {
  report.requests.push([req.method, req.url]);
  if (req.method !== "GET" || !routes.includes(req.url)) return res.writeHead(404).end();
  res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" });
  res.end("<!doctype html><title>Guest fixture</title><p>" + req.url + "</p>");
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
  const identity = { host_id: "host-loss", generation: "generation-loss" };
  const profiles = new Map();
  function owner(name) {
    const scope = { project_root: root, session_id: "session-" + name, run_id: "run-" + name };
    const profile = { mode: "ephemeral", profile_id: "profile-" + name };
    const partition = session.fromPartition("loss-" + randomUUID());
    profiles.set(profile.profile_id, partition);
    const send = action => host.receive({
      protocol: "reverie.browser.v1", request_id: "req-" + randomUUID(),
      host: identity, scope, profile, action,
    });
    return { scope, profile, partition, send };
  }
  const a = owner("a"), b = owner("b");
  assert.notEqual(a.partition, b.partition);
  host = new BrowserHost({
    parent, host: identity, resolveSession: (_scope, profile) => profiles.get(profile.profile_id),
    onInvalidated: event => { if (event.closed) report.closed.push([event.scope.run_id, event.tab_id]); },
    onChanged() {},
  });
  async function open(actor, route) {
    const url = origin + route;
    const reply = await actor.send({ action: "open", url });
    assert.equal(reply.outcome.result?.type, "opened", JSON.stringify(reply.outcome));
    const tab = reply.outcome.result.tab;
    const view = parent.contentView.children.find(child => child.webContents.getURL() === url);
    assert(view);
    assert.equal(view.webContents.session, actor.partition);
    return { actor, tab, view, url };
  }
  async function lose({ actor, tab, view, url }) {
    const target = view.webContents;
    const pid = target.getOSProcessId();
    assert(Number.isSafeInteger(pid) && pid > 0 && pid !== process.pid);
    assert.equal(target.getURL(), url);
    assert.equal(target.session, actor.partition);
    assert.notEqual(target.session, session.defaultSession);
    assert(parent.contentView.children.includes(view));
    assert.deepEqual(webContents.getAllWebContents()
      .filter(item => item.getOSProcessId() === pid).map(item => item.id), [target.id], "Refusing a shared renderer");
    const id = target.id;
    target.prependOnceListener("render-process-gone", (_event, details) => {
      report.losses.push([tab.tab_id, details.reason]);
    });
    target.forcefullyCrashRenderer();
    await until(() => target.isDestroyed() && !webContents.fromId(id) &&
      !parent.contentView.children.includes(view) && report.closed.some(([, tabId]) => tabId === tab.tab_id),
      "Lost guest did not retire");
    assert(report.losses.some(([tabId, reason]) => tabId === tab.tab_id && ["crashed", "killed"].includes(reason)));
    assert.deepEqual(report.closed.filter(([, tabId]) => tabId === tab.tab_id), [[actor.scope.run_id, tab.tab_id]]);
    const stale = await actor.send({ action: "observe", tab_id: tab.tab_id });
    assert.deepEqual(stale.outcome, { status: "failed", delivery: "not_started" });
    const listed = await actor.send({ action: "list" });
    assert.deepEqual(listed.outcome, { status: "completed", result: { type: "listed", tabs: [] } });
    assert.equal(host.state().busy, 0);
  }
  const first = await open(a, "/survivor");
  host.setVisible(true, first.tab.tab_id);
  const second = await open(b, "/other");
  await lose(second);
  const surviving = host.state().tabs;
  assert.equal(surviving.length, 1);
  assert.equal(surviving[0].tab.tab_id, first.tab.tab_id);
  assert(surviving[0].active && surviving[0].available);
  assert.equal(await first.view.webContents.executeJavaScript("document.querySelector('p').textContent"), "/survivor");
  report.checks.push("A different owner's active guest stayed readable after the secondary renderer exited");

  await lose(first);
  assert.equal(host.state().tabs.length, 0);
  assert.equal(parent.contentView.children.length, 0);
  assert(!parent.isDestroyed() && !host.state().disposed);
  report.checks.push("Final guest retired without closing the host; both stale tabs are unusable");
  const replacement = await open(a, "/recovered");
  assert.notEqual(replacement.tab.tab_id, first.tab.tab_id);
  assert.equal(await replacement.view.webContents.executeJavaScript("document.querySelector('p').textContent"), "/recovered");
  assert.deepEqual(report.requests.filter(([, url]) => routes.includes(url)), routes.map(url => ["GET", url]));
  assert.equal(report.losses.length, 2);
  assert.equal(report.closed.length, 2);
  report.checks.push("A fresh explicit request succeeded with no automatic retry of the lost pages");
}

const timeout = setTimeout(() => { console.error(root, "Timed out"); app.exit(1); }, 30000);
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
