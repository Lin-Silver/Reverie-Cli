const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { once } = require("node:events");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const prompts = ["queue first", "queued A", "queued B"];
const answers = ["First reply", "Reply A", "Reply B"];
const newer = "Unsent draft typed while B was waiting";
const read = file => JSON.parse(fs.readFileSync(file, "utf8"));
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
const sha = file => createHash("sha256").update(fs.readFileSync(file)).digest("hex");
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const users = messages => messages.filter(m => m.role === "user").map(m => m.content);

function verifyDatabase(file, sessionId, runs, expected) {
  const { DatabaseSync } = require("node:sqlite");
  const db = new DatabaseSync(path.toNamespacedPath(file), { readOnly: true });
  try {
    const tasks = db.prepare("SELECT id, state, request FROM task_runs WHERE session_id = ?").all(sessionId);
    assert.equal(tasks.length, expected.length);
    assert.deepEqual(runs.map(run => run.prompt), expected);
    for (const run of runs) {
      const task = tasks.find(t => t.id === run.runId);
      assert.equal(task?.state, "completed");
      assert.equal(JSON.parse(task.request).prompt, run.prompt);
    }
    const rows = db.prepare("SELECT payload FROM messages WHERE session_id = ? ORDER BY sequence").all(sessionId);
    const saved = rows.map(row => JSON.parse(row.payload));
    assert.deepEqual(users(saved), expected);
    // Rust stores the native role as Reverie and converts it to assistant on the wire.
    assert.deepEqual(saved.filter(m => m.role === "Reverie").map(m => m.content), answers.slice(0, expected.length));
    return { tasks: tasks.length, messages: saved.length, users: users(saved) };
  } finally { db.close(); }
}

async function probe(options) {
  const { app, BrowserWindow, ipcMain } = require("electron");
  const { root, ui, runtime, application, project, executable, phase, queueFault } = options;
  const pendingRemoval = !!queueFault && phase === "write";
  const expected = pendingRemoval ? prompts.slice(0, 2) : prompts;
  let resumeRequested = false;
  const timeline = [], runs = [], actions = [];
  let sessionId, configArmed = false, configCalls = 0, ipcError;
  function record(event, detail = {}) {
    timeline.push({ event, ...detail });
    save(path.join(root, phase + "-timeline.json"), timeline);
  }
  function gate(name) {
    let release;
    const pending = new Promise(resolve => { release = resolve; });
    return {
      held: false,
      async hold() {
        this.held = true;
        record(name + " held");
        await pending;
      },
      release() {
        assert.ok(this.held);
        record(name + " released");
        this.held = false;
        release();
      },
    };
  }
  const first = gate("first result"), history = gate("A history"), config = gate("B configuration");
  // Observe the renderer's actual IPC. Delay delivery only after the original handler
  // has finished. Payloads and native results stay intact in both scenarios.
  const handle = ipcMain.handle.bind(ipcMain);
  ipcMain.handle = (channel, handler) => handle(channel, channel === "core:request"
    ? async (event, action, payload) => {
        actions.push(action);
        const run = action === "runPrompt";
        const refresh = action === "getSession" && payload.markRead === true && payload.select === false
          && payload.sessionId === sessionId && runs.at(-1)?.runId;
        const holdConfig = configArmed && action === "getConversationConfig" && payload.sessionId === sessionId;
        if (holdConfig) configCalls++;
        if (run) {
          sessionId ||= payload.sessionId;
          runs.push({ prompt: payload.prompt, sessionId: payload.sessionId, configured: !!payload.configuration });
          record("runPrompt", runs.at(-1));
        }
        const current = runs.at(-1);
        try {
          if (run && phase === "recover") {
            assert.ok(resumeRequested, "The restored queue started without manual consent");
            assert.equal(payload.prompt, prompts[2], "Replayed an already completed queue item");
          }
          const reply = await handler(event, action, payload);
          if (run) {
            const result = reply.result;
            assert.equal(payload.projectRoot, project);
            assert.ok(sessionId && result.run_id);
            assert.equal(result.run_id, payload.runId);
            assert.equal(result.session_id, sessionId);
            assert.equal(result.prompt, current.prompt);
            assert.equal(result.success, true);
            assert.equal(result.state, "completed");
            assert.equal(result.output_text, answers[prompts.indexOf(current.prompt)]);
            current.runId = result.run_id;
            record("run completed", current);
            if (phase === "write" && runs.length === 1) await first.hold();
          } else if (refresh) {
            assert.equal(reply.session.id, sessionId);
            const saved = users(reply.session.messages);
            record("getSession", { saved, runId: current.runId });
            if (current.prompt === prompts[1] && runs.length === 2) {
              assert.deepEqual(saved, prompts.slice(0, 2));
              await history.hold();
            }
          } else if (holdConfig) {
            assert.equal(payload.projectRoot, project);
            assert.ok(reply.configuration && !reply.error);
            if (configCalls === 1) await config.hold();
          }
          return reply;
        } catch (error) {
          if (run || refresh || holdConfig) ipcError ||= error;
          throw error;
        }
      } : handler);
  app.setName("Reverie queue verification");
  app.setPath("userData", path.join(runtime, "user-data"));
  app.commandLine.appendSwitch("disable-renderer-backgrounding");
  app.commandLine.appendSwitch("disable-background-timer-throttling");
  process.argv = [process.execPath, ui, "--gui", "--project", project];
  require(path.join(ui, "dist-electron", "main.js"));
  await app.whenReady();

  let win;
  const js = expression => win.webContents.executeJavaScript(expression, true);
  const box = "document.querySelector('.composer textarea')";
  const resumeButton = "document.querySelector('.queue-strip header button')";
  const paused = resumeButton + "?.textContent === 'Resume queue' && !document.querySelector('.send-behavior')";
  const idle = "!!document.querySelector('.composer-action[data-action=send]') && !document.querySelector('.send-behavior, .queue-row')";
  const queued = "document.querySelector('.send-behavior button[role=radio]:first-child')?.getAttribute('aria-checked') === 'true'";
  const settle = () => js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
  async function until(condition, label) {
    const deadline = Date.now() + 30000;
    do {
      if (ipcError) throw ipcError;
      if (typeof condition === "string" ? await js(condition) : await condition()) return;
      await delay(35);
    } while (Date.now() < deadline);
    throw Error(label + " (last IPC actions " + actions.slice(-8).join(", ") + ")");
  }
  async function key(keyCode, modifiers = []) {
    for (const type of ["keyDown", "keyUp"]) win.webContents.sendInputEvent({ type, keyCode, modifiers });
    await settle();
  }
  async function click(target) {
    win.webContents.focus();
    await settle();
    const point = await js("(() => { const n = " + target + ", r = n.getBoundingClientRect(); " +
      "const x = Math.round(r.x + r.width / 2), y = Math.round(r.y + r.height / 2); " +
      "return { x, y, hit: document.elementFromPoint(x,y) === n }; })()");
    assert.ok(point.hit, "Element obscured: " + target);
    if (target === resumeButton) {
      resumeRequested = true;
      record("manual resume click");
    }
    for (const type of ["mouseDown", "mouseUp"]) {
      win.webContents.sendInputEvent({ type, x: point.x, y: point.y, button: "left", clickCount: 1 });
    }
  }
  async function typeText(value, target = box) {
    await until(target + "?.disabled === false", "Input busy");
    await click(target);
    await until("document.activeElement === " + target, "Input did not receive focus");
    await key("A", [process.platform === "darwin" ? "meta" : "control"]);
    await win.webContents.insertText(value);
    await until(target + ".value === " + JSON.stringify(value), "Text did not reach the input");
    await settle();
  }
  const normalized = project.replaceAll("\\", "/").replace(/\/+$/, "");
  const owner = /^[A-Za-z]:/.test(normalized) ? normalized.toLowerCase() : normalized;
  const queueKey = () => "reverie.queue.v1:" + owner + ":" + sessionId;
  async function snapshot(name, pendingRemoval = false) {
    const completedKey = "reverie.queue.completed.v1:" + owner + ":" + sessionId;
    const draftKey = "reverie.draft.v2:" + encodeURIComponent(owner) + ":" + encodeURIComponent(sessionId);
    const state = await js("({ text: " + box + ".value, draft: JSON.parse(localStorage.getItem(" + JSON.stringify(draftKey) + ")), " +
      "rows: Array.from(document.querySelectorAll('.queue-summary'), n => n.textContent), " +
      "completed: localStorage.getItem(" + JSON.stringify(completedKey) + "), " +
      "entries: JSON.parse(localStorage.getItem(" + JSON.stringify(queueKey()) + "))?.map(({ id, text }) => ({ id, text })) })");
    state.queue = state.entries?.map(item => item.text);
    record(name, state);
    const capture = await win.webContents.capturePage();
    assert.ok(!capture.isEmpty());
    fs.writeFileSync(path.join(root, name + ".png"), capture.toPNG());
    if (pendingRemoval) {
      assert.deepEqual(state.queue, prompts.slice(1));
      assert.ok(state.entries[0].id && state.entries[0].id !== state.entries[1].id);
      assert.equal(state.completed, state.entries[0].id);
      assert.deepEqual(state.rows, [prompts[2]]);
      assert.ok(await js(paused));
      if (phase === "recover") {
        const written = read(path.join(root, "write.json"));
        assert.deepEqual(state.entries, written.timeline.find(entry => entry.event === "write").entries);
      }
    } else {
      assert.deepEqual(state.rows, state.queue);
      assert.equal(state.completed, null);
    }
    assert.deepEqual(state.draft, { text: newer, attachments: [] });
    assert.equal(state.text, newer);
    return state.queue;
  }
  await until(() => (win = BrowserWindow.getAllWindows().find(w => w.getTitle() === "Reverie")), "No main window");
  win.webContents.setBackgroundThrottling(false);
  await until("!!window.reverie && " + box + "?.disabled === false && " + (phase === "recover" ? paused : idle), "Composer not ready");
  const paths = await js("window.reverie.paths()");
  assert.equal(paths.projectRoot, project);
  assert.equal(paths.coreAppRoot, application);
  assert.equal(paths.runtimeRoot, runtime);
  assert.equal(paths.kernelPath, executable);
  assert.equal(sha(paths.kernelPath), options.exeSha256);
  const getState = async () => (await js("window.reverie.request('getState', {})")).state;
  const initial = await getState();
  assert.equal(initial.core.implementation, "rust");
  assert.equal(initial.workspace.project_root, project);
  const database = path.join(initial.workspace.project_data_dir, "conversations.sqlite3");
  assert.ok(path.resolve(database).startsWith(root + path.sep), "Database outside the synthetic workspace");
  if (phase === "write") {
    await typeText(prompts[0]);
    await key("Enter");
    await until(() => first.held, "First prompt never completed");
    await until(queued, "Queue behavior unavailable");
    const initialText = queueFault === "read" ? "unsaved original A" : prompts[1];
    await typeText(initialText);
    await key("Enter");
    const head = "document.querySelector('.queue-summary')";
    await until(head + "?.textContent === " + JSON.stringify(initialText) + " && " + box + ".value === ''", "A was not queued");
    assert.equal(runs.length, 1);
    if (queueFault === "read") {
      const editor = "document.querySelector('.queue-editor textarea')";
      const saveEdit = "document.querySelector('.queue-editor button')";
      const old = await js("localStorage.getItem(" + JSON.stringify(queueKey()) + ")");
      assert.equal(JSON.parse(old)[0].text, initialText);
      await click(head);
      await typeText(prompts[1], editor);
      await js("((key) => { const set = Storage.prototype.setItem; Storage.prototype.setItem = function(name, value) {" +
        "if (this === localStorage && name === key) { Storage.prototype.setItem = set; throw new Error('Injected edit failure'); }" +
        "return set.call(this, name, value); }; })(" + JSON.stringify(queueKey()) + ")");
      await js(saveEdit + ".scrollIntoView({ block: 'nearest' })");
      await click(saveEdit);
      await until("document.querySelector('.composer .persistent-error')?.textContent.includes('Injected edit failure')", "Missing edit fault");
      first.release();
      await until("!document.querySelector('.send-behavior') && !!" + editor, "Queue editor disappeared during the reply");
      await delay(1100);
      assert.equal(runs.length, 1, "Dispatched the original text during an edit");
      assert.equal(await js("localStorage.getItem(" + JSON.stringify(queueKey()) + ")"), old);
      assert.equal(await js(editor + ".value"), prompts[1]);
      record("unsaved edit retained", { original: initialText, edited: prompts[1] });
      const capture = await win.webContents.capturePage();
      assert.ok(!capture.isEmpty());
      fs.writeFileSync(path.join(root, "editor-retry.png"), capture.toPNG());
      await js(saveEdit + ".scrollIntoView({ block: 'nearest' })");
      await click(saveEdit);
      await until("!document.querySelector('.queue-editor') && " + head + "?.textContent === 'queued A'", "Queue edit retry failed");
    } else first.release();
    await until(() => history.held, "A did not reach its saved history refresh");
    await settle();
    assert.equal(await js("Array.from(document.querySelectorAll('.queue-row button')).filter(node => node.disabled).length"), 4,
      "A submitted queue head must be immutable");
    assert.equal(await js(queued), true);
    await typeText(prompts[2]);
    configArmed = true;
    await key("Enter");
    await until(() => config.held, "B configuration was not read during A history refresh");
    await typeText(newer);
    assert.deepEqual(await snapshot("both-pending"), [prompts[1]]);
    if (pendingRemoval) {
      // Commit B while A is still visible. Reject one read or the exact
      // [A,B] -> [B] write. The app must save its own receipt and all other state.
      assert.equal(configCalls, 1);
      configArmed = false;
      config.release();
      await until("document.querySelectorAll('.queue-summary').length === 2", "B was not queued");
      assert.deepEqual(await snapshot("before-fault"), prompts.slice(1));
      if (queueFault === "read") {
        await js("((key) => { const get = Storage.prototype.getItem; Storage.prototype.getItem = function(name) {" +
          "if (this === localStorage && name === key) { Storage.prototype.getItem = get; throw new Error('Injected queue read failure'); }" +
          "return get.call(this, name); }; })(" + JSON.stringify(queueKey()) + ")");
      } else await js("((key) => {" +
        "const set = Storage.prototype.setItem, before = localStorage.getItem(key);" +
        "const after = JSON.stringify(JSON.parse(before).slice(1));" +
        "Storage.prototype.setItem = function(name, value) {" +
        "if (this === localStorage && name === key && value === after && this.getItem(key) === before) {" +
        "Storage.prototype.setItem = set; throw new Error('Injected queue removal failure'); }" +
        "return set.call(this, name, value); }; })(" + JSON.stringify(queueKey()) + ")");
      history.release();
      const diagnostic = queueFault === "read" ? "Could not read the queue" : "Injected queue removal failure";
      await until("document.querySelector('.composer .persistent-error')?.textContent.includes(" + JSON.stringify(diagnostic) + ") && " + paused,
        "The queue did not pause after the injected " + queueFault + " failure");
      record("queue removal " + queueFault + " rejected");
    } else {
      history.release();
      await until(idle, "A did not leave the queue while B was pending");
      assert.deepEqual(await snapshot("before-B"), []);
      assert.deepEqual(runs.map(r => r.prompt), prompts.slice(0, 2));
      assert.equal(configCalls, 1);
      configArmed = false;
      config.release();
      await until(() => runs.some(r => r.prompt === prompts[2] && r.runId), "B never completed");
      await until(idle, "Queue did not drain");
    }
    assert.deepEqual(runs.map(r => r.prompt), expected);
    assert.deepEqual(runs.map(r => r.sessionId), expected.map(() => sessionId));
    assert.deepEqual(runs.map(r => r.configured), [false, true, true].slice(0, expected.length));
    assert.equal(new Set(runs.map(r => r.runId)).size, expected.length);
  } else {
    sessionId = read(path.join(root, "write.json")).sessionId;
    await until(box + ".value === " + JSON.stringify(newer), "Cold restart lost the newer draft");
    if (phase === "recover") {
      // Leave the restored queue idle through two automatic dispatch intervals.
      await delay(1100);
      assert.deepEqual(runs, []);
      assert.equal(initial.sessions.current_session_id, sessionId);
      assert.deepEqual(await snapshot("restored", true), prompts.slice(1));
      await click(resumeButton);
      await until(() => runs.some(r => r.prompt === prompts[2] && r.runId), "B did not complete after manual resume");
      assert.deepEqual(runs.map(r => [r.prompt, r.sessionId, r.configured]), [[prompts[2], sessionId, true]]);
    }
  }
  await until("document.querySelectorAll('.message-column .message.user .user-text').length >= " + expected.length + " && " +
    (pendingRemoval ? paused : idle), "Saved transcript unavailable");
  await settle();
  assert.deepEqual(await js("Array.from(document.querySelectorAll('.message-column .message.user .user-text'), n => n.textContent)"), expected);
  assert.deepEqual(await snapshot(phase, pendingRemoval), pendingRemoval ? prompts.slice(1) : []);
  assert.equal((await getState()).sessions.current_session_id, sessionId);
  const session = (await js("window.reverie.request('getSession'," + JSON.stringify({ projectRoot: project, sessionId, select: false }) + ")")).session;
  assert.equal(session.id, sessionId);
  assert.deepEqual(users(session.messages), expected);
  assert.deepEqual(session.messages.filter(m => m.role === "assistant").map(m => m.content), answers.slice(0, expected.length));
  if (ipcError) throw ipcError;
  assert.deepEqual(actions.filter(a => ["runPrompt", "resumePrompt", "stopPrompt", "steerPrompt"].includes(a)),
    phase === "write" ? expected.map(() => "runPrompt") : phase === "recover" ? ["runPrompt"] : []);
  save(path.join(root, phase + ".json"), { pid: process.pid, core: initial.core, database, sessionId, runs, timeline });
  app.quit();
}

async function runner() {
  const [binary, output, scenario] = process.argv.slice(2);
  const queueFault = scenario === "--queue-write-failure" ? "write" : scenario === "--queue-read-failure" ? "read" : undefined;
  if (!binary || !output || (scenario && !queueFault)) {
    throw Error("Usage: node rust-queue-electron-smoke.cjs <Rust-exe> <output> [--queue-write-failure|--queue-read-failure]");
  }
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
  // A synthetic project under a checkout must never become a task worktree of the enclosing repository.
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
  save(path.join(root, "identity.json"), before);
  const requests = [], phases = [], allRuns = [];
  let phase, failure;
  const server = http.createServer(async (req, res) => {
    try {
      if (phase !== "recover") assert.equal(phase, "write", "Model request on restart");
      assert.equal(req.method, "POST");
      assert.equal(req.url, "/v1/chat/completions");
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      assert.equal(body.model, "queue-fixture");
      assert.equal(body.stream, false);
      const prompt = users(body.messages).at(-1);
      assert.ok(prompts.includes(prompt), "Unexpected prompt at loopback provider");
      if (phase === "recover") assert.equal(prompt, prompts[2]);
      requests.push(prompt);
      const message = { role: "assistant", content: answers[prompts.indexOf(prompt)] };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ choices: [{ message, finish_reason: "stop" }] }));
    } catch (error) { failure ||= error; res.destroy(); }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    save(path.join(application, ".reverie/config.json"), { mode: "reverie", auto_index: false, stream_responses: false,
      active_model_source: "standard", active_model_index: 0, api_max_retries: 0,
      models: [{ profile_id: "queue-fixture", model: "queue-fixture", provider: "openai-chat",
        base_url: "http://127.0.0.1:" + server.address().port + "/v1" }],
      security: { permission_mode: "default", permission_level: "read_only" } });
    save(path.join(runtime, "desktop-settings.json"), { projectRoot: project, coreAppRoot: application,
      ui: { language: "en-US", startupMode: "gui", uiVariant: "classic", classicTheme: "dark" } });
    save(path.join(runtime, "notification-preferences.json"), { muted: true });
    for (phase of queueFault ? ["write", "recover", "restart"] : ["write", "restart"]) {
      const expected = queueFault && phase === "write" ? prompts.slice(0, 2) : prompts;
      const requestOffset = requests.length;
      const file = path.join(root, phase + "-options.json");
      save(file, { root, project, application, runtime, ui, executable, exeSha256: before.exeSha256, phase, queueFault });
      const child = spawn(electron, [__filename, file], { cwd: ui, env, windowsHide: true, stdio: "ignore" });
      const timer = setTimeout(() => child.kill(), 180000);
      try {
        const [code, signal] = await once(child, "close");
        phases.push({ phase, pid: child.pid, code, signal });
        if (failure) throw failure;
        const errorFile = path.join(root, phase + "-failure.json");
        if (fs.existsSync(errorFile)) throw Error(read(errorFile).error);
        assert.equal(code, 0, "Electron exited during " + phase + " with signal " + signal);
      } finally { clearTimeout(timer); }
      assert.deepEqual(requests, expected);
      phases.at(-1).requests = requests.slice(requestOffset);
      const written = read(path.join(root, "write.json"));
      const current = read(path.join(root, phase + ".json"));
      assert.equal(current.sessionId, written.sessionId);
      assert.equal(current.database, written.database);
      assert.equal(current.pid, phases.at(-1).pid);
      allRuns.push(...current.runs);
      assert.equal(new Set(allRuns.map(run => run.runId)).size, expected.length);
      phases.at(-1).sqlite = verifyDatabase(current.database, current.sessionId, allRuns, expected);
    }
    assert.deepEqual(identity(), before);
    const written = read(path.join(root, "write.json"));
    save(path.join(root, "report.json"), { passed: true, root, phases, core: written.core, exe_sha256: before.exeSha256,
      sessionId: written.sessionId, runs: allRuns, timeline: written.timeline, requests, restartRequests: phases.at(-1).requests.length,
      ...(queueFault ? { recovery: read(path.join(root, "recover.json")).timeline, injectedQueueRemovalFailure: true, queueFault } : {}),
      scope: "Electron input, delayed real IPC replies, native Rust and SQLite, synthetic loopback model, cold restart. " +
        (queueFault ? "One injected local queue removal " + queueFault + " failure and a manual resume on restart. " : "") +
        (queueFault === "read" ? "Queue edit retry with an injected save failure. " : "") +
        "No packaged or external model claim." });
    console.log(JSON.stringify({ passed: true, root, prompts: prompts.length, requests: requests.length, restartRequests: 0 }));
  } catch (error) {
    save(path.join(root, "failure.json"), { passed: false, phase, phases, requests, error: error.stack });
    throw Error(root + "\n" + error.stack);
  } finally {
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
  }
}

if (process.versions.electron) {
  const options = read(process.argv[2]);
  probe(options).catch(error => {
    save(path.join(options.root, options.phase + "-failure.json"), { error: error.stack });
    require("electron").app.exit(1);
  });
} else {
  runner().catch(error => { console.error(error); process.exitCode = 1; });
}
