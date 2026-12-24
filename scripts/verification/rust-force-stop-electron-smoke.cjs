// Run with a built UI, its Electron dependency and the native release binary.
// A delayed soft-stop IPC lets the real 15 s escalation UI run while the model
// is still responding. Every request, including the delayed one, reaches main.
const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { once } = require("node:events");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const prompts = ["first completed task", "keep this task running", "queued on the same kernel"];
const replies = ["First reply complete", "Current reply complete", "Queued reply complete"];
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const read = file => JSON.parse(fs.readFileSync(file, "utf8"));
const write = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
const sha = file => createHash("sha256").update(fs.readFileSync(file)).digest("hex");

async function probe({ root, ui, runtime, application, project, executable, exeSha256 }) {
  const { app, BrowserWindow, ipcMain } = require("electron");
  const timeline = [], runs = [], cancellations = [];
  function record(event, details = {}) {
    timeline.push({ event, ...details });
    write(path.join(root, "timeline.json"), timeline);
  }
  let release, softStop, stopError, ipcError;
  const pending = new Promise(resolve => { release = resolve; });
  const handle = ipcMain.handle.bind(ipcMain);
  ipcMain.handle = (channel, handler) => {
    if (channel === "core:cancel") return handle(channel, async (event, owner) => {
      const call = { owner };
      cancellations.push(call);
      try { return await handler(event, owner); }
      catch (error) { call.error = error.message; throw error; }
      finally { record("force stop", call); }
    });
    if (channel !== "core:request") return handle(channel, handler);
    return handle(channel, async (event, action, payload) => {
      if (action === "stopPrompt") {
        assert.equal(softStop, undefined, "Unexpected second soft stop");
        softStop = payload;
        record("soft stop pending", softStop);
        await pending;
        try { return await handler(event, action, payload); }
        catch (error) { stopError = error.message; record("late soft stop rejected", { stopError }); throw error; }
      }
      if (action !== "runPrompt") return handler(event, action, payload);
      const run = { prompt: payload.prompt };
      runs.push(run);
      try {
        const response = await handler(event, action, payload);
        const result = response.result;
        assert.ok(result.success && result.run_id && result.session_id);
        assert.equal(result.run_id, payload.runId);
        assert.equal(result.session_id, payload.sessionId);
        assert.equal(result.state, "completed");
        assert.equal(result.output_text, replies[prompts.indexOf(run.prompt)]);
        Object.assign(run, { runId: result.run_id, sessionId: result.session_id, state: result.state });
        record("completed", run);
        return response;
      } catch (error) { ipcError ||= error; throw error; }
    });
  };
  app.setName("Reverie force stop verification");
  app.setPath("userData", path.join(runtime, "user-data"));
  app.commandLine.appendSwitch("disable-renderer-backgrounding");
  app.commandLine.appendSwitch("disable-background-timer-throttling");
  process.argv = [process.execPath, ui, "--gui", "--project", project];
  require(path.join(ui, "dist-electron", "main.js"));
  await app.whenReady();

  let win;
  const js = expression => win.webContents.executeJavaScript(expression, true);
  const box = "document.querySelector('.composer textarea')";
  const send = "document.querySelector('.composer-action[data-action=send]')";
  const pause = "document.querySelector('.composer-action[data-action=pause]')";
  const force = "Array.from(document.querySelectorAll('.composer button')).find(n => n.textContent.trim() === 'Force stop')";
  const confirm = "document.querySelector('.confirm-modal .danger-button')";
  const entries = async () => (await js("window.reverie.workbench('executors', {})")).entries;
  async function until(condition, label) {
    const deadline = Date.now() + 35000;
    do {
      if (ipcError) throw ipcError;
      if (typeof condition === "string" ? await js(condition) : await condition()) return;
      await delay(40);
    } while (Date.now() < deadline);
    throw Error(label);
  }
  async function click(target) {
    win.webContents.focus();
    await js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
    const { x, y, hit } = await js("(() => { const n = " + target + ", r = n.getBoundingClientRect(); " +
      "const x = Math.round(r.x + r.width / 2), y = Math.round(r.y + r.height / 2); " +
      "return { x, y, hit: !n.disabled && n.contains(document.elementFromPoint(x,y)) }; })()");
    assert.ok(hit, "Obscured or disabled: " + target);
    for (const type of ["mouseDown", "mouseUp"]) win.webContents.sendInputEvent({ type, x, y, button: "left", clickCount: 1 });
  }
  async function submit(text) {
    await until(box + "?.disabled === false && " + box + ".value === '' && !!" + send, "Composer not ready");
    await click(box);
    await until("document.activeElement === " + box, "Composer focus missing");
    await win.webContents.insertText(text);
    await until(box + ".value === " + JSON.stringify(text) + " && " + send + "?.disabled === false", "Prompt not ready");
    await click(send);
  }
  async function capture(name) {
    const image = await win.webContents.capturePage();
    assert.ok(!image.isEmpty());
    fs.writeFileSync(path.join(root, name + ".png"), image.toPNG());
  }
  await until(() => (win = BrowserWindow.getAllWindows().find(w => w.getTitle() === "Reverie")), "No desktop window");
  win.webContents.setBackgroundThrottling(false);
  await until("!!window.reverie && " + box + "?.disabled === false && !!" + send, "Startup failed");
  const paths = await js("window.reverie.paths()");
  assert.equal(paths.projectRoot, project);
  assert.equal(paths.coreAppRoot, application);
  assert.equal(paths.runtimeRoot, runtime);
  assert.equal(paths.kernelPath, executable);
  assert.equal(sha(paths.kernelPath), exeSha256);
  const initial = (await js("window.reverie.request('getState', {})")).state;
  assert.equal(initial.core.implementation, "rust");
  const database = path.resolve(initial.workspace.project_data_dir, "conversations.sqlite3");
  assert.ok(database.startsWith(root + path.sep), "Database outside synthetic workspace");
  await submit(prompts[0]);
  await until(() => runs[0]?.runId, "First task did not finish");
  await until("document.body.innerText.includes('First reply complete') && !!" + send, "First response not displayed");
  await submit(prompts[1]);
  await until(() => fs.existsSync(path.join(root, "provider-held")), "Second request did not reach the fixture");
  await until(pause + "?.disabled === false", "Second task cannot pause");
  const active = await entries();
  assert.equal(active.length, 1);
  assert.ok(active[0].pid > 0 && active[0].state === "running");
  const sessionId = runs[0].sessionId;
  assert.equal(active[0].sessionId, sessionId);
  const expired = { projectRoot: project, sessionId, runId: runs[0].runId };
  const requestExpired = () => js("window.reverie.cancel(" + JSON.stringify(expired) + ").then(() => false, () => true)");
  assert.equal(await requestExpired(), true, "Expired owner stopped its successor");
  assert.deepEqual(cancellations[0].owner, expired);
  assert.ok(cancellations[0].error);
  assert.deepEqual(await entries(), active);

  // A second conversation in a non-Git workspace must queue behind this run.
  const queued = { projectRoot: project, sessionId, freshSession: true, prompt: prompts[2], attachments: [] };
  const queuedReply = js("window.reverie.request('runPrompt', " + JSON.stringify(queued) + ").then(r => r.result.state, e => String(e))");
  await until(async () => (await entries()).some(row => row.state === "queued" && row.sessionId !== sessionId), "Second conversation did not queue");
  const shared = await entries();
  assert.equal(shared.length, 2);
  record("shared kernel", { entries: shared });
  await click(pause);
  await until(() => softStop, "Soft stop missing");
  assert.ok(softStop.runId && softStop.runId !== expired.runId && softStop.retainForResume);
  assert.equal(softStop.sessionId, sessionId);
  assert.equal(await js("!!" + force), false, "Immediate escalation");
  await until("!!" + force, "15 second force stop action missing");
  await click(force);
  await until(confirm + "?.textContent === 'Force stop'", "Confirmation missing");
  assert.equal(cancellations.length, 1);
  await capture("confirm");
  await click(confirm);
  await until(() => cancellations.length === 2, "Confirmation did not reach core:cancel");
  const refusal = cancellations[1];
  assert.deepEqual(refusal.owner, { projectRoot: project, sessionId, runId: softStop.runId });
  assert.match(refusal.error, /shared kernel|other conversations/i);
  await until("document.querySelector('.composer .persistent-error')?.textContent.includes(" + JSON.stringify(refusal.error) + ")", "Shared-kernel refusal not displayed");
  assert.deepEqual(await entries(), shared);
  await capture("refused");
  write(path.join(root, "release-provider"), true);
  await until(() => runs.length === 3 && runs.every(r => r.state === "completed"), "A task failed to finish after rejection");
  assert.equal(await queuedReply, "completed");
  assert.equal(runs[1].runId, softStop.runId);
  assert.equal(runs[1].sessionId, sessionId);
  assert.equal(runs[2].sessionId, shared.find(row => row.state === "queued").sessionId);
  assert.deepEqual(await entries(), []);
  release();
  await until(() => stopError, "Late soft stop was accepted");
  assert.match(stopError, /no longer active/i);
  assert.equal(await requestExpired(), true, "An expired owner restarted an idle kernel");
  assert.equal(cancellations.length, 3);
  assert.ok(cancellations.every(item => item.error));
  await until("document.body.innerText.includes('Current reply complete') && !!" + send, "Original task not displayed as complete");
  await capture("completed");
  assert.deepEqual(runs.map(run => run.prompt), prompts);
  assert.equal(new Set(runs.map(run => run.runId)).size, 3);
  write(path.join(root, "electron.json"), { pid: process.pid, core: initial.core, database, runs, cancellations, stopError, timeline });
  app.quit();
}

function verifyDatabase({ database, runs }) {
  const { DatabaseSync } = require("node:sqlite");
  const db = new DatabaseSync(path.toNamespacedPath(database), { readOnly: true });
  try {
    const tasks = db.prepare("SELECT id, session_id, state FROM task_runs").all();
    assert.equal(tasks.length, 3);
    for (const run of runs) assert.ok(tasks.some(t => t.id === run.runId && t.session_id === run.sessionId && t.state === "completed"));
    for (const sessionId of new Set(runs.map(run => run.sessionId))) {
      const messages = db.prepare("SELECT payload FROM messages WHERE session_id = ? ORDER BY sequence").all(sessionId).map(row => JSON.parse(row.payload));
      const expected = runs.filter(run => run.sessionId === sessionId).map(run => run.prompt);
      assert.deepEqual(messages.filter(m => m.role === "user").map(m => m.content), expected);
      assert.deepEqual(messages.filter(m => m.role === "Reverie").map(m => m.content), expected.map(prompt => replies[prompts.indexOf(prompt)]));
    }
    return { completedTasks: tasks.length, sessions: new Set(tasks.map(task => task.session_id)).size };
  } finally { db.close(); }
}

async function runner() {
  const [binary, output] = process.argv.slice(2);
  if (!binary || !output) throw Error("Usage: node rust-force-stop-electron-smoke.cjs <Rust-exe> <output>");
  const ui = path.resolve(__dirname, "../../ReverieCli-ui");
  const executable = path.resolve(binary);
  const target = path.resolve(process.env.CARGO_TARGET_DIR || path.dirname(path.dirname(executable)));
  assert.equal(executable, path.join(target, "release", process.platform === "win32" ? "reverie.exe" : "reverie"));
  const electron = require(path.join(ui, "node_modules", "electron"));
  fs.mkdirSync(output, { recursive: true });
  const root = fs.mkdtempSync(path.join(path.resolve(output), "case-"));
  const project = path.join(root, "project"), application = path.join(root, "app"), runtime = path.join(root, "desktop");
  const home = path.join(root, "home"), temp = path.join(root, "tmp");
  for (const dir of [project, path.join(application, ".reverie"), path.join(runtime, "user-data"), home, temp]) fs.mkdirSync(dir, { recursive: true });
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    /^(path|pathext|systemroot|windir|comspec|systemdrive|processor_architecture|display|lang|wayland_display|xdg_runtime_dir)$/i.test(key)));
  Object.assign(env, { HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home, TEMP: temp, TMP: temp, TMPDIR: temp,
    GIT_CEILING_DIRECTORIES: root, NO_PROXY: "127.0.0.1,localhost", CARGO_TARGET_DIR: target,
    REVERIE_APP_ROOT: application, REVERIE_DESKTOP_RUNTIME_ROOT: runtime });
  assert.notEqual(spawnSync("git", ["rev-parse", "--show-toplevel"], { cwd: project, env, windowsHide: true }).status, 0, "Synthetic workspace inherited Git");
  const identity = () => ({ executable, exeSha256: sha(executable), scriptSha256: sha(__filename),
    ui: ["dist-electron/main.js", "dist-electron/preload.js", "dist/index.html", ...fs.readdirSync(path.join(ui, "dist/assets"))
      .filter(name => /\.(js|css)$/.test(name)).sort().map(name => "dist/assets/" + name)].map(name => ({ name, sha256: sha(path.join(ui, name)) })) });
  const before = identity();
  write(path.join(root, "identity.json"), before);
  const requests = [];
  let failure;
  const server = http.createServer(async (req, res) => {
    try {
      assert.equal(req.method, "POST");
      assert.equal(req.url, "/v1/chat/completions");
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      assert.equal(body.model, "force-stop-fixture");
      assert.equal(body.stream, false);
      const index = requests.length;
      const prompt = body.messages.findLast(item => item.role === "user")?.content;
      assert.ok(index < prompts.length && prompt === prompts[index], "Unexpected model request");
      requests.push(prompt);
      if (index === 1) {
        write(path.join(root, "provider-held"), true);
        const deadline = Date.now() + 90000;
        while (!fs.existsSync(path.join(root, "release-provider"))) {
          assert.ok(!res.destroyed && Date.now() < deadline, "Active provider request was dropped or timed out");
          await delay(35);
        }
      }
      const message = { role: "assistant", content: replies[index] };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ choices: [{ message, finish_reason: "stop" }] }));
    } catch (error) { failure ||= error; res.destroy(); }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    write(path.join(application, ".reverie/config.json"), { mode: "reverie", auto_index: false, stream_responses: false,
      active_model_source: "standard", active_model_index: 0, api_max_retries: 0,
      models: [{ profile_id: "force-stop-fixture", model: "force-stop-fixture", provider: "openai-chat",
        base_url: "http://127.0.0.1:" + server.address().port + "/v1" }],
      security: { permission_mode: "default", permission_level: "read_only" } });
    write(path.join(runtime, "desktop-settings.json"), { projectRoot: project, coreAppRoot: application,
      ui: { language: "en-US", startupMode: "gui", uiVariant: "classic", classicTheme: "dark" } });
    write(path.join(runtime, "notification-preferences.json"), { muted: true });
    const file = path.join(root, "options.json");
    write(file, { root, project, application, runtime, ui, executable, exeSha256: before.exeSha256 });
    const child = spawn(electron, [__filename, file], { cwd: ui, env, windowsHide: true, stdio: "ignore" });
    const timer = setTimeout(() => child.kill(), 180000);
    try {
      const [code, signal] = await once(child, "close");
      if (fs.existsSync(path.join(root, "electron-failure.json"))) throw Error(read(path.join(root, "electron-failure.json")).error);
      if (failure) throw failure;
      assert.equal(code, 0, "Electron exited with signal " + signal);
    } finally { clearTimeout(timer); }
    const observed = read(path.join(root, "electron.json"));
    assert.equal(observed.pid, child.pid);
    assert.deepEqual(requests, prompts);
    assert.deepEqual(identity(), before);
    const sqlite = verifyDatabase(observed);
    write(path.join(root, "report.json"), { passed: true, root, ...observed, requests, sqlite, exe_sha256: before.exeSha256,
      scope: "Built Electron UI, native Rust, delayed soft-stop dispatch, stale force-stop IPC, shared kernel refusal, loopback model and SQLite. No packaged or external model claim." });
    console.log(JSON.stringify({ passed: true, root, requests: requests.length, ...sqlite }));
  } catch (error) {
    write(path.join(root, "failure.json"), { passed: false, requests, error: error.stack });
    throw Error(root + "\n" + error.stack);
  } finally {
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
  }
}

if (process.versions.electron) {
  const options = read(process.argv[2]);
  probe(options).catch(error => {
    write(path.join(options.root, "electron-failure.json"), { error: error.stack });
    require("electron").app.exit(1);
  });
} else {
  runner().catch(error => { console.error(error); process.exitCode = 1; });
}
