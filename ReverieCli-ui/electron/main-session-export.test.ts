import { readFileSync } from "node:fs";
import * as fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { stripTypeScriptTypes } from "node:module";
import { describe, expect, it, vi } from "vitest";
import { saveSessionExport, type SessionExportRequest } from "./session-export";
import { samePath } from "./workspace-lifecycle";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const rootStart = source.indexOf("function attachmentRoot(");
const rootEnd = source.indexOf("\nfunction attachmentDetails", rootStart);
const start = source.indexOf('ipcMain.handle("desktop:export-session"');
const end = source.indexOf('ipcMain.handle("desktop:select-attachment"', start);
if ([rootStart, rootEnd, start, end].some(index => index < 0)) throw new Error("Native export route could not be located.");
const factory = new Function("deps", `const { ipcMain, bridge, mainWindow, knownWorkspaceRoots, path, samePath, saveSessionExport, readDesktopSettings, normalizeUiPreferences, localizedUiText, dialog, executeCoreRequest } = deps; ${stripTypeScriptTypes(source.slice(rootStart, rootEnd) + source.slice(start, end))}`);

function harness() {
  const projectRoot = path.resolve("export-owner");
  const knownRoot = path.resolve("other-known-workspace");
  let handler: (_event: unknown, request: unknown) => Promise<unknown>;
  const dialog = { showOpenDialog: vi.fn(async (..._args: unknown[]) => ({ canceled: true, filePaths: [] as string[] })) };
  const executeCoreRequest = vi.fn(async (..._args: unknown[]) => ({ type: "session.exported", filename: "session.md", content: "完整历史 😀", companions: [], message_count: 501, revision: 9 }));
  const parent = {};
  factory({ ipcMain: { handle: (channel: string, callback: typeof handler) => { expect(channel).toBe("desktop:export-session"); handler = callback; } },
    bridge: { getProjectRoot: () => projectRoot }, mainWindow: parent, knownWorkspaceRoots: new Set([knownRoot.toLowerCase()]),
    path, samePath, saveSessionExport, readDesktopSettings: async () => ({ ui: { language: "zh-CN" } }), normalizeUiPreferences: (ui: unknown) => ui,
    localizedUiText: (_language: string, zh: string) => zh, dialog, executeCoreRequest });
  return { projectRoot, knownRoot, parent, dialog, executeCoreRequest, invoke: (request: unknown) => handler({}, request) };
}

describe("native session export IPC boundary", () => {
  it.each([undefined, {}, { sessionId: "one", format: "json" }, { projectRoot: "", sessionId: "one", format: "json" }])("rejects a missing explicit owner before opening a dialog: %j", async request => {
    const h = harness();
    await expect(h.invoke(request)).rejects.toThrow();
    expect(h.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(h.executeCoreRequest).not.toHaveBeenCalled();
  });

  it("rejects an unknown workspace before opening a dialog", async () => {
    const h = harness();
    await expect(h.invoke({ projectRoot: path.resolve("unknown-project"), sessionId: "one", format: "json" })).rejects.toThrow(/workspace/i);
    expect(h.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(h.executeCoreRequest).not.toHaveBeenCalled();
  });

  it("cancels the owned native directory dialog without requesting an export", async () => {
    const h = harness();
    await expect(h.invoke({ projectRoot: h.projectRoot, sessionId: "one", format: "json" })).resolves.toBeNull();
    expect(h.dialog.showOpenDialog).toHaveBeenCalledExactlyOnceWith(h.parent, expect.objectContaining({ defaultPath: h.projectRoot, properties: ["openDirectory", "createDirectory"] }));
    expect(h.executeCoreRequest).not.toHaveBeenCalled();
  });

  it("saves for the explicit known AiO owner even if the caller changes during selection", async () => {
    const h = harness();
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "export-ipc-"));
    const request: SessionExportRequest = { projectRoot: h.knownRoot, sessionId: "aio-mainline", assistantId: "aio", format: "markdown" };
    const owner = { ...request };
    h.dialog.showOpenDialog.mockImplementationOnce(async () => { request.sessionId = "another"; request.projectRoot = h.projectRoot; delete request.assistantId; return { canceled: false, filePaths: [destination] }; });
    const result = await h.invoke(request) as { directory: string; files: string[] };
    expect(h.executeCoreRequest).toHaveBeenCalledExactlyOnceWith("exportSession", owner);
    expect(await fs.readFile(path.join(result.directory, result.files[0]), "utf8")).toBe("完整历史 😀");
  });

  it("preload forwards the complete request and native result unchanged", async () => {
    const preload = readFileSync(new URL("./preload.ts", import.meta.url), "utf8");
    const property = preload.match(/^  exportSession:.*$/m)?.[0];
    if (!property) throw new Error("Preload export route is missing.");
    const result = { directory: "destination", files: ["one.md"], messageCount: 5, revision: 4 };
    const ipcRenderer = { invoke: vi.fn(async () => result) };
    const api = new Function("ipcRenderer", `return ${stripTypeScriptTypes(`({${property}})`)};`)(ipcRenderer);
    const request = { projectRoot: "explicit", sessionId: "aio-mainline", assistantId: "aio", format: "markdown" };
    expect(await api.exportSession(request)).toBe(result);
    expect(ipcRenderer.invoke).toHaveBeenCalledExactlyOnceWith("desktop:export-session", request);
  });
});
