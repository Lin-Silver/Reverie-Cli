import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import { expect, it, vi } from "vitest";
import { samePath } from "./workspace-lifecycle";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf('ipcMain.handle("core:cancel",');
const end = source.indexOf("\n});", start);
if (start < 0 || end < 0) throw Error("Main force stop handler could not be located.");
const register = new Function("deps", "const {ipcMain, mainWindow, bridge, executors, compactions, coordinator, samePath, path} = deps;"
  + stripTypeScriptTypes(source.slice(start, end + 4)));
const root = path.resolve("force-stop-project");
const owner = { projectRoot: root, sessionId: "shared-session", runId: "host-run" };

function fixture(mode: "prompt" | "aio" | "compact" | "idle" = "prompt") {
  const mainFrame = {};
  const bridge = { getProjectRoot: () => root, restart: vi.fn(async () => {}), stop: vi.fn(async () => {}) };
  const worker = mode === "compact" ? bridge : { stop: vi.fn(async () => {}) };
  const assistantId = mode === "aio" ? "aio" : undefined;
  const operation = { worker, root, assistantId, sessionId: owner.sessionId, runId: owner.runId };
  const executors = new Map();
  const compactions = new Map();
  if (mode === "compact") compactions.set(owner.runId, operation);
  if (mode === "prompt" || mode === "aio") executors.set("lease", { ...operation, nativeRunId: "native-run" });
  const entries = [...executors.keys()].map(id => ({ id, projectRoot: root, sessionId: owner.sessionId, assistantId, state: "running" }));
  const coordinator = {
    list: () => entries,
    find: (projectRoot: string, sessionId: string, assistant?: string) => entries.find(item => samePath(item.projectRoot, projectRoot) && item.sessionId === sessionId && item.assistantId === assistant),
  };
  const ipcMain = { handle: vi.fn() };
  register({ ipcMain, mainWindow: { webContents: { mainFrame } }, bridge, executors, compactions, coordinator, samePath, path });
  const cancel = (target?: unknown, senderFrame = mainFrame): Promise<void> => ipcMain.handle.mock.calls[0][1]({ senderFrame }, target);
  const expectUntouched = () => {
    expect(bridge.restart).not.toHaveBeenCalled();
    expect(bridge.stop).not.toHaveBeenCalled();
    expect(worker.stop).not.toHaveBeenCalled();
  };
  return { cancel, worker, bridge, entries, compactions, expectUntouched };
}

it.each(["prompt", "aio", "compact"] as const)("force stops only the selected %s operation", async mode => {
  const { cancel, worker, bridge } = fixture(mode);
  await cancel({ ...owner, ...(mode === "aio" ? { assistantId: "aio" } : {}) });
  expect(worker.stop).toHaveBeenCalledOnce();
  expect(bridge.restart).not.toHaveBeenCalled();
  if (mode !== "compact") expect(bridge.stop).not.toHaveBeenCalled();
});

it.each([
  ["prompt", { runId: undefined }], ["prompt", { runId: "" }], ["prompt", { runId: "old-run" }],
  ["prompt", { runId: "native-run" }], ["prompt", { projectRoot: "" }], ["prompt", { projectRoot: path.resolve("other-project") }],
  ["prompt", { sessionId: "other-session" }], ["prompt", { assistantId: "aio" }], ["aio", {}],
  ["compact", { runId: "old-run" }], ["compact", { assistantId: "aio" }], ["idle", {}],
] as const)("rejects an expired or mismatched %s force stop (%j) without restarting", async (mode, change) => {
  const { cancel, expectUntouched } = fixture(mode);
  await expect(cancel({ ...owner, ...change })).rejects.toThrow();
  expectUntouched();
});

it("rejects subframes before touching the selected operation", async () => {
  const { cancel, expectUntouched } = fixture();
  await expect(cancel(owner, {})).rejects.toThrow(/frame/i);
  expectUntouched();
});

it.each(["prompt", "compact", "queued"] as const)("blocks ownerless recovery during a %s operation", async mode => {
  const { cancel, entries, expectUntouched } = fixture(mode === "queued" ? "idle" : mode);
  if (mode === "queued") entries.push({ id: "queued", projectRoot: root, sessionId: "queued", state: "queued", assistantId: undefined });
  await expect(cancel()).rejects.toThrow();
  expectUntouched();
});

it("allows ownerless initialization recovery only while idle", async () => {
  const { cancel, bridge } = fixture("idle");
  await cancel();
  expect(bridge.restart).toHaveBeenCalledOnce();
  expect(bridge.stop).not.toHaveBeenCalled();
});

it.each(["queued", "compact"] as const)("protects a shared kernel with another %s operation", async mode => {
  const { cancel, entries, compactions, bridge, expectUntouched } = fixture();
  if (mode === "queued") entries.push({ id: "queued", projectRoot: root, sessionId: "queued", state: "queued", assistantId: undefined });
  else compactions.set("other", { worker: bridge, root, sessionId: "other", runId: "other" });
  await expect(cancel(owner)).rejects.toThrow();
  expectUntouched();
});
