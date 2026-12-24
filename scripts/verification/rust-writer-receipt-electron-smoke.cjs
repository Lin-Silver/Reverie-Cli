const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { once } = require("node:events");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

// Match rust-writer-direct-prose-smoke.mjs, but send every turn through the real composer.
const novel_id = "direct-prose";
const prompts = [
  { action: "bootstrap", novel_id, title: "交班之前", brief: "明确1000字短篇", target_chars: 1000, chapter_target_chars: 1000 },
  { action: "complete", novel_id },
  { action: "configure", novel_id, data: Object.fromEntries(["world_bible", "cast_bible", "story_architecture", "style_guide", "roadmap"].map(key => [key, "Explicit " + key + " facts"])) },
  { action: "prepare_chapter", novel_id, chapter: 1, title: "原文", data: { outline: "核对刻度后交班", scene_beats: ["核对", "记录", "交接"] } },
  { kind: "direct", request: "Write the prepared chapter as complete plain prose. The client must preserve and commit it through the native gates." },
  { action: "complete", novel_id },
];
const prose = Array.from({ length: 60 }, (_, i) => i + " 林岚核对这一处刻度，随后将独立的测量结果交给下一班检修员。").join("\n");
const failedLabel = "Manuscript checks failed. Review the audit.";
const deliveredLabel = "Manuscript delivery verified";
const liveLabels = {
  1: failedLabel,
  4: "Writer reports chapter 1 committed (not independently verified)",
  5: "Writer reports manuscript complete (not independently verified)",
};
const read = file => JSON.parse(fs.readFileSync(file, "utf8"));
const save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const sha = file => digest(fs.readFileSync(file));
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

function disk(project) {
  const files = ["novels/direct-prose/tracking/state.json", "novels/direct-prose/tracking/native-commit.json",
    "novels/direct-prose/chapters/chapter-0001.md", "novel/direct-prose/chapter-0001.txt", "novel/direct-prose/manuscript.txt"];
  const state = read(path.join(project, files[0]));
  assert.equal(state.completed_chapters, 1);
  assert.equal(state.status, "complete");
  assert.ok(fs.readFileSync(path.join(project, files.at(-1)), "utf8").includes(prose));
  return files.map(name => {
    const file = path.join(project, name);
    return { name, sha256: sha(file), mtimeNs: String(fs.statSync(file, { bigint: true }).mtimeNs) };
  });
}

async function probe(options) {
  const { app, BrowserWindow, ipcMain } = require("electron");
  const { root, ui, runtime, application, project, executable, phase } = options;
  const actions = [], runs = [];
  const handle = ipcMain.handle.bind(ipcMain);
  ipcMain.handle = (channel, handler) => handle(channel, channel === "core:request"
    ? async (event, action, payload) => {
        actions.push(action);
        const reply = await handler(event, action, payload);
        if (action === "runPrompt") runs.push(reply.result);
        return reply;
      } : handler);
  app.setName("Reverie Writer receipt verification");
  app.setPath("userData", path.join(runtime, "user-data"));
  app.commandLine.appendSwitch("disable-renderer-backgrounding");
  app.commandLine.appendSwitch("disable-background-timer-throttling");
  BrowserWindow.prototype.show = function () {};
  process.argv = [process.execPath, ui, "--gui", "--project", project];
  require(path.join(ui, "dist-electron", "main.js"));
  await app.whenReady();

  let win;
  const js = expression => win.webContents.executeJavaScript(expression, true);
  async function until(condition, label) {
    const deadline = Date.now() + 30000;
    do {
      if (await condition()) return;
      await delay(50);
    } while (Date.now() < deadline);
    throw Error(label + " (" + runs.length + " finished turns, last IPC actions " + actions.slice(-8).join(", ") + ")");
  }
  const wait = (expression, label) => until(() => js(expression), label);
  await until(() => (win = BrowserWindow.getAllWindows().find(w => w.getTitle() === "Reverie")), "No main window");
  const composer = "document.querySelector('.composer textarea')";
  const send = "document.querySelector('.composer-action[data-action=send]')";
  const groups = '.message-column .activity-group[data-activity-category="tool"]';
  const items = groups + " .activity-item";
  const rows = "Array.from(document.querySelectorAll(" + JSON.stringify(items) + "))";
  await wait("!!window.reverie && " + composer + "?.disabled === false", "Composer not ready");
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
  async function checkLive(index) {
    const group = "document.querySelector('.message-column .live-message .activity-group[data-activity-category=tool]')";
    await wait("!!" + group, "Missing live tool group at turn " + (index + 1));
    await js("if (!" + group + ".open) " + group + ".querySelector(':scope > summary').click()");
    const item = group + ".querySelector('.activity-item." + (index === 1 ? "error" : "success") + "')";
    await wait("!!" + item, "Unsettled live Writer result at turn " + (index + 1));
    const label = await js(item + ".querySelector('.activity-copy > small')?.textContent");
    assert.equal(label, liveLabels[index], "Wrong live Writer label at turn " + (index + 1));
    await js(item + ".querySelector(':scope > summary').click()");
    const detail = item + (index === 1 ? ".querySelector('.activity-expanded > pre.error')" : ".querySelector('.activity-expanded > pre:last-of-type')");
    await wait("!!" + detail, "Live detail did not expand");
    const text = await js(detail + ".textContent");
    if (index === 1) assert.match(text, /Writer completion gates remain/);
    assert.equal(runs.length, index, "Result was already replaced by saved history");
    save(path.join(root, "live-" + index + ".json"), { turn: index + 1, label, detailSha256: digest(text) });
  }
  if (phase === "write") {
    for (const [index, prompt] of prompts.entries()) {
      await wait(composer + "?.value === '' && !" + composer + ".disabled", "Composer still busy");
      await js(composer + ".focus()");
      await win.webContents.insertText(JSON.stringify(prompt));
      await wait(send + "?.disabled === false", "Send unavailable");
      await js(send + ".click()");
      if (liveLabels[index]) await checkLive(index);
      await until(() => runs.length > index, "Prompt did not finish at turn " + (index + 1));
      assert.equal(runs[index].success, true, "Writer prompt failed at turn " + (index + 1));
      await wait("!!" + send + " && " + rows + ".length === " + (index + 1), "Saved tool row missing at turn " + (index + 1));
      // The chapter has passed its own gate here. There is no successful completion call yet.
      if (index === 4) assert.equal(await js(rows + ".some(item => item.innerText.includes('Manuscript delivery verified'))"), false);
    }
  }
  const sessionId = (await getState()).sessions.current_session_id;
  assert.ok(sessionId);
  if (phase === "restart") assert.equal(sessionId, read(path.join(root, "write.json")).sessionId);
  const session = (await js("window.reverie.request('getSession'," + JSON.stringify({ projectRoot: project, sessionId, select: false }) + ")")).session;
  assert.equal(session.id, sessionId);
  assert.deepEqual(session.messages.filter(m => m.role === "user").map(m => JSON.parse(m.content)), prompts);
  const tools = session.messages.filter(m => m.role === "tool");
  assert.equal(tools.length, prompts.length);
  assert.equal(new Set(tools.map(m => m.tool_call_id)).size, tools.length);
  const results = tools.map(m => JSON.parse(m.content));
  assert.match(results[1].error, /Writer completion gates remain/);
  assert.equal(results[1].data.writer_receipt.reason, "completion_blocked");
  assert.equal(results[1].data.writer_receipt.delivery, "incomplete");
  assert.equal(results[4].data.writer_receipt.chapter_commit, "committed");
  assert.equal(results[4].data.writer_receipt.delivery, "unknown");
  assert.equal(results[5].data.writer_receipt.delivery, "complete");
  await wait(rows + ".length === " + tools.length, "Tool history not restored");
  // Match the raw result inside each tool disclosure. The assistant also echoes the JSON.
  await js(rows + ".forEach(row => { if (!row.open) row.querySelector(':scope > summary').click(); })");
  await wait(rows + ".every(row => row.querySelector('.activity-expanded > pre'))", "Tool results did not expand");
  const displayed = await js(rows + `.map(row => {
    const title = Array.from(row.querySelectorAll('.activity-expanded > strong')).find(el => el.textContent === 'Tool result');
    const result = title?.nextElementSibling;
    const label = row.querySelector('.activity-copy > small');
    return { status: row.classList.contains('error') ? 'error' : row.classList.contains('success') ? 'success' : '',
      label: label?.textContent ?? '', visible: !label || (label.getClientRects().length > 0 && label.scrollWidth <= label.clientWidth + 1),
      output: result?.tagName === 'PRE' ? result.textContent : null };
  })`);
  const receipts = [];
  for (const [index, message] of tools.entries()) {
    assert.equal(message.name, "serial_novel");
    assert.ok(message.tool_call_id);
    const item = displayed[index];
    const saved = results[index];
    assert.equal(saved.success, index !== 1);
    assert.equal(item.status, index === 1 ? "error" : "success");
    assert.equal(item.status, saved.status);
    assert.equal(item.output, message.content, "Raw tool result changed at turn " + (index + 1));
    assert.equal(item.label, index === 1 ? failedLabel : index === 5 ? deliveredLabel : "");
    assert.ok(item.visible, "Receipt label is hidden or clipped");
    if (phase === "write") {
      const events = runs[index].ui_events.filter(e => e.event === "tool_result" && e.tool_name === "serial_novel");
      assert.equal(events.length, 1);
      assert.equal(events[0].tool_call_id, message.tool_call_id);
      assert.equal(events[0].error, saved.error);
      assert.deepEqual(events[0].data?.writer_receipt, saved.data?.writer_receipt);
      if (liveLabels[index]) assert.equal(read(path.join(root, "live-" + index + ".json")).detailSha256,
        digest(index === 1 ? saved.error : saved.output), "Live diagnostic or output changed in storage");
    }
    if (!saved.data?.writer_receipt) continue;
    receipts.push({ callId: message.tool_call_id, status: item.status, label: item.label,
      receipt: saved.data.writer_receipt, resultSha256: digest(item.output), error: saved.error });
    if (phase === "restart") {
      await js(rows + "[" + index + "].querySelector('summary').scrollIntoView({block:'center',behavior:'instant'})");
      const capture = await win.webContents.capturePage();
      assert.ok(!capture.isEmpty(), "No screenshot from Electron");
      fs.writeFileSync(path.join(root, "restart-turn-" + (index + 1) + ".png"), capture.toPNG());
    }
  }
  assert.equal(receipts.length, 3);
  assert.deepEqual(actions.filter(a => ["runPrompt", "resumePrompt", "callViewTool", "resolveApproval"].includes(a)),
    phase === "write" ? prompts.map(() => "runPrompt") : []);
  save(path.join(root, phase + ".json"), { pid: process.pid, core: initial.core, sessionId, receipts, actions,
    messagesSha256: digest(JSON.stringify(session.messages)), files: disk(project) });
  app.quit();
}

async function runner() {
  const [binary, output] = process.argv.slice(2);
  if (!binary || !output) throw Error("Usage: node rust-writer-receipt-electron-smoke.cjs <Rust-exe> <output>");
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
  const requests = [], phases = [];
  let phase, failure, ended = false;
  const server = http.createServer(async (req, res) => {
    try {
      assert.equal(phase, "write", "Model request on restart");
      assert.equal(req.method, "POST");
      assert.equal(req.url, "/v1/chat/completions");
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      const index = Math.floor(requests.length / 2), followup = requests.length % 2 === 1;
      const last = body.messages.at(-1);
      assert.equal(body.model, "writer-direct-fixture");
      assert.equal(body.stream, false);
      assert.equal(last.role, followup ? "tool" : "user");
      const prompt = JSON.parse(body.messages.findLast(m => m.role === "user").content);
      assert.deepEqual(prompt, prompts[index]);
      requests.push({ turn: index + 1, role: last.role, callId: last.tool_call_id });
      let message;
      if (followup) {
        // Hold only the model acknowledgement until the renderer has exposed the live result.
        if (liveLabels[index]) {
          const deadline = Date.now() + 40000;
          while (!fs.existsSync(path.join(root, "live-" + index + ".json"))) {
            if (ended || res.destroyed) return;
            if (Date.now() > deadline) throw Error("No live Writer observation for turn " + (index + 1));
            await delay(30);
          }
        }
        message = { role: "assistant", content: last.content };
      } else if (prompt.kind === "direct") message = { role: "assistant", content: prose };
      else message = { role: "assistant", content: null, tool_calls: [{ id: "writer-" + requests.length, type: "function",
        function: { name: "serial_novel", arguments: JSON.stringify(prompt) } }] };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ choices: [{ message, finish_reason: message.tool_calls ? "tool_calls" : "stop" }] }));
    } catch (error) { failure ||= error; res.destroy(); }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    save(path.join(application, ".reverie/config.json"), { mode: "writer", auto_index: false, stream_responses: false,
      active_model_source: "standard", active_model_index: 0, api_max_retries: 0,
      models: [{ profile_id: "writer-direct-fixture", model: "writer-direct-fixture", provider: "openai-chat",
        base_url: "http://127.0.0.1:" + server.address().port + "/v1" }],
      security: { permission_mode: "full_access", permission_level: "full_control" } });
    save(path.join(runtime, "desktop-settings.json"), { projectRoot: project, coreAppRoot: application,
      ui: { language: "en-US", startupMode: "gui", uiVariant: "classic", classicTheme: "dark",
        showLiveActivity: true, showToolCalls: true, showToolResults: true, expandToolResults: true } });
    save(path.join(runtime, "notification-preferences.json"), { muted: true });
    for (phase of ["write", "restart"]) {
      const file = path.join(root, phase + "-options.json");
      save(file, { root, project, application, runtime, ui, executable, exeSha256: before.exeSha256, phase });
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
      assert.equal(requests.length, prompts.length * 2);
      assert.deepEqual(disk(project), read(path.join(root, "write.json")).files);
    }
    const written = read(path.join(root, "write.json")), restored = read(path.join(root, "restart.json"));
    assert.deepEqual(restored.receipts, written.receipts);
    assert.equal(restored.messagesSha256, written.messagesSha256);
    assert.deepEqual(restored.files, written.files);
    assert.deepEqual(identity(), before);
    const live = Object.keys(liveLabels).map(index => read(path.join(root, "live-" + index + ".json")));
    save(path.join(root, "report.json"), { passed: true, root, phases, core: written.core, exe_sha256: before.exeSha256,
      sessionId: written.sessionId, live, receipts: written.receipts, requests, restartRequests: 0, files: restored.files,
      scope: "Electron composer and disclosures, actual Rust, synthetic loopback model, cold restart. No packaged or external model claim." });
    console.log(JSON.stringify({ passed: true, root, prompts: prompts.length, requests: requests.length, restartRequests: 0 }));
  } catch (error) {
    save(path.join(root, "failure.json"), { passed: false, phase, phases, requests, error: error.stack });
    throw Error(root + "\n" + error.stack);
  } finally {
    ended = true;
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
