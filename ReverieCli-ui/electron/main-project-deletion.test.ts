import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import { describe, expect, it, vi } from "vitest";
import { assertCoreAction, assertCoreResponse, normalizeCorePayload } from "./core-actions";
import { samePath } from "./workspace-lifecycle";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");

function section(from: string, until: string) {
  const start = source.indexOf(from);
  const end = source.indexOf(until, start + from.length);
  if (start < 0 || end < 0) throw new Error("Project deletion boundary moved.");
  return source.slice(start, end);
}

const stopReason = source.match(/^const PROJECT_DELETION_UNAVAILABLE = .*;$/m)?.[0] ?? "";
const routes = [
  stopReason,
  section('ipcMain.handle("core:request"', '\nipcMain.handle("desktop:browser-panel"'),
  section("async function executeCoreRequest(", '\nipcMain.handle("core:cancel"'),
  section('ipcMain.handle("desktop:delete-workspace"', '\nipcMain.handle("desktop:export-session"'),
].join("\n");
const install = new Function("deps", "const { ipcMain, mainWindow, bridge, path, samePath, coordinator, terminals, readDesktopSettings, normalizeUiPreferences, isWorkspaceDirectory, dialog, existsSync, attachmentDirectory, rm, mutateDesktopSettings, forgetProject, rememberProject, uiPreferencesPayload, assertCoreAction, assertCoreResponse, normalizeCorePayload, viewInstances, viewHost } = deps;\n" + stripTypeScriptTypes(routes));

function harness(reply: unknown, targetExists = true) {
  const current = path.resolve("project-deletion-current-fixture");
  const target = path.resolve("project-deletion-recent-fixture");
  const settings = { projectRoot: current, ui: { recentProjects: [current, target] } };
  const mainWindow = { webContents: { mainFrame: {} } };
  type Handler = (event: unknown, ...args: unknown[]) => Promise<unknown>;
  const handlers = new Map<string, Handler>();
  const readDesktopSettings = vi.fn(async () => settings);
  const mutateDesktopSettings = vi.fn(async (mutate: (value: typeof settings) => typeof settings) => mutate(settings));
  const rm = vi.fn(async () => undefined);
  const bridge = { getProjectRoot: () => current, request: vi.fn(async () => reply), setProjectRoot: vi.fn() };
  const dialog = { showOpenDialog: vi.fn(async () => ({ canceled: false, filePaths: [current] })) };
  const viewInstances = { clear: vi.fn() };
  const viewHost = { releaseAll: vi.fn() };
  const existsSync = vi.fn(() => targetExists);
  install({
    ipcMain: { handle: (channel: string, callback: Handler) => handlers.set(channel, callback) },
    mainWindow, bridge, path, samePath,
    coordinator: { list: () => [] }, terminals: { active: () => [] },
    readDesktopSettings, normalizeUiPreferences: (value: unknown) => value, isWorkspaceDirectory: () => true,
    dialog, existsSync, attachmentDirectory: (root: string) => path.join(root, ".reverie", "attachments"),
    rm, mutateDesktopSettings, forgetProject: (value: unknown) => value, rememberProject: (value: unknown) => value,
    uiPreferencesPayload: (value: unknown) => value,
    assertCoreAction, assertCoreResponse, normalizeCorePayload, viewInstances, viewHost,
  });
  const event = { sender: mainWindow.webContents, senderFrame: mainWindow.webContents.mainFrame };
  return {
    bridge, dialog, existsSync, rm, mutateDesktopSettings, readDesktopSettings, viewInstances, viewHost,
    desktop(root = target) { return handlers.get("desktop:delete-workspace")!(event, root); },
    core() { return handlers.get("core:request")!(event, "deleteProjectData", { projectRoot: target, confirmed: true }); },
  };
}

describe("project deletion stays unavailable until native commit exists", () => {
  it.each([
    ["untyped response", {}],
    ["read-only preview", { type: "project.deletion-preview", read_only: true, deleted_sessions: 0 }],
    ["older success with a different owner", { type: "project.deleted", ok: true, project_root: "foreign-fixture", deleted_sessions: 1 }],
    ["claimed committed response", { type: "project.deleted", status: "committed", project_root: path.resolve("project-deletion-recent-fixture"), deleted_sessions: 1 }],
  ] as const)("rejects both IPC routes before reading a %s", async (_case, reply) => {
    const app = harness(reply);
    await expect(app.desktop()).rejects.toThrow(/project data deletion is unavailable/i);
    await expect(app.core()).rejects.toThrow(/project data deletion is unavailable/i);
    expect(app.bridge.request).not.toHaveBeenCalled();
    expect(app.rm).not.toHaveBeenCalled();
    expect(app.readDesktopSettings).not.toHaveBeenCalled();
    expect(app.mutateDesktopSettings).not.toHaveBeenCalled();
    expect(app.bridge.setProjectRoot).not.toHaveBeenCalled();
    expect(app.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(app.viewInstances.clear).not.toHaveBeenCalled();
    expect(app.viewHost.releaseAll).not.toHaveBeenCalled();
  });

  it("does not forget missing projects or switch away from the current project", async () => {
    const app = harness({}, false);
    await expect(app.desktop(path.resolve("project-deletion-current-fixture"))).rejects.toThrow(/project data deletion is unavailable/i);
    expect(app.existsSync).not.toHaveBeenCalled();
    expect(app.bridge.request).not.toHaveBeenCalled();
    expect(app.rm).not.toHaveBeenCalled();
    expect(app.mutateDesktopSettings).not.toHaveBeenCalled();
    expect(app.bridge.setProjectRoot).not.toHaveBeenCalled();
    expect(app.dialog.showOpenDialog).not.toHaveBeenCalled();
  });
});
