// Two generated loopback origins; no external site, user profile or live upload.
const { app, BrowserWindow, session } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled, destination] = process.argv.slice(2).map(item => path.resolve(item));
assert(compiled && destination, "Usage: electron rust-browser-frame-scope-smoke.cjs <compiled electron modules> <evidence directory>");
const { BrowserHost } = require(path.join(compiled, "browser-host.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "frame-"));
const workspace = path.join(root, "workspace");
const file = path.join(root, "test.txt");
fs.mkdirSync(workspace);
fs.writeFileSync(file, "main-frame-only");
app.setPath("userData", path.join(root, "user"));
app.disableHardwareAcceleration();
app.on("window-all-closed", () => {});

const checks = [], requests = [], invalidations = [], servers = [];
let parent, host;
async function site(label, html) {
  const server = http.createServer((req, res) => {
    requests.push([label, req.method, req.url]);
    if (req.method !== "GET" || !["/", "/next"].includes(req.url)) {
      res.writeHead(404).end();
      return;
    }
    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" });
    res.end(html(req.url));
  });
  servers.push(server);
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  return "http://127.0.0.1:" + server.address().port;
}

async function until(condition, label) {
  const deadline = Date.now() + 7000;
  do {
    if (await condition()) return;
    await delay(30);
  } while (Date.now() < deadline);
  throw Error(label);
}

async function exercise() {
  const child = await site("child", route => '<!doctype html><title>Child</title>' +
    '<input type="file" aria-label="Private child input"><button>Child only</button>' +
    '<script>addEventListener("message", e => {if (e.origin === "' + main + '" && e.source === parent && e.data === "navigate") location.assign("/next")});' +
    'parent.postMessage("' + route + '","' + main + '");</script>');
  const main = await site("main", () => '<!doctype html><title>Main</title>' +
    '<script>window.childRoute=null;addEventListener("message", e=>{if(e.origin==="' + child + '" && e.source===frames[0]) window.childRoute=e.data});</script>' +
    '<div role="button" aria-label="Covered parent" style="width:320px;height:140px">' +
      '<iframe title="Embedded document" style="display:block;border:0;width:100%;height:100%" src="' + child + '/"></iframe>' +
    '</div><input type="file" aria-label="Main file">');
  assert.notEqual(main, child);
  parent = new BrowserWindow({ show: false, width: 760, height: 520, webPreferences: { sandbox: true, contextIsolation: true } });
  const identity = { host_id: "host-frame", generation: "generation-frame" };
  const guestSession = session.fromPartition("frame-test-" + randomUUID());
  host = new BrowserHost({
    parent, host: identity, resolveSession: () => guestSession,
    onInvalidated: event => { invalidations.push(event.revision); }, onChanged: () => {},
  });
  const request = action => ({
    protocol: "reverie.browser.v1", request_id: "req-" + randomUUID(), host: identity,
    scope: { project_root: workspace, session_id: "session-frame", run_id: "run-frame" },
    profile: { mode: "ephemeral", profile_id: "scope-frame" }, action,
  });
  const send = action => host.receive(request(action));
  const opened = await send({ action: "open", url: main + "/" });
  assert.equal(opened.outcome.result?.type, "opened", JSON.stringify(opened.outcome));
  const tab = opened.outcome.result.tab.tab_id;
  const contents = parent.contentView.children[0].webContents;
  const read = code => contents.executeJavaScript(code);
  await until(() => read('window.childRoute === "/"'), "child not loaded");
  // postMessage is delivered before all browser-side navigation notices. Do not
  // consume a snapshot until the test page has finished and its revision is stable.
  async function settled() {
    let last;
    await until(async () => {
      const record = host.state().tabs.find(item => item.tab.tab_id === tab);
      assert(record?.available);
      const stable = last === record.tab.revision;
      last = record.tab.revision;
      return stable && !record.loading && await read('document.readyState === "complete"');
    }, "Test page did not settle");
  }
  const observe = async () => {
    await settled();
    const reply = await send({ action: "observe", tab_id: tab });
    assert.equal(reply.outcome.result?.type, "observed", JSON.stringify(reply.outcome));
    const { elements, tab: observed } = reply.outcome.result.observation;
    const id = name => {
      const element = elements.find(e => e.name === name);
      assert(element, "Missing " + name);
      return element.element_id;
    };
    const target = { observation_id: reply.request_id, tab_id: tab, revision: observed.revision };
    return { id, target, elements };
  };
  async function refuse(action) {
    const result = await send(action);
    assert.deepEqual(result.outcome, { status: "failed", delivery: "not_started" });
  }
  const first = await observe();
  const frameSupport = host.state().frame_support;
  if (frameSupport === "main_frame_and_open_shadow") {
    assert(first.elements.every(item => item.name !== "Private child input" && item.name !== "Child only"));
  } else {
    assert.equal(frameSupport, "frames_and_open_shadow");
    const top = first.elements.find(item => item.name === "Main file");
    const controls = first.elements.filter(item => item.name === "Private child input" || item.name === "Child only");
    assert.equal(top.origin, main);
    assert.equal(controls.length, 2);
    assert.equal(new Set(controls.map(item => item.name)).size, 2);
    assert(controls.every(item => item.origin === child && item.frame_id && item.frame_id !== top.frame_id));
    assert.equal(new Set(controls.map(item => item.frame_id)).size, 1);
    checks.push("Child controls use a distinct frame and source, never the main document's identity");
  }
  assert(!first.elements.some(item => item.name === "Covered parent"), "Frame is not a valid hit point for its parent");
  await refuse({ action: "click", target: first.target, element_id: first.id("Embedded document") });
  checks.push("A covered parent and its frame cannot route a top-document click to another origin");

  const upload = (snapshot, origin) => ({ action: "upload", target: snapshot.target, element_id: snapshot.id("Main file"), path: file, origin });
  if (frameSupport === "frames_and_open_shadow") {
    const childTarget = await observe();
    await refuse({ action: "upload", target: childTarget.target, element_id: childTarget.id("Private child input"), path: file, origin: main });
    const frame = contents.mainFrame.framesInSubtree.find(item => item.url === child + "/");
    assert(frame, "Missing test child frame");
    assert.equal(await frame.executeJavaScript("document.querySelector('input').files.length"), 0);
    assert.equal(await read("document.querySelector('input').files.length"), 0);
    checks.push("A main-page grant selects nothing in the child frame");
  }
  const mismatch = await observe();
  await refuse(upload(mismatch, child));
  assert.equal(await read("document.querySelector('input').files.length"), 0);
  checks.push("A child-origin grant cannot select a file in the top page");

  const old = await observe();
  await read('frames[0].postMessage("navigate",' + JSON.stringify(child) + ')');
  await until(() => read('window.childRoute === "/next"'), "child navigation did not finish");
  assert.equal(contents.getURL(), main + "/");
  await until(() => invalidations.some(r => r > old.target.revision), "child navigation must invalidate the old tab revision");
  await refuse(upload(old, main));
  assert.equal(await read("document.querySelector('input').files.length"), 0);
  checks.push("Child navigation invalidates the old main-page reference before delivery");

  const scoped = await observe();
  for (const foreign of ["run", "session", "project", "profile", "mode"]) {
    const wrong = request(upload(scoped, main));
    switch (foreign) {
      case "run": wrong.scope.run_id = "unrelated-run"; break;
      case "session": wrong.scope.session_id = "unrelated-session"; break;
      case "project": wrong.scope.project_root = root; break;
      case "profile": wrong.profile.profile_id = "unrelated-profile"; break;
      case "mode": wrong.profile.mode = "persistent"; break;
    }
    const reply = await host.receive(wrong);
    assert.deepEqual(reply.outcome, { status: "failed", delivery: "not_started" }, foreign);
    assert.equal(await read("document.querySelector('input').files.length"), 0);
  }
  checks.push("Another project, session, run, profile or mode cannot reuse a valid file-selection target");

  const cancelled = request(upload(scoped, main));
  const pending = host.receive(cancelled);
  host.cancel(cancelled.request_id);
  assert.deepEqual((await pending).outcome, { status: "failed", delivery: "not_started" });
  await until(() => host.state().busy === 0, "cancelled owner not released");
  assert.equal(await read("document.querySelector('input').files.length"), 0);
  checks.push("Cancelling before dispatch leaves the file input empty and releases the request slot");

  const current = await observe();
  const selection = await send(upload(current, main));
  assert.equal(selection.outcome.result?.type, "changed", JSON.stringify(selection.outcome));
  assert.equal(await read("document.querySelector('input').files[0].text()"), "main-frame-only");
  assert(requests.some(([label, method, url]) => label === "child" && method === "GET" && url === "/next"));
  assert(requests.every(([,method]) => method === "GET"));
  checks.push("A fresh main-page selection reads back exact synthetic bytes; nothing was submitted");
}

const timeout = setTimeout(() => { console.error(root, "Timed out"); app.exit(1); }, 45000);
app.whenReady().then(async () => {
  try {
    await exercise();
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify({ passed: true, checks, requests, invalidations, chromium: process.versions.chrome }, null, 2));
    console.log(JSON.stringify({ passed: true, root, checks }));
  } catch (error) {
    fs.writeFileSync(path.join(root, "failed.json"), JSON.stringify({ error: String(error.stack || error), checks, requests, invalidations }, null, 2));
    console.error(root, error);
    process.exitCode = 1;
  } finally {
    await host?.dispose();
    if (parent && !parent.isDestroyed()) parent.destroy();
    for (const server of servers) { server.closeAllConnections(); server.close(); }
    clearTimeout(timeout);
    app.exit(process.exitCode || 0);
  }
});

