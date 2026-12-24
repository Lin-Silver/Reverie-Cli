import { EventEmitter } from "node:events";
import { readFileSync } from "node:fs";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import type { Session, WebContents } from "electron";
import { afterEach, expect, it, vi } from "vitest";
import { ViewHost } from "./view-host";
import { ViewInstances } from "./view-interactions";
import { attachViewFrameGuards, attachViewSession, createViewGuardLog } from "./view-session";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf("  // Generative-view boundaries");
const end = source.indexOf('  mainWindow.once("ready-to-show"', start);
if (start < 0 || end < 0) throw Error("Production view guard installation could not be located.");
const createRegistry = new Function("deps", `const {ViewInstances,executors,stopBeforeStart,log}=deps;
  ${stripTypeScriptTypes(source.slice(source.indexOf("const viewInstances = new ViewInstances("), source.indexOf("const coordinator = new ExecutionCoordinator(")))}
  return viewInstances;`);
const install = new Function("deps", `const {mainWindow,viewHost,viewInstances,viewGuardLog,attachViewFrameGuards,attachViewSession,shell}=deps;
  const viewOwnerWindow=mainWindow, bridge={}, viewOwnerBridge=bridge; ${stripTypeScriptTypes(source.slice(start, end))}`);
const roots: string[] = [];
afterEach(async () => { await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true }))); });

async function fixture() {
  await mkdir("../.runtime/mx-gui/view-tests", { recursive: true });
  const root = await mkdtemp(path.resolve("../.runtime/mx-gui/view-tests/lifecycle-")); roots.push(root);
  await writeFile(path.join(root, "index.html"), "<!doctype html><title>View lifecycle</title>");
  const viewHost = new ViewHost({ root });
  const binding = await viewHost.register({ viewId: "view", sessionId: "selected", revision: 1, directory: root });
  const executors = new Map();
  const stopBeforeStart = new Set<string>();
  const viewInstances = createRegistry({ ViewInstances, executors, stopBeforeStart, log: vi.fn() }) as ViewInstances;
  const owner = { projectRoot: root, sessionId: "selected", viewId: "view", revision: 1 };
  const interactionId = viewInstances.register(owner);
  const session = new EventEmitter() as EventEmitter & {
    protocol: { isProtocolHandled: () => boolean; handle: ReturnType<typeof vi.fn> };
    setPermissionCheckHandler: ReturnType<typeof vi.fn>;
    setPermissionRequestHandler: ReturnType<typeof vi.fn>;
    setDevicePermissionHandler: ReturnType<typeof vi.fn>;
    setDisplayMediaRequestHandler: ReturnType<typeof vi.fn>;
  };
  Object.assign(session, { protocol: { isProtocolHandled: () => false, handle: vi.fn() }, setPermissionCheckHandler: vi.fn(), setPermissionRequestHandler: vi.fn(), setDevicePermissionHandler: vi.fn(), setDisplayMediaRequestHandler: vi.fn() });
  const contents = Object.assign(new EventEmitter(), { session, getURL: () => "file:///app/index.html", send: vi.fn() });
  const worker = { hasActivePrompt: () => true, request: vi.fn(async () => ({ state: "stopping" })) };
  const otherWorker = { hasActivePrompt: () => true, request: vi.fn(async () => ({ state: "stopping" })) };
  executors.set("view-lease", { worker, root, sessionId: "selected", runId: "host-run", nativeRunId: "native-run", interactionId });
  executors.set("prompt-lease", { worker: otherWorker, root, sessionId: "other", runId: "prompt-run" });
  install({ mainWindow: { webContents: contents }, viewHost, viewInstances, viewGuardLog: createViewGuardLog(), attachViewFrameGuards, attachViewSession, shell: { openExternal: vi.fn() } });
  return { root, binding, owner: { ...owner, interactionId }, session, contents, worker, otherWorker, stopBeforeStart, viewHost, viewInstances };
}

it("installs production permission handlers that deny view frames while preserving top-frame paste and fullscreen", async () => {
  const f = await fixture();
  expect(f.session.setPermissionCheckHandler.mock.calls).toHaveLength(1);
  expect(f.session.setPermissionRequestHandler.mock.calls).toHaveLength(1);
  const check = f.session.setPermissionCheckHandler.mock.calls[0][0] as NonNullable<Parameters<Session["setPermissionCheckHandler"]>[0]>;
  const request = f.session.setPermissionRequestHandler.mock.calls[0][0] as NonNullable<Parameters<Session["setPermissionRequestHandler"]>[0]>;
  const contents = f.contents as unknown as WebContents;
  for (const permission of ["clipboard-read", "clipboard-sanitized-write", "fullscreen"] as const) {
    expect(check(contents, permission, "file://", { isMainFrame: true, requestingUrl: "file:///app/index.html" }), permission).toBe(true);
    expect(check(contents, permission, "null", { isMainFrame: false, requestingUrl: f.binding.url }), permission).toBe(false);
    const reply = vi.fn(); request(contents, permission, reply, { isMainFrame: false, requestingUrl: f.binding.url });
    expect(reply).toHaveBeenCalledWith(false);
  }
  expect(check(contents, "media", "file://", { isMainFrame: true, requestingUrl: "file:///app/index.html" })).toBe(false);
});

it.each(["navigation", "renderer-crash"])("revokes view tokens and stops only view callbacks on %s", async reason => {
  const f = await fixture();
  if (reason === "navigation") f.contents.emit("did-start-navigation", { isMainFrame: true }, "file:///app/index.html", false, true);
  else f.contents.emit("render-process-gone", {}, { reason: "crashed", exitCode: 1 });
  expect((await f.viewHost.respond(f.binding.url)).status).toBe(404);
  expect(() => f.viewInstances.require(f.owner)).toThrow(/expired/);
  expect(f.stopBeforeStart.has("view-lease")).toBe(true);
  expect(f.worker.request).toHaveBeenCalledWith("stopPrompt", { projectRoot: f.root, sessionId: "selected", runId: "native-run" });
  expect(f.otherWorker.request).not.toHaveBeenCalled();
  expect(f.stopBeforeStart.has("prompt-lease")).toBe(false);
});

it("stops only the replaced instance once, even when its late release arrives", async () => {
  const f = await fixture();
  const replacement = f.viewInstances.register({ ...f.owner, revision: 2 });
  f.viewInstances.revoke(f.owner.interactionId);
  expect(f.worker.request).toHaveBeenCalledExactlyOnceWith("stopPrompt", { projectRoot: f.root, sessionId: "selected", runId: "native-run" });
  expect(f.viewInstances.require({ ...f.owner, interactionId: replacement, revision: 2 })).toMatchObject({ revision: 2 });
  expect(f.otherWorker.request).not.toHaveBeenCalled();
});

it("keeps the selected view alive when an iframe starts navigation", async () => {
  const f = await fixture();
  f.contents.emit("did-start-navigation", { isMainFrame: false }, f.binding.url, false, false);
  expect((await f.viewHost.respond(f.binding.url)).status).toBe(200);
  expect(f.viewInstances.require(f.owner)).toMatchObject({ sessionId: "selected" });
  expect(f.worker.request).not.toHaveBeenCalled();
});
