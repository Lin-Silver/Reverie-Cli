// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import type { MarkdownCommandOwner } from "./markdown-command";
import type { DesktopState } from "./types";
import type { TerminalRecord } from "../electron/session-workspace";

const device = vi.hoisted(() => ({ key: undefined as ((event: KeyboardEvent) => boolean) | undefined }));
vi.mock("@xterm/xterm", () => ({ Terminal: class {
  cols = 80; rows = 24; options = {}; host?: HTMLElement; input?: (data: string) => void;
  open(host: HTMLElement) { this.host = host; }
  loadAddon() {} focus() {} dispose() { if (this.host) this.host.textContent = ""; } clear() {}
  write(text: string) { if (this.host) this.host.textContent += text; }
  hasSelection() { return false; } getSelection() { return ""; }
  onData(callback: (data: string) => void) { this.input = callback; return { dispose() {} }; }
  paste(text: string) { this.input?.(text.replace(/\r?\n/g, "\r")); }
  onSelectionChange() { return { dispose() {} }; }
  attachCustomKeyEventHandler(callback: (event: KeyboardEvent) => boolean) { device.key = callback; }
} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-search", () => ({ SearchAddon: class { findNext() {} } }));

const workbench = vi.fn();
const readText = vi.fn();
const listeners = new Set<(event: Record<string, unknown>) => void>();
const state = { workspace: { mode: "reverie" } } as DesktopState;
const pasted = "printf '%s' '中文 \\ path'\r\n";
function record(owner: MarkdownCommandOwner, id: string, terminalState: TerminalRecord["state"] = "running"): TerminalRecord {
  return { ...owner, id, cwd: owner.projectRoot, shell: "sh", pid: id === "first" ? 11 : 22, state: terminalState, createdAt: "test", logPath: id + ".log" };
}
function response(operation: string, payload: Record<string, unknown>, terminalState: TerminalRecord["state"] = "running") {
  if (operation === "terminals") return { terminals: [record(payload as unknown as MarkdownCommandOwner, "first"), record(payload as unknown as MarkdownCommandOwner, "second", terminalState)] };
  if (operation === "terminal-read") return { text: `saved ${payload.id} output`, sequence: 3 };
  if (operation === "actions") return { actions: [] };
  if (operation === "runs") return { runs: [] };
  if (operation === "goal") return { goal: null };
  if (operation === "notifications") return { notifications: [], muted: false, supported: false };
  return {};
}
const pane = (owner: MarkdownCommandOwner) => <SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} running={false} state={state} onDraft={() => {}} onNavigate={() => {}} />;
const writes = () => workbench.mock.calls.filter(([operation]) => operation === "terminal-write");
const paste = () => device.key?.(new KeyboardEvent("keydown", { ctrlKey: true, shiftKey: true, code: "KeyV" }));
async function loaded() { await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved second output")); }
beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload));
  readText.mockResolvedValue(pasted);
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench, onEvent: (callback: (event: Record<string, unknown>) => void) => { listeners.add(callback); return () => listeners.delete(callback); } } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
});
afterEach(() => { cleanup(); listeners.clear(); device.key = undefined; vi.resetAllMocks(); vi.unstubAllGlobals(); });

describe.each([
  { projectRoot: "G:/项目 根目录", sessionId: "ordinary" },
  { projectRoot: "G:/项目 根目录", sessionId: "aio", assistantId: "aio" },
] satisfies MarkdownCommandOwner[])("terminal paste lifetime for $sessionId", owner => {
  it("does not write a delayed clipboard result after selecting another terminal", async () => {
    let finish!: (value: string) => void;
    readText.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    render(pane(owner)); await loaded();
    expect(paste()).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ }));
    await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved first output"));
    await act(async () => finish(pasted));
    expect(writes()).toEqual([]);
    expect(document.querySelector(".terminal-host")?.textContent).toBe("saved first output");
    expect(readText).toHaveBeenCalledTimes(1);
  });
  it("cancels pending paste on leaving the terminal tab and does not replay it on return", async () => {
    let finish!: (value: string) => void;
    readText.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    render(pane(owner)); await loaded(); paste();
    fireEvent.click(screen.getByRole("button", { name: "目标与计划" }));
    await act(async () => finish(pasted));
    fireEvent.click(screen.getByRole("button", { name: "用户终端" })); await loaded();
    expect(writes()).toEqual([]);
    expect(readText).toHaveBeenCalledTimes(1);
  });
  it("does not surface an old clipboard rejection in the newly selected terminal", async () => {
    let fail!: (reason: Error) => void;
    readText.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
    render(pane(owner)); await loaded(); paste();
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ }));
    await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved first output"));
    await act(async () => fail(new Error("old clipboard denied")));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writes()).toEqual([]);
  });
  it("does not surface a disposed clipboard failure in a different conversation", async () => {
    let fail!: (reason: Error) => void;
    readText.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
    const view = render(pane(owner)); await loaded(); paste();
    view.rerender(pane({ ...owner, sessionId: owner.sessionId + "-next" })); await loaded();
    await act(async () => fail(new Error("previous conversation denied")));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writes()).toEqual([]);
  });
  it("keeps an exited terminal read-only even when the clipboard is available", async () => {
    workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload, "exited"));
    render(pane(owner)); await loaded();
    await act(async () => { expect(paste()).toBe(false); });
    expect(writes()).toEqual([]);
    expect(screen.queryByRole("alert")).toBeNull();
  });
  it("preserves content through terminal newline normalization and one manual write while the same terminal is still active", async () => {
    let finish!: (value: string) => void;
    readText.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    render(pane(owner)); await loaded(); paste();
    await act(async () => finish(pasted));
    expect(writes()).toEqual([["terminal-write", { ...owner, id: "second", data: "printf '%s' '中文 \\ path'\r" }]]);
    expect(readText).toHaveBeenCalledTimes(1);
    expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close"].includes(operation))).toEqual([]);
  });
  it("keeps a current clipboard failure visible without a write or retry", async () => {
    readText.mockRejectedValueOnce(new Error("current clipboard denied"));
    render(pane(owner)); await loaded();
    await act(async () => { paste(); });
    expect((await screen.findByRole("alert")).textContent).toBe("current clipboard denied");
    expect(readText).toHaveBeenCalledTimes(1);
    expect(writes()).toEqual([]);
  });
});
