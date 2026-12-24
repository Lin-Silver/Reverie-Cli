// Real Rust SDK bridge and hidden Electron browser. Synthetic files and two loopback origins only.
const { app, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const { createHash, randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled, binary, destination] = process.argv.slice(2, 5).map(p => path.resolve(p));
// The default remains the normal-mode selection regression. The other two modes
// exercise a strict, separately approved click on an isolated local form.
const mode = process.argv[5] ?? "select";
assert(compiled && binary && destination && ["select", "allow", "deny"].includes(mode) && process.argv.length <= 6,
  "Usage: electron rust-browser-frame-transfer-native-smoke.cjs <compiled electron modules> <CLI> <evidence directory> [select|allow|deny]");
const strict = mode !== "select", deny = mode === "deny";
const { CoreBridge } = require(path.join(compiled, "core-bridge.js"));
const { DesktopBrowser } = require(path.join(compiled, "desktop-browser.js"));
fs.mkdirSync(destination, { recursive: true });
const root = fs.mkdtempSync(path.join(destination, strict ? "native-multipart-" : "native-frame-transfer-"));
const project = path.join(root, "workspace"), data = path.join(root, "data"), temp = path.join(root, "tmp");
const folder = path.join(project, "payload");
const nested = strict ? "嵌套 空格/a.txt" : "nested/b.txt";
for (const dir of [path.dirname(path.join(folder, nested)), path.join(data, ".reverie"), temp]) fs.mkdirSync(dir, { recursive: true });
fs.writeFileSync(path.join(folder, "a.txt"), "first original");
fs.writeFileSync(path.join(folder, nested), "second original");
const binaryBytes = Buffer.from([0, 255, 128, 10, 13]);
fs.writeFileSync(path.join(project, "single.bin"), binaryBytes);
app.setPath("userData", path.join(root, "user"));
app.disableHardwareAcceleration();
app.commandLine.appendSwitch("site-per-process");
app.on("window-all-closed", () => {});
process.env.NO_PROXY = "localhost,127.0.0.1";
const report = {
  mode, chromium: process.versions.chrome,
  binarySha256: createHash("sha256").update(fs.readFileSync(binary)).digest("hex"),
  requests: [], approvals: [], checks: [], observations: [],
};
const servers = [];
let parent, core, browser, modelFailure, child, main, tab, step = 0;
const actions = ["open", "observe", "upload", "observe", "upload"];
if (strict) actions.push("observe", "click");
const planned = [];
let approvedPost = false;
const expectedParts = [
  ["folder", "payload/a.txt", Buffer.from("first original")],
  ["folder", "payload/" + nested, Buffer.from("second original")],
  ["single", "single.bin", binaryBytes],
];
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const files = [
  { title: "Folder", path: "payload/", directory: true, receipt: { bytes: 29, files: 2, path: "payload/" } },
  { title: "File", path: "single.bin", directory: false, receipt: { bytes: 5, path: "single.bin", sha256: digest(binaryBytes) } },
];

async function serve(handler) {
  const server = http.createServer(handler);
  servers.push(server);
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  return server.address().port;
}

function reply(res, message) {
  res.writeHead(200, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ choices: [{ message, finish_reason: message.tool_calls ? "tool_calls" : "stop" }] }));
}

async function model(req, res) {
  try {
    let text = "";
    for await (const chunk of req) text += chunk;
    const body = JSON.parse(text);
    if (!body.tools?.length && body.messages[1]?.content.startsWith("Review the following tool calls.")) {
      const review = JSON.parse(body.messages[1].content.split("\n\n").slice(1).join("\n\n"));
      assert(review.calls.every(call => call.tool === "browser" || call.name === "browser"), "Unexpected tool in synthetic review");
      return reply(res, { role: "assistant", content: JSON.stringify({
        reviews: review.calls.map(call => ({ id: call.id, risk: "low", decision: "allow", reason: "Loopback fixture", concerns: [] })),
        batch_risk: "low",
      }) });
    }
    assert(body.tools.some(tool => tool.function.name === "browser"));
    const last = body.messages.at(-1);
    const result = last.role === "tool" ? JSON.parse(last.content) : undefined;
    if (result?.status === "pending_approval") return reply(res, { role: "assistant", content: "Awaiting approval" });
    if (deny && step === actions.length) {
      assert.equal(result?.success, false, JSON.stringify(result));
      assert.match(JSON.stringify(result), /User denied the tool request\./i);
      assert(!report.denialObserved, "Denied request was repeated");
      report.denialObserved = true;
      return reply(res, { role: "assistant", content: "Submission denied" });
    }
    if (step > 0) assert.equal(result?.success, true, JSON.stringify(result));
    if (step === 1) tab = result.data.result.tab.tab_id;
    if (step === 3 || step === 5) {
      const file = files[(step - 3) / 2];
      assert.deepEqual(result.data.file, file.receipt);
      report.checks.push("Native receipt matched " + file.path);
    }
    if (step === actions.length) return reply(res, { role: "assistant", content: "Transfer verified" });
    const action = { action: actions[step] };
    if (action.action === "open") action.url = main + "/";
    if (action.action === "observe") action.tab_id = tab;
    if (action.action === "upload") {
      const file = files[(step - 2) / 2];
      const entry = result.data.result.observation.elements.find(element => element.name === file.title);
      assert(entry, "Missing child " + file.title);
      assert.equal(entry.origin, child);
      assert.equal(entry.upload_directory, file.directory);
      report.observations.push({ kind: file.title, childOrigin: entry.origin });
      Object.assign(action, { element_id: entry.element_id, target: result.data.target, origin: entry.origin, path: file.path });
    }
    if (action.action === "click") {
      const entry = result.data.result.observation.elements.find(element => element.name === "Send locally");
      assert(entry, "Missing synthetic child submit button");
      assert.equal(entry.origin, child);
      assert.equal(entry.role, "button");
      report.observations.push({ kind: "Send locally", childOrigin: entry.origin });
      Object.assign(action, { element_id: entry.element_id, target: result.data.target });
    }
    planned.push(action);
    step += 1;
    reply(res, { role: "assistant", content: null, tool_calls: [{
      id: "test-" + step, type: "function", function: { name: "browser", arguments: JSON.stringify(action) },
    }] });
  } catch (error) {
    modelFailure = error;
    res.writeHead(500).end();
  }
}

// Inspect exact MIME filenames without normalizing or treating them as filesystem paths.
async function receive(req, res) {
  try {
    assert(approvedPost && report.approvals.length === actions.length, "Submission before explicit control approval");
    assert.equal(req.headers.origin, child);
    assert.equal(req.headers.host, new URL(child).host);
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert(!report.parts, "Duplicate submission");
    const type = /^multipart\/form-data; boundary=([A-Za-z0-9_-]+)$/.exec(req.headers["content-type"]);
    assert(type);
    const chunks = [];
    let total = 0;
    for await (const chunk of req) {
      total += chunk.length;
      assert(total < 8192);
      chunks.push(chunk);
    }
    const encoded = Buffer.concat(chunks).toString("latin1");
    const pieces = encoded.split("--" + type[1]);
    assert.equal(pieces.shift(), "");
    assert.equal(pieces.pop(), "--\r\n");
    assert.equal(pieces.length, expectedParts.length);
    const parts = pieces.map(piece => {
      assert(piece.startsWith("\r\n") && piece.endsWith("\r\n"));
      const split = piece.indexOf("\r\n\r\n");
      assert(split > 0);
      const headers = Buffer.from(piece.slice(2, split), "latin1").toString("utf8");
      const name = /^Content-Disposition: form-data; name="([^"]+)"; filename="([^"]+)"\r\nContent-Type: [^\r\n]+$/i.exec(headers);
      assert(name, "Unexpected multipart header");
      const bytes = Buffer.from(piece.slice(split + 4, -2), "latin1");
      return [name[1], name[2], bytes];
    });
    const sort = (a, b) => a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0;
    assert.deepEqual(parts.sort(sort), [...expectedParts].sort(sort));
    report.parts = parts.map(([field, name, bytes]) => ({ field, name, bytes: bytes.length, sha256: digest(bytes) }));
    res.writeHead(200, { "Content-Type": "text/plain" }).end("received");
  } catch (error) {
    modelFailure = error;
    res.writeHead(500).end();
  }
}

// The receiving page can already read each file once selection is authorized.
// Refusing a later click only denies the explicit form action in this fixture.
async function checkSnapshot(read) {
  fs.writeFileSync(path.join(folder, "a.txt"), "modified");
  fs.writeFileSync(path.join(folder, nested), "also changed");
  fs.writeFileSync(path.join(project, "single.bin"), "modified");
  const observed = await read(`Promise.all(Array.from(document.querySelectorAll('input'))
    .flatMap(e => Array.from(e.files))
    .map(async f => [f.webkitRelativePath || f.name, Array.from(new Uint8Array(await f.arrayBuffer()))]))`);
  const sort = (a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0;
  assert.deepEqual(observed.sort(sort), expectedParts.map(([, name, bytes]) => [name, [...bytes]]).sort(sort));
  assert.deepEqual(report.requests, [["main", "GET", "/"], ["child", "GET", "/"]]);
}

async function run() {
  child = "http://localhost:" + await serve((req, res) => {
    report.requests.push(["child", req.method, req.url]);
    if (strict && req.method === "POST" && req.url === "/receive") return void receive(req, res);
    if (req.method !== "GET" || req.url !== "/") return res.writeHead(404).end();
    res.writeHead(200, { "Content-Type": "text/html" });
    if (!strict) return res.end('<!doctype html><input type="file" webkitdirectory aria-label="Folder"><input type="file" aria-label="File">');
    res.end('<!doctype html><meta charset="utf-8"><form id="test" method="post" enctype="multipart/form-data" action="/receive">'
      + '<input type="file" name="folder" webkitdirectory aria-label="Folder"><input type="file" name="single" aria-label="File">'
      + '<button type="submit">Send locally</button></form><span id="state">not sent</span>'
      + '<script>document.querySelector("form").onsubmit=async(event)=>{event.preventDefault();'
      + 'const response=await fetch("/receive",{method:"POST",body:new FormData(event.target)});'
      + 'document.getElementById("state").textContent=await response.text();}</script>');
  });
  main = "http://127.0.0.1:" + await serve((req, res) => {
    if (req.method === "POST" && req.url === "/v1/chat/completions") return void model(req, res);
    report.requests.push(["main", req.method, req.url]);
    if (req.method !== "GET" || req.url !== "/") return res.writeHead(404).end();
    res.writeHead(200, { "Content-Type": "text/html" });
    res.end('<!doctype html><title>Parent</title><iframe width="600" height="220" src="' + child + '/"></iframe>');
  });
  fs.writeFileSync(path.join(data, ".reverie", "config.json"), JSON.stringify({
    models: [{ model: "fixture", provider: "openai-chat", base_url: main + "/v1", api_key: "loopback" }],
    mode: "reverie", browser_profile: "persistent", active_model_source: "standard", active_model_index: 0,
    auto_index: false, stream_responses: false, api_max_retries: 0,
    security: { permission_level: "full_control", permission_mode: strict ? "strict" : "normal" },
  }));
  parent = new BrowserWindow({ show: false, width: 850, height: 650, webPreferences: { sandbox: true, contextIsolation: true } });
  const log = () => {};
  core = new CoreBridge(project, data, binary, () => {}, {
    settingsPath: path.join(root, "desktop-settings.json"), tempRoot: temp, discoveryRoots: [data], log,
  });
  browser = new DesktopBrowser(parent, core, log);
  await core.request("initialize", { deferPayloads: true });
  const sessionId = (await core.request("createSession", { name: "Synthetic frame transfer" })).session.id;
  const runId = randomUUID();
  await browser.prepare(project, runId);
  const read = expression => {
    const wc = parent.contentView.children[0].webContents;
    assert.equal(wc.getURL(), main + "/");
    const frame = wc.mainFrame.framesInSubtree.find(item => item.url === child + "/");
    assert(frame);
    return frame.executeJavaScript(expression);
  };
  const approvals = [];
  const running = core.request("runPrompt", {
    sessionId, runId, noIndex: true,
    prompt: strict ? "Select the two synthetic fixture inputs, then submit exactly once to the local fixture only."
      : "Select the two synthetic fixture inputs without submitting.",
  }, message => {
    if (message.event?.type === "approval.request") approvals.push(message.event);
  });
  running.catch(error => { modelFailure ??= error; });
  const ids = new Set();
  for (const [index, kind] of actions.entries()) {
    if (!strict && kind !== "upload") continue;
    const deadline = Date.now() + 20000;
    while (!approvals.length) {
      if (modelFailure) throw modelFailure;
      assert(Date.now() < deadline, "Missing approval for " + index + " " + kind);
      await delay(25);
    }
    const approval = approvals.shift();
    const action = planned[index];
    assert.equal(approval.tool, "browser");
    assert.deepEqual(approval.arguments, action);
    assert.equal(action.action, kind);
    assert.equal(path.resolve(approval.execution_root), project);
    assert(approval.scopes.includes("once"));
    assert(!ids.has(approval.approval_id));
    ids.add(approval.approval_id);
    const beforePosts = report.requests.filter(([, method]) => method !== "GET").length;
    assert.equal(beforePosts, 0);
    if (kind === "open") assert.equal(action.url, main + "/");
    if (kind === "upload") {
      const n = (index - 2) / 2;
      assert.equal(action.path, files[n].path);
      assert.equal(action.origin, child);
      assert.equal(await read("document.querySelectorAll('input')[" + n + "].files.length"), 0);
    }
    if (kind === "click") {
      assert.equal(report.observations.at(-1).childOrigin, child);
      assert.equal(report.observations.at(-1).kind, "Send locally");
      await checkSnapshot(read);
      assert.equal(await read("document.getElementById('state').textContent"), "not sent");
      approvedPost = !deny;
    }
    const decision = deny && kind === "click" ? "deny" : "once";
    report.approvals.push(strict ? {
      kind, path: action.path, origin: action.origin, decision, beforePosts,
      observedControlOrigin: kind === "click" ? report.observations.at(-1).childOrigin : undefined,
    } : { path: action.path, origin: child, before: 0 });
    await core.request("resolveApproval", { sessionId, approvalId: approval.approval_id, decision });
  }
  const response = await running;
  if (modelFailure) throw modelFailure;
  assert.equal(approvals.length, 0);
  assert.equal(response.result.output_text, deny ? "Submission denied" : "Transfer verified", JSON.stringify(response.result));
  if (!strict) {
    await checkSnapshot(read);
    report.checks.push("Both child file inputs were empty before approval; staged nested and binary bytes survived source changes with no form submission");
  } else if (deny) {
    assert.equal(report.denialObserved, true);
    assert.equal(await read("document.getElementById('state').textContent"), "not sent");
    assert.equal(report.parts, undefined);
    assert.deepEqual(report.requests, [["main", "GET", "/"], ["child", "GET", "/"]]);
    report.checks.push("Six one-time approvals followed by explicit denial of the observed submit control; the model received a denial and no POST reached either fixture");
  } else {
    const deadline = Date.now() + 5000;
    while (!report.parts || await read("document.getElementById('state').textContent") !== "received") {
      if (modelFailure) throw modelFailure;
      assert(Date.now() < deadline, "No response from the local receiver");
      await delay(25);
    }
    assert.deepEqual(report.requests, [["main", "GET", "/"], ["child", "GET", "/"], ["child", "POST", "/receive"]]);
    report.checks.push("Seven distinct single-use strict approvals including a separate submit control",
      "Loopback receiver decoded three exact file names and byte sequences after all source files were replaced; one POST, none to the parent");
  }
  browser.finish(runId, false);
}

const timeout = setTimeout(() => { console.error(root, "Timed out"); app.exit(1); }, 75000);
app.whenReady().then(async () => {
  try {
    await run();
    await core.stop("End of synthetic test", true, true);
    core = undefined;
    report.stages = fs.readdirSync(temp).filter(name => name.startsWith("reverie-browser-"));
    assert.deepEqual(report.stages, []);
    assert.equal(report.requests.filter(([, method]) => method === "POST").length, mode === "allow" ? 1 : 0);
    if (modelFailure) throw modelFailure;
    report.passed = true;
  } catch (error) {
    report.passed = false;
    report.error = String((modelFailure || error).stack || error);
  } finally {
    fs.writeFileSync(path.join(root, "report.json"), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ root, ...report }));
    await core?.stop("End of synthetic test", true, true);
    if (parent && !parent.isDestroyed()) parent.destroy();
    for (const server of servers) { server.closeAllConnections(); server.close(); }
    clearTimeout(timeout);
    app.exit(report.passed ? 0 : 1);
  }
});
