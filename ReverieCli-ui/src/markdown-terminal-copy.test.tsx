// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import type { MarkdownCommandOwner } from "./markdown-command";
import type { DesktopState } from "./types";
import type { TerminalRecord } from "../electron/session-workspace";

const device = vi.hoisted(() => ({ key: undefined as ((event: KeyboardEvent) => boolean) | undefined, select: undefined as (() => void) | undefined, selected: true }));
const selection = "printf '%s' '中文 \\ path'\r\nsecond line\n";
vi.mock("@xterm/xterm", () => ({ Terminal: class {
  cols = 80; rows = 24; options = {}; host?: HTMLElement;
  open(host: HTMLElement) { this.host = host; }
  loadAddon() {} focus() {} dispose() { if (this.host) this.host.textContent = ""; } clear() {}
  write(text: string) { if (this.host) this.host.textContent += text; }
  hasSelection() { return device.selected; } getSelection() { return selection; }
  onSelectionChange(callback: () => void) { device.select = callback; return { dispose() { if (device.select === callback) device.select = undefined; } }; }
  onData() { return { dispose() {} }; }
  attachCustomKeyEventHandler(callback: (event: KeyboardEvent) => boolean) { device.key = callback; }
} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-search", () => ({ SearchAddon: class { findNext() {} } }));

const workbench = vi.fn();
const writeText = vi.fn();
const listeners = new Set<(event: Record<string, unknown>) => void>();
const state = { workspace: { mode: "reverie" } } as DesktopState;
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
const mutations = () => workbench.mock.calls.filter(([operation]) => ["terminal-write", "terminal-run-block", "terminal-create", "terminal-close", "action-run"].includes(operation));
const copy = () => device.key?.(new KeyboardEvent("keydown", { ctrlKey: true, shiftKey: true, code: "KeyC" }));
async function loaded(id = "second") { await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe(`saved ${id} output`)); }
beforeEach(() => {
  device.selected = true;
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload));
  writeText.mockResolvedValue(undefined);
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench, onEvent: (callback: (event: Record<string, unknown>) => void) => { listeners.add(callback); return () => listeners.delete(callback); } } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
});
afterEach(() => { cleanup(); listeners.clear(); device.key = undefined; device.select = undefined; vi.resetAllMocks(); vi.unstubAllGlobals(); });

describe.each([
  { projectRoot: "G:/项目 根目录", sessionId: "ordinary" },
  { projectRoot: "G:/项目 根目录", sessionId: "aio", assistantId: "aio" },
] satisfies MarkdownCommandOwner[])("terminal keyboard copy lifetime for $sessionId", owner => {
  it("copies exact selected output once and never submits a command", async () => {
    render(pane(owner)); await loaded();
    expect(writeText).not.toHaveBeenCalled();
    await act(async () => { expect(copy()).toBe(false); });
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(screen.getByText("已复制")).toBeTruthy();
    expect(mutations()).toEqual([]);
  });
  it("shows a current copy failure without an unhandled rejection or retry", async () => {
    writeText.mockRejectedValueOnce(new Error("current clipboard denied"));
    render(pane(owner)); await loaded();
    await act(async () => { copy(); });
    expect((await screen.findByRole("alert")).textContent).toBe("current clipboard denied");
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("ignores a delayed success after selecting another terminal", async () => {
    let finish!: () => void;
    writeText.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    render(pane(owner)); await loaded(); copy();
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ })); await loaded("first");
    await act(async () => finish());
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(mutations()).toEqual([]);
  });
  it("ignores a delayed success after leaving the terminal tab and returning", async () => {
    let finish!: () => void;
    writeText.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    render(pane(owner)); await loaded(); copy();
    fireEvent.click(screen.getByRole("button", { name: "目标与计划" }));
    await act(async () => finish());
    expect(screen.queryByText("已复制")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "用户终端" })); await loaded();
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("does not label another conversation as copied after an old success", async () => {
    let finish!: () => void;
    writeText.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    const view = render(pane(owner)); await loaded(); copy();
    view.rerender(pane({ ...owner, sessionId: owner.sessionId + "-next" })); await loaded();
    await act(async () => finish());
    expect(screen.queryByText("已复制")).toBeNull();
    expect(mutations()).toEqual([]);
  });
  it("consumes an old clipboard rejection without attaching it to a new terminal", async () => {
    let fail!: (reason: Error) => void;
    writeText.mockImplementationOnce(() => new Promise<void>((_resolve, reject) => { fail = reject; }));
    render(pane(owner)); await loaded(); copy();
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ })); await loaded("first");
    await act(async () => fail(new Error("previous terminal denied")));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("consumes a pending copy rejection after the workbench unmounts", async () => {
    let fail!: (reason: Error) => void;
    writeText.mockImplementationOnce(() => new Promise<void>((_resolve, reject) => { fail = reject; }));
    const view = render(pane(owner)); await loaded(); copy(); view.unmount();
    await act(async () => fail(new Error("disposed clipboard denied")));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("still copies an exited terminal output without starting or writing a process", async () => {
    workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload, "exited"));
    render(pane(owner)); await loaded();
    await act(async () => { expect(copy()).toBe(false); });
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(screen.getByText("已复制")).toBeTruthy();
    expect(mutations()).toEqual([]);
  });
});

describe.each([
  { projectRoot: "G:/项目 根目录", sessionId: "ordinary" },
  { projectRoot: "G:/项目 根目录", sessionId: "aio", assistantId: "aio" },
] satisfies MarkdownCommandOwner[])("terminal toolbar copy lifetime for $sessionId", owner => {
  const clickCopy = () => fireEvent.click(screen.getByRole("button", { name: "复制选中" }));
  async function selectedToolbar() {
    await loaded();
    // Original control needs an incidental render before it sees the terminal ref.
    // Keep that path explicit so async regression cases reach the old callback.
    fireEvent.change(screen.getByRole("textbox", { name: "终端搜索" }), { target: { value: "selection" } });
  }
  it("copies selected text exactly once with no command mutation", async () => {
    render(pane(owner)); await selectedToolbar();
    await act(async () => { clickCopy(); });
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(screen.getByText("已复制")).toBeTruthy();
    expect(mutations()).toEqual([]);
  });
  it("reports a current clipboard failure and does not retry", async () => {
    writeText.mockRejectedValueOnce(new Error("toolbar clipboard denied"));
    render(pane(owner)); await selectedToolbar();
    await act(async () => { clickCopy(); });
    expect((await screen.findByRole("alert")).textContent).toBe("toolbar clipboard denied");
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("does not put a delayed success into a newly selected terminal", async () => {
    let finish!: () => void;
    writeText.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    render(pane(owner)); await selectedToolbar(); clickCopy();
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ })); await loaded("first");
    await act(async () => finish());
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(mutations()).toEqual([]);
  });
  it("does not report an old failure in another conversation", async () => {
    let fail!: (reason: Error) => void;
    writeText.mockImplementationOnce(() => new Promise<void>((_resolve, reject) => { fail = reject; }));
    const view = render(pane(owner)); await selectedToolbar(); clickCopy();
    view.rerender(pane({ ...owner, sessionId: owner.sessionId + "-next" })); await loaded();
    await act(async () => fail(new Error("old toolbar clipboard denied")));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("discards a late success after leaving the terminal tab", async () => {
    let finish!: () => void;
    writeText.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    render(pane(owner)); await selectedToolbar(); clickCopy();
    fireEvent.click(screen.getByRole("button", { name: "目标与计划" }));
    await act(async () => finish());
    expect(screen.queryByText("已复制")).toBeNull();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(mutations()).toEqual([]);
  });
  it("copies saved output from an exited terminal without starting a process", async () => {
    workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload, "exited"));
    render(pane(owner)); await selectedToolbar();
    await act(async () => { clickCopy(); });
    expect(writeText.mock.calls).toEqual([[selection]]);
    expect(screen.getByText("已复制")).toBeTruthy();
    expect(mutations()).toEqual([]);
  });
  it("enables and disables the toolbar directly from terminal selection events", async () => {
    device.selected = false;
    render(pane(owner)); await loaded();
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => { device.selected = true; device.select?.(); });
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(false);
    await act(async () => { device.selected = false; device.select?.(); });
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(true);
    expect(writeText).not.toHaveBeenCalled();
    expect(mutations()).toEqual([]);
  });
  it("resets selection readiness and removes the old selection subscription on terminal switch", async () => {
    device.selected = false;
    render(pane(owner)); await loaded();
    await act(async () => { device.selected = true; device.select?.(); });
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(false);
    const oldSelection = device.select;
    device.selected = false;
    fireEvent.click(screen.getByRole("button", { name: /sh · 11/ })); await loaded("first");
    expect(device.select).not.toBe(oldSelection);
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => { device.selected = true; device.select?.(); });
    expect((screen.getByRole("button", { name: "复制选中" }) as HTMLButtonElement).disabled).toBe(false);
    expect(mutations()).toEqual([]);
  });
});
