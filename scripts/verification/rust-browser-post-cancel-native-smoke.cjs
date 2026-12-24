// Hidden Electron, real Rust SDK, synthetic loopback page and model, no account or external origin.
const { app, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const { createHash, randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");
const [compiled, binary, destination] = process.argv.slice(2, 5).map(p => path.resolve(p));
const phase = process.argv[5] || "headers";
assert(["headers", "body", "deadline"].includes(phase));
const { CoreBridge } = require(path.join(compiled, "core-bridge.js"));
const { DesktopBrowser } = require(path.join(compiled, "desktop-browser.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, "post-cancel-" + phase + "-"));
const project = path.join(root, "workspace"), data = path.join(root, "data"), temp = path.join(root, "tmp");
for (const dir of [project, path.join(data, ".reverie"), temp]) fs.mkdirSync(dir, { recursive: true });
app.setPath("userData", path.join(root, "user"));
app.disableHardwareAcceleration();
app.on("window-all-closed", () => {});
process.env.NO_PROXY = "localhost,127.0.0.1";
const report = { phase, chromium: process.versions.chrome, cli: createHash("sha256").update(fs.readFileSync(binary)).digest("hex"),
  requests: [], actions: [], cancellations: [], completions: [], checks: [] };
let parent, core, browser, failure, base, tab, step = 0, stage, postId, received, disconnected, approved = false;
function reply(res, message) {
  res.writeHead(200, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ choices: [{ message, finish_reason: message.tool_calls ? "tool_calls" : "stop" }] }));
}
async function model(req, res) {
  let raw = "";
  for await (const chunk of req) raw += chunk;
  const body = JSON.parse(raw);
  assert(body.tools.some(tool => tool.function.name === "browser"));
  const last = body.messages.at(-1);
  const result = last.role === "tool" ? JSON.parse(last.content) : undefined;
  if (result?.status === "pending_approval") return reply(res, { role: "assistant", content: "Awaiting approval" });
  let action;
  if (!step) action = { action: "open", url: base + "/" };
  else if (step === 1) {
    assert(result?.success, JSON.stringify(result));
    tab = result.data.result.tab.tab_id;
    action = { action: "observe", tab_id: tab };
  } else if (step === 2) {
    assert(result?.success, JSON.stringify(result));
    const entry = result.data.result.observation.elements.find(e => e.name === "Stalled export");
    assert(entry);
    assert.equal(entry.origin, base);
    assert.equal(entry.post_download_url, base + "/export");
    action = { action: "download_post", target: result.data.target, element_id: entry.element_id, path: "result.bin",
      origin: base, url: entry.post_download_url };
  } else {
    assert.equal(result?.success, false);
    assert.equal(result.data.delivery, "unknown");
    report.toolDelivery = result.data.delivery;
    return reply(res, { role: "assistant", content: "Unknown delivery. Do not retry." });
  }
  step += 1;
  reply(res, { role: "assistant", content: null, tool_calls: [
    { id: "action-" + step, type: "function", function: { name: "browser", arguments: JSON.stringify(action) } },
  ] });
}
const server = http.createServer(async (req, res) => {
  try {
    if (req.method === "POST" && req.url === "/v1/chat/completions") return await model(req, res);
    report.requests.push([req.method, req.url]);
    if (req.url === "/" && req.method === "GET") {
      res.writeHead(200, { "Content-Type": "text/html" });
      return res.end('<!doctype html><title>Download</title><form method="post" action="/export"><input type="hidden" name="x" value="synthetic"><button type="submit">Stalled export</button></form>');
    }
    if (req.url === "/export" && req.method === "POST") {
      assert(approved);
      let raw = "";
      for await (const chunk of req) raw += chunk;
      assert.equal(raw, "x=synthetic");
      assert.equal(received, undefined, "POST must never be replayed");
      received = Date.now();
      res.once("close", () => { if (!res.writableEnded) disconnected = Date.now(); });
      if (phase === "body") {
        res.writeHead(200, { "Content-Type": "application/octet-stream",
          "Content-Length": 524288, "Content-Disposition": "attachment; filename=ignored.bin" });
        res.write(Buffer.alloc(262144, 17));
      }
      return; // Never end the response: the client must disconnect.
    }
    res.writeHead(404).end();
  } catch (error) { failure = error; res.writeHead(500).end(); }
});
async function until(test, label, timeout = 5000) {
  const end = Date.now() + timeout;
  while (!test()) {
    if (failure) throw failure;
    assert(Date.now() < end, label);
    await delay(20);
  }
}
function workspaceClean() {
  return !fs.readdirSync(project).some(name => name.endsWith(".part") || name.endsWith(".bin"));
}
async function run() {
  await new Promise((resolve, reject) => { server.once("error", reject); server.listen(0, "127.0.0.1", resolve); });
  base = "http://127.0.0.1:" + server.address().port;
  fs.writeFileSync(path.join(data, ".reverie", "config.json"), JSON.stringify({
    models: [{ model: "fixture", provider: "openai-chat", base_url: base + "/v1", api_key: "loopback" }],
    mode: "reverie", browser_profile: "ephemeral", active_model_source: "standard", active_model_index: 0,
    auto_index: false, stream_responses: false, api_max_retries: 0,
    security: { permission_level: "full_control", permission_mode: "full_access" },
  }));
  parent = new BrowserWindow({ show: false, width: 850, height: 650, webPreferences: { sandbox: true, contextIsolation: true } });
  const log = () => {};
  core = new CoreBridge(project, data, binary, () => {}, { settingsPath: path.join(root, "desktop-settings.json"),
    tempRoot: temp, discoveryRoots: [data], log });
  browser = new DesktopBrowser(parent, core, log);
  await core.request("initialize", { deferPayloads: true });
  const sessionId = (await core.request("createSession", { name: "Synthetic cancelled download" })).session.id;
  const runId = randomUUID();
  await browser.prepare(project, runId);
  // Observe the real two-way transport, never modify a message or emulate a receipt.
  const onBrowser = core.onBrowserEvent, send = core.request.bind(core);
  core.onBrowserEvent = event => {
    if (event.type === "browser.request") {
      report.actions.push(event.action.action);
      if (event.action.action === "download_post") { postId = event.request_id; stage = path.dirname(event.action.path); }
    }
    if (event.type === "browser.cancel" && event.request_id === postId) report.cancellations.push(event.delivery);
    return onBrowser(event);
  };
  core.request = (name, payload, ...rest) => {
    if (name === "completeBrowserRequest" && payload.completion.request_id === postId) report.completions.push(payload.completion.outcome);
    return send(name, payload, ...rest);
  };
  const approvals = [];
  const running = core.request("runPrompt", { sessionId, runId, prompt: "Export the synthetic record only once", noIndex: true }, message => {
    if (message.event?.type === "approval.request") approvals.push(message.event);
  });
  let finished;
  running.then(response => { finished = response.result; }, error => { finished = { error: String(error.message) }; });
  await until(() => approvals.length || finished, "Missing explicit POST approval", 30000);
  if (!approvals.length) throw new Error(JSON.stringify(finished));
  const approval = approvals[0];
  assert.equal(approval.arguments.action, "download_post");
  assert.equal(approval.arguments.path, "result.bin");
  assert.equal(approval.arguments.origin, base);
  assert.deepEqual(approval.scopes, ["once"]);
  assert.equal(received, undefined);
  assert(workspaceClean());
  approved = true;
  await core.request("resolveApproval", { sessionId, approvalId: approval.approval_id, decision: "once" });
  await until(() => received, "Approved form did not reach the local server", 10000);
  assert.equal(path.dirname(stage), temp);
  assert.match(path.basename(stage), /^reverie-browser-/);
  assert(fs.existsSync(stage));
  assert(workspaceClean());
  assert.equal(disconnected, undefined);
  if (phase === "body") {
    await until(() => fs.readdirSync(stage).some(name => name.endsWith(".part") || name.endsWith(".crdownload")),
      "Streaming Chromium transfer never reached the private staging directory");
  }
  report.startedParts = fs.readdirSync(stage).length;
  report.checks.push("Approval once, one POST began, destination never pre-created");
  const start = Date.now();
  if (phase !== "deadline") {
    const stop = await core.request("stopPrompt", { sessionId, runId });
    report.stop = stop.state;
    assert.equal(stop.run_id, runId);
    assert.equal(stop.state, "stopping");
  }
  await until(() => disconnected, "Network still connected", phase === "deadline" ? 35000 : 5000);
  report.disconnectMs = disconnected - start;
  await until(() => report.completions.length && finished && !fs.existsSync(stage), "Unfinished run, receipt or stage", 10000);
  assert.deepEqual(report.completions, [{ status: "failed", delivery: "unknown" }]);
  if (phase !== "deadline") {
    assert.deepEqual(report.cancellations, ["unknown"]);
  } else {
    assert.equal(report.toolDelivery, "unknown");
    assert.equal(finished.output_text, "Unknown delivery. Do not retry.");
    assert(report.disconnectMs >= 29000);
  }
  assert.equal(approvals.length, 1);
  assert.deepEqual(report.requests, [["GET", "/"], ["POST", "/export"]]);
  assert.deepEqual(report.actions, ["open", "observe", "download_post"]);
  assert(workspaceClean());
  assert(!fs.readdirSync(temp).some(name => name.startsWith("reverie-browser-")));
  report.checks.push("Observed client disconnect and unknown delivery, no new request, output, placeholder or private stage");
  browser.finish(runId, phase !== "deadline");
}
const timeout = setTimeout(() => { console.error(root, "Timeout"); app.exit(1); }, 85000);
app.whenReady().then(async () => {
  try { await run(); report.passed = true; }
  catch (error) { report.passed = false; report.error = String((failure || error).stack || error); }
  finally {
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ root, ...report }));
    await core?.stop("End of local download check", true, true);
    if (parent && !parent.isDestroyed()) parent.destroy();
    server.closeAllConnections(); server.close(); clearTimeout(timeout);
    app.exit(report.passed ? 0 : 1);
  }
});
