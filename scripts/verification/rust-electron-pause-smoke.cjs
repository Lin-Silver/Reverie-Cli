const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const http = require("node:http");
const { once } = require("node:events");
const { spawn } = require("node:child_process");

const text = "pause-after-approved-desktop-write";
const hardText = "hard-stop-after-desktop-resume";
const toolId = "pause-fixture-write";
const artifact = "pause-result.txt";
const written = "exactly one approved fixture write";
const selector = '.composer-action[data-action="';
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

async function electronProbe() {
  const { app, BrowserWindow, ipcMain } = require("electron");
  const opts = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
  const handle = ipcMain.handle.bind(ipcMain);
  const actions = [];
  ipcMain.handle = (channel, handler) => handle(channel, channel === "core:request"
    ? async (event, action, payload) => {
        actions.push({ action, retainForResume: payload?.retainForResume });
        return handler(event, action, payload);
      } : handler);
  app.setName("Reverie pause verification");
  fs.mkdirSync(path.join(opts.runtime, "user-data"), { recursive: true });
  app.setPath("userData", path.join(opts.runtime, "user-data"));
  // Use the real main process and renderer without opening an interactive window.
  BrowserWindow.prototype.show = function () {};
  process.env.REVERIE_DESKTOP_RUNTIME_ROOT = opts.runtime;
  process.argv = [process.execPath, opts.ui, "--gui", "--project", opts.project];
  require(path.join(opts.ui, "dist-electron", "main.js"));
  await app.whenReady();

  let win;
  try {
    for (let i = 0; i < 350 && !win; i++) {
      win = BrowserWindow.getAllWindows().find(w => w.getTitle() === "Reverie");
      if (!win) await delay(40);
    }
    assert(win, "actual desktop window did not initialize");
    const js = expression => win.webContents.executeJavaScript(expression, true);
    async function wait(expression, label) {
      for (let i = 0; i < 350; i++) {
        if (await js(expression)) return;
        await delay(40);
      }
      throw Error(label + ": " + await js("document.body.innerText.slice(-1300)"));
    }
    const button = mode => "document.querySelector(" + JSON.stringify(selector + mode + '"]') + ")";
    await wait("!!window.reverie && !!document.querySelector('.composer textarea')", "renderer not ready");
    const initial = (await js("window.reverie.request('getState',{})")).state;
    assert.equal(initial.core.implementation, "rust");
    await js("document.querySelector('.composer textarea').focus()");
    await win.webContents.insertText(text);
    await wait(button("send") + "?.disabled === false", "Send did not enable");
    await js(button("send") + ".click()");
    const approve = "Array.from(document.querySelectorAll('.approval-panel button')).find(b => ['Allow','Allow once','允许一次','允许'].includes(b.textContent.trim()))";
    await wait("!!(" + approve + ")", "one-time write approval did not appear");
    await js("(" + approve + ").click()");
    await wait("document.body.innerText.includes('PAUSE_STREAM_OPEN') && !!" + button("pause"), "partial stream not shown");
    const file = path.join(opts.project, artifact);
    const before = fs.statSync(file, { bigint: true });
    assert.equal(fs.readFileSync(file, "utf8"), written);
    const clickedAt = await js("(() => { const at = Date.now(); " + button("pause") + ".click(); return at; })()");
    await wait(button("resume") + "?.disabled === false", "Continue did not enable");
    const interrupted = await fetch(opts.status).then(r => r.json());
    assert.equal(interrupted.requests, 2, "pause initiated an automatic retry");
    assert.equal(interrupted.complete, false, "paused stream was not disconnected while still open");
    assert.equal(await js("document.querySelector('.composer textarea').value"), "", "a persisted paused prompt was restored as an unsent draft");
    await js("document.querySelector('.composer textarea').focus()");
    await win.webContents.insertText("independent unsent draft");
    const originalRow = await js("document.querySelector('.session-item.active .session-meta')?.textContent.split('·')[0].trim()");
    assert(originalRow, "paused session absent from sidebar");
    await js("document.querySelector('.new-chat-button').click()");
    await wait("!!" + button("send") + " && !document.body.innerText.includes('PAUSE_STREAM_OPEN')", "another session inherited paused state");
    assert.equal((await fetch(opts.status).then(r => r.json())).requests, 2, "switching sessions resumed an earlier request");
    await js("Array.from(document.querySelectorAll('.session-item')).find(item => item.querySelector('.session-meta')?.textContent.split('·')[0].trim() === " + JSON.stringify(originalRow) + ").click()");
    await wait(button("resume") + "?.disabled === false && document.body.innerText.includes('PAUSE_STREAM_OPEN')", "original session could not be selected for explicit resume");
    await js(button("resume") + ".click()");
    await wait("document.body.innerText.includes('PAUSE_RESUME_DONE') && !!" + button("send"), "resumed reply not finalized");
    const resumed = (await js("window.reverie.request('getState',{})")).state;
    const sessionId = resumed.sessions.current_session_id;
    const session = (await js("window.reverie.request('getSession'," +
      JSON.stringify({ projectRoot: opts.project, sessionId, select: false }) + ")")).session;
    assert.equal(session.messages.filter(m => m.role === "user" && JSON.stringify(m).includes(text)).length, 1);
    assert.deepEqual(actions.filter(x => x.action === "stopPrompt"), [{ action: "stopPrompt", retainForResume: true }]);
    assert.equal(actions.filter(x => x.action === "resumePrompt").length, 1);
    assert.equal(actions.filter(x => x.action === "resolveApproval").length, 1);
    assert.equal(fs.statSync(file, { bigint: true }).mtimeNs, before.mtimeNs, "approved file was rewritten on resume");
    assert.equal(fs.readFileSync(file, "utf8"), written);
    await js("document.querySelector('.composer textarea').focus()");
    assert.equal(await js("document.querySelector('.composer textarea').value"), "independent unsent draft", "Continue lost or rewrote the unsent draft");
    await js("document.querySelector('.composer textarea').select()");
    await win.webContents.insertText(hardText);
    await wait(button("send") + "?.disabled === false", "second Send did not enable");
    await js(button("send") + ".click()");
    await wait("document.body.innerText.includes('HARD_STOP_STREAM_OPEN') && !!" + button("pause"), "hard-stop stream did not start");
    const hardRequestedAt = Date.now();
    const hardReply = await js("window.reverie.request('stopPrompt'," + JSON.stringify({ projectRoot: opts.project, sessionId }) + ")");
    assert.equal(hardReply.state, "stopping");
    await wait("!!" + button("send"), "hard stop left a Continue action");
    const afterStop = (await js("window.reverie.request('getSession'," +
      JSON.stringify({ projectRoot: opts.project, sessionId, select: false }) + ")")).session;
    assert.equal(afterStop.metadata.prompt_run.state, "cancelled");
    // Session cancellation and the fixture's observation of the peer close arrive independently.
    const hardDeadline = hardRequestedAt + 5000;
    let final;
    do {
      final = await fetch(opts.status, { signal: AbortSignal.timeout(1000) }).then(r => r.json());
      if (final.hardClosedAt !== undefined || Date.now() >= hardDeadline) break;
      await delay(40);
    } while (true);
    assert.equal(final.hardRequests, 1);
    assert.equal(final.hardComplete, false, "hard stop did not close a still-open stream");
    const hardProviderDisconnectedMs = final.hardClosedAt - hardRequestedAt;
    assert(hardProviderDisconnectedMs >= 0 && hardProviderDisconnectedMs < 5000, "hard stop left the provider stream open too long");
    fs.writeFileSync(opts.report, JSON.stringify({ clickedAt, sessionId, singleApproval: true, unchangedArtifact: true, isolatedSessionSwitch: true, hardStop: true, hardProviderDisconnectedMs }, null, 2));
  } finally {
    app.quit();
  }
}

async function runner() {
  const repo = path.resolve(__dirname, "../..");
  const ui = path.join(repo, "ReverieCli-ui");
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "rv-electron-pause-"));
  const project = path.join(root, "project");
  const application = path.join(root, "app");
  const runtime = path.join(root, "desktop");
  for (const dir of [project, path.join(application, ".reverie"), runtime]) fs.mkdirSync(dir, { recursive: true });
  let requests = 0, hardRequests = 0, hardComplete, hardClosedAt, closeAt, complete, failed, child, timer, output = "";
  const reply = (res, delta, finish = null) => res.write("data: " + JSON.stringify({
    choices: [{ index: 0, delta, finish_reason: finish }]
  }) + "\n\n");
  const server = http.createServer(async (req, res) => {
    try {
      if (req.url === "/fixture-state" && req.method === "GET") {
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify({ requests, closeAt, complete, hardRequests, hardComplete, hardClosedAt }));
        return;
      }
      assert.equal(req.url, "/v1/chat/completions");
      assert.equal(req.method, "POST");
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      assert.equal(body.model, "desktop-pause-fixture");
      assert.equal(body.stream, true);
      if (body.messages.findLast(m => m.role === "user")?.content === hardText) {
        hardRequests++;
        assert.equal(hardRequests, 1, "hard-stop prompt was retried");
        res.setHeader("content-type", "text/event-stream");
        res.once("close", () => { hardComplete = res.writableFinished; hardClosedAt = Date.now(); });
        reply(res, { content: "HARD_STOP_STREAM_OPEN" });
        return;
      }
      assert.equal(body.messages.filter(m => m.role === "user" && JSON.stringify(m).includes(text)).length, 1);
      requests++;
      res.setHeader("content-type", "text/event-stream");
      const toolResults = body.messages.filter(m => m.role === "tool" && m.tool_call_id === toolId);
      if (requests === 1) {
        assert.equal(toolResults.length, 0);
        reply(res, { tool_calls: [{ index: 0, id: toolId, type: "function", function: {
          name: "create_file", arguments: JSON.stringify({ path: artifact, content: written })
        } }] }, "tool_calls");
      } else {
        assert.equal(toolResults.length, 1, "committed tool result missing or duplicated");
        assert.equal(JSON.parse(toolResults[0].content).success, true, "fixture file creation failed");
        if (requests === 2) {
          res.once("close", () => {
            closeAt = Date.now();
            complete = res.writableFinished;
          });
          reply(res, { content: "PAUSE_STREAM_OPEN" });
          return;
        }
        assert.equal(requests, 3, "the renderer submitted an extra request");
        assert.equal(complete, false, "continued while original stream still open");
        reply(res, { content: "PAUSE_RESUME_DONE" }, "stop");
      }
      res.end("data: [DONE]\n\n");
    } catch (error) {
      failed = error;
      res.destroy();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const base = "http://127.0.0.1:" + server.address().port;
  fs.writeFileSync(path.join(application, ".reverie", "config.json"), JSON.stringify({
    models: [{ model: "desktop-pause-fixture", provider: "openai-chat", profile_id: "pause-fixture",
      base_url: base + "/v1", api_key_env: "REVERIE_DESKTOP_PAUSE_KEY" }],
    active_model_source: "standard", active_model_index: 0, auto_index: false,
    stream_responses: true, mode: "reverie", api_max_retries: 0,
    security: { permission_level: "full_control", permission_mode: "strict" }
  }));
  fs.writeFileSync(path.join(runtime, "desktop-settings.json"), JSON.stringify({
    projectRoot: project, coreAppRoot: application,
    ui: { language: "en-US", startupMode: "gui", uiVariant: "classic", classicTheme: "dark" }
  }));
  const settings = path.join(root, "probe.json");
  const report = path.join(root, "report.json");
  fs.writeFileSync(settings, JSON.stringify({ ui, runtime, project, report, status: base + "/fixture-state" }));
  try {
    const env = { ...process.env, NO_PROXY: "127.0.0.1,localhost", REVERIE_DESKTOP_PAUSE_KEY: "fixture-only" };
    delete env.ELECTRON_RUN_AS_NODE;
    const electron = require(path.join(ui, "node_modules", "electron"));
    child = spawn(electron, [__filename, settings], { cwd: ui, env, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
    child.stdout.on("data", c => output = (output + c).slice(-16000));
    child.stderr.on("data", c => output = (output + c).slice(-16000));
    timer = setTimeout(() => child.kill(), 85_000);
    const [code] = await once(child, "close");
    if (failed) throw failed;
    assert.equal(code, 0, output || "Electron pause probe failed");
    const evidence = JSON.parse(fs.readFileSync(report, "utf8"));
    assert.equal(requests, 3);
    assert.equal(complete, false);
    const providerDisconnectedMs = closeAt - evidence.clickedAt;
    assert(providerDisconnectedMs >= 0 && providerDisconnectedMs < 5000);
    assert.equal(hardRequests, 1, "hard Stop was retried before Electron exited");
    console.log(JSON.stringify({ ...evidence, providerDisconnectedMs, requests, report }));
  } finally {
    clearTimeout(timer);
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
  }
}

if (process.versions.electron) {
  electronProbe().catch(error => {
    console.error(error);
    require("electron").app.exit(1);
  });
} else {
  runner().catch(error => { console.error(error); process.exitCode = 1; });
}
