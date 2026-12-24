import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import { expect, it, vi } from "vitest";
import { samePath } from "./workspace-lifecycle";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf('  if (["runPrompt", "resumePrompt", "callViewTool"].includes(action)) {');
const end = source.indexOf('  if (action === "resolveApproval" || action === "resolveUserInput") {', start);
if (start < 0 || end < 0) throw Error("View execution host routing could not be located.");
const body = stripTypeScriptTypes(`async function route(action: string, payload: JsonRecord) {${source.slice(start, end)}}`);
const factory = new Function("deps", `const {bridge,path,attachmentRoot,samePath,isDeepStrictEqual,journal,coordinator,loadGoal,goalInstructions,executors,stopBeforeStart,compactions,approvalOwners,questionOwners,mainWindow,publishNotification,desktopBrowser,viewInstances,assertCoreResponse,workingSnapshot,log}=deps;${body};return route;`);

it.each(["before-start", "approval.request", "tool.started"])("stops a live view callback by native identity during %s", async phase => {
  const root = path.resolve("view-control-project");
  const owner = { projectRoot: root, sessionId: "view-session" };
  const sent: Record<string, unknown>[] = [];
  let finish!: (value: Record<string, unknown>) => void;
  let started!: () => void;
  const ready = new Promise<void>(resolve => { started = resolve; });
  let emitStart!: () => void;
  const bridge = {
    getProjectRoot: () => root, getPid: () => 23, hasActivePrompt: () => true,
    request: vi.fn(async (action: string, payload: Record<string, unknown>, emit?: (event: unknown) => void) => {
      if (action === "callViewTool") {
        emitStart = () => emit!({ type: "prompt.event", event: { type: "run.started", run_id: "native-view-run" } });
        if (phase === "before-start") {
          started();
          return new Promise<Record<string, unknown>>(resolve => { finish = resolve; });
        }
        emitStart();
        emit!({ type: "prompt.event", event: { type: phase, run_id: "native-view-run", approval_id: "view-approval", tool: "file_ops" } });
        started();
        return new Promise<Record<string, unknown>>(resolve => { finish = resolve; });
      }
      if (action === "stopPrompt") {
        if (payload.runId !== "native-view-run") throw Error("Selected run does not match the active native view callback.");
        finish({ type: "view.tool_result", status: "cancelled", error: "View callback stopped" });
        return { type: "run.control", state: "stopping", run_id: "native-view-run" };
      }
      throw Error("Unexpected action " + action);
    }),
  };
  const executors = new Map();
  let lease: { id: string } | undefined;
  const coordinator = {
    acquire: async () => { lease = { id: "lease" }; return { ...lease, gitCheckout: false, readOnly: true }; },
    find: () => lease, cancelQueued: () => false, pid() {}, release: vi.fn(() => { lease = undefined; }),
  };
  const journal = { start: async () => ({ id: "host-view-run" }), update: async () => {}, event() {}, finish: vi.fn(async () => {}) };
  const route = factory({ bridge, path, attachmentRoot: path.resolve, samePath, isDeepStrictEqual,
    journal, coordinator, executors, stopBeforeStart: new Set(), compactions: new Map(), approvalOwners: new Map(), questionOwners: new Map(),
    loadGoal: async () => null, goalInstructions: () => "", workingSnapshot: async () => {},
    mainWindow: { webContents: { send: (_channel: string, message: Record<string, unknown>) => sent.push(message) } },
    publishNotification: async () => {}, desktopBrowser: null, viewInstances: { require() {} },
    assertCoreResponse: (_action: string, value: unknown) => value, log() {},
  }) as (action: string, payload: Record<string, unknown>) => Promise<Record<string, unknown>>;
  const running = route("callViewTool", { ...owner, viewId: "view", revision: 1, interactionId: "lease-view", callId: "once", toolName: "file_ops", arguments: {} });
  await ready;
  try {
    const event = sent.find(message => (message.event as Record<string, unknown>)?.type === "view.run")!.event as Record<string, unknown>;
    expect(event.run_id).toBe("host-view-run");
    await expect(route("stopPrompt", { ...owner, runId: event.run_id })).resolves.toMatchObject({ state: "stopping" });
    if (phase === "before-start") {
      expect(bridge.request.mock.calls.some(([action]) => action === "stopPrompt")).toBe(false);
      emitStart();
    }
    expect(bridge.request).toHaveBeenCalledWith("stopPrompt", { ...owner, runId: "native-view-run" });
  } finally {
    finish({ type: "view.tool_result", status: "cancelled", error: "View callback stopped" });
    await running;
  }
  expect(executors.size).toBe(0);
  expect(coordinator.release).toHaveBeenCalledExactlyOnceWith("lease");
  expect(journal.finish).toHaveBeenLastCalledWith("host-view-run", expect.objectContaining({ completion_state: "cancelled" }), "cancelled");
});
