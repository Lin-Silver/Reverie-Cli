// Local-only, synthetic cookie and origin storage. No real profiles or login services.
// Run under Node: <script> <Electron> <compiled Electron modules> <evidence directory>.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { randomUUID } = require("node:crypto");

async function guest() {
  const { app, BrowserWindow } = require("electron");
  const [compiled, root, folder] = process.argv.slice(2);
  const base = "http://127.0.0.1:" + process.env.RV_TEST_PROFILE_PORT;
  const encoded = process.env.RV_TEST_PROFILE_CASES;
  assert.match(base, /^http:\/\/127\.0\.0\.1:\d+$/);
  assert(["profile", "other"].includes(folder));
  const profileRoot = path.join(root, folder);
  fs.mkdirSync(profileRoot, { recursive: true });
  app.setPath("userData", profileRoot);
  app.setPath("sessionData", profileRoot);
  app.disableHardwareAcceleration();
  app.on("window-all-closed", () => {});
  const { BrowserHost } = require(path.join(compiled, "browser-host.js"));
  const { browserSession } = require(path.join(compiled, "desktop-browser.js"));
  const cases = JSON.parse(encoded);
  const identity = { host_id: randomUUID(), generation: randomUUID() };
  let parent, host;
  try {
    await app.whenReady();
    parent = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true } });
    host = new BrowserHost({ parent, host: identity, onInvalidated() {}, onChanged() {},
      resolveSession: (_scope, profile) => browserSession(profile) });
    const visited = [];
    for (const [index, name, mode, profile_id, expected] of cases) {
      // Match KernelHost: the ephemeral partition ID is the run ID.
      const run = mode === "ephemeral" ? profile_id : randomUUID();
      const scope = { project_root: root, session_id: "session-" + run, run_id: run };
      const profile = { mode, profile_id };
      const request = action => host.receive({ protocol: "reverie.browser.v1", request_id: randomUUID(),
        host: identity, scope, profile, action });
      const listed = await request({ action: "list" });
      const owned = visited.filter(item => item.run === run).map(item => item.tab_id);
      assert.deepEqual(listed.outcome.result?.tabs.map(tab => tab.tab_id), owned, "Only the same run's tabs may be listed");
      for (const { tab_id } of visited.filter(item => item.run !== run)) {
        const denied = await request({ action: "observe", tab_id });
        assert.deepEqual(denied.outcome, { status: "failed", delivery: "not_started" });
      }
      const opened = await request({ action: "open", url: base + "/case/" + index });
      assert.equal(opened.outcome.result?.type, "opened", JSON.stringify(opened.outcome));
      const { tab } = opened.outcome.result;
      assert.equal(tab.title, "Previous:" + expected, "Unexpected localStorage for " + name);
      visited.push({ run, tab_id: tab.tab_id });
      const stored = browserSession(profile).getStoragePath();
      if (mode === "persistent") {
        assert(stored && path.relative(profileRoot, stored).split(path.sep)[0] !== "..");
        assert(!path.isAbsolute(path.relative(profileRoot, stored)));
      } else assert.equal(stored, null);
    }
    console.log(JSON.stringify({ checked: cases.length, chromium: process.versions.chrome }));
  } catch (error) {
    console.error(error.stack || error);
    process.exitCode = 1;
  } finally {
    await host?.dispose();
    if (parent && !parent.isDestroyed()) parent.destroy();
    // Exercise real graceful shutdown, with no test-only cookie or storage flush.
    app.quit();
  }
}

async function drive() {
  const http = require("node:http");
  const { spawn } = require("node:child_process");
  const [binary, compiled, destination] = process.argv.slice(2).map(item => path.resolve(item));
  assert(binary && compiled && destination);
  fs.mkdirSync(destination, { recursive: true });
  const root = fs.mkdtempSync(path.join(destination, "profile-isolation-"));
  // index, label, guest mode, profile ID, expected former state, optional seed
  const cases = [
    [0, "write temporary A", "ephemeral", "a", "none", "tmp-a"],
    [1, "same temporary A", "ephemeral", "a", "tmp-a"],
    [2, "other temporary B", "ephemeral", "b", "none"],
    [3, "write persistent", "persistent", "reverie", "none", "persisted"],
    [4, "shared profile, different run", "persistent", "reverie", "persisted"],
    [5, "same temporary A after persistent", "ephemeral", "a", "tmp-a"],
    [6, "restarted temporary A", "ephemeral", "a", "none"],
    [7, "restarted persistent", "persistent", "reverie", "persisted"],
    [8, "independent application profile", "persistent", "reverie", "none"],
  ];
  const report = { visits: [], launches: [], checks: [] };
  let failure;
  const server = http.createServer((req, res) => {
    try {
      if (req.method !== "GET" || !/^\/case\/\d+$/.test(req.url)) return res.writeHead(404).end();
      const index = Number(req.url.split("/").at(-1));
      const [,label,,,expected,seed] = cases[index];
      const value = req.headers.cookie || "";
      assert.equal(value, expected === "none" ? "" : "session_fixture=" + expected, "Synthetic cookie mismatch: " + label);
      report.visits.push(label);
      res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store",
        ...(seed ? { "Set-Cookie": "session_fixture=" + seed + "; HttpOnly; Path=/; SameSite=Lax; Max-Age=900" } : {}) });
      res.end('<!doctype html><title>Pending</title><script>document.title="Previous:"+(localStorage.getItem("fixture")||"none");'
        + (seed ? 'localStorage.setItem("fixture",' + JSON.stringify(seed) + ');' : "") + '</script><p>Local profile fixture</p>');
    } catch (error) { failure = error; res.writeHead(500).end(); }
  });
  try {
    await new Promise((resolve, reject) => { server.once("error", reject); server.listen(0, "127.0.0.1", resolve); });
    const port = String(server.address().port);
    for (const [folder, selected] of [["profile", cases.slice(0,6)], ["profile", cases.slice(6,8)], ["other", cases.slice(8)]]) {
      const env = { ...process.env, NO_PROXY: "localhost,127.0.0.1",
        RV_TEST_PROFILE_PORT: port, RV_TEST_PROFILE_CASES: JSON.stringify(selected) };
      delete env.ELECTRON_RUN_AS_NODE;
      const child = spawn(binary, [__filename, compiled, root, folder], {
        windowsHide: true, env, stdio: ["ignore", "pipe", "pipe"], timeout: 30000,
      });
      let output = "", error = "";
      child.stdout.on("data", chunk => { output += chunk; });
      child.stderr.on("data", chunk => { error += chunk; });
      const status = await new Promise((resolve, reject) => {
        child.once("error", reject);
        child.once("close", (code, signal) => resolve({ code, signal }));
      });
      report.launches.push({ folder, pid: child.pid, status, output: output.trim() });
      if (failure) throw failure;
      assert.equal(status.code, 0, error.slice(-1800));
      assert.equal(JSON.parse(output.trim()).checked, selected.length, error.slice(-1800));
    }
    assert.deepEqual(report.visits, cases.map(item => item[1]));
    report.checks.push("Server observed expected synthetic HttpOnly cookies on all nine requests",
      "Local storage persisted only within the intended scope and profile",
      "A different owner could not list or observe an existing run's tabs");
    report.passed = true;
  } catch (error) { report.error = String(error.stack || error); report.passed = false; process.exitCode = 1; }
  finally {
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ root, ...report }));
    server.closeAllConnections();
    server.close();
  }
}

(process.versions.electron ? guest : drive)().catch(error => { console.error(error); process.exitCode = 1; });
