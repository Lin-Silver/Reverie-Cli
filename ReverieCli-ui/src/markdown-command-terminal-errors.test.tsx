// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import type { DesktopState } from "./types";
import type { TerminalRecord } from "../electron/session-workspace";

const device = vi.hoisted(() => ({ input: undefined as ((value: string) => void) | undefined }));
vi.mock("@xterm/xterm", () => ({ Terminal: class {
  cols = 80; rows = 24; options = {}; host?: HTMLElement;
  open(host: HTMLElement) { this.host = host; }
  loadAddon() {} focus() {} dispose() {} clear() {}
  write(text: string) { if (this.host) this.host.textContent += text; }
  hasSelection() { return false; } getSelection() { return ""; }
  onData(callback: (text: string) => void) { device.input = callback; return { dispose() { device.input = undefined; } }; }
  onSelectionChange() { return { dispose() {} }; }
  attachCustomKeyEventHandler() {}
} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-search", () => ({ SearchAddon: class { findNext() {} } }));

const owner = { projectRoot: "G:/项目 根目录", sessionId: "reply", assistantId: "aio" as const };
const record: TerminalRecord = { ...owner, id: "selected", cwd: owner.projectRoot, shell: "sh", pid: 22, state: "running", createdAt: "test", logPath: "selected.log" };
const props = { root: owner.projectRoot, sessionId: owner.sessionId, assistantId: owner.assistantId, running: false, state: { workspace: { mode: "reverie" } } as DesktopState, onDraft: vi.fn(), onNavigate: vi.fn() };
const workbench = vi.fn();
const listeners = new Set<(event: Record<string, unknown>) => void>();
function response(operation: string, payload: Record<string, unknown>) {
  if (operation === "terminals") return { terminals: [{ ...record, sessionId: payload.sessionId }] };
  if (operation === "terminal-read") return { text: "saved output", sequence: 3 };
  if (operation === "actions") return { actions: [] };
  if (operation === "runs") return { runs: [] };
  if (operation === "goal") return { goal: null };
  if (operation === "notifications") return { notifications: [], muted: false, supported: false };
  return {};
}
const emit = (event: Record<string, unknown>) => act(() => listeners.forEach(listener => listener(event)));
beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => response(operation, payload));
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench, onEvent: (listener: (event: Record<string, unknown>) => void) => { listeners.add(listener); return () => listeners.delete(listener); } } });
});
afterEach(() => { cleanup(); listeners.clear(); vi.resetAllMocks(); vi.unstubAllGlobals(); });

it("shows the selected terminal's Host log error while ignoring another terminal's error", async () => {
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output"));
  emit({ type: "terminal.error", terminalId: "foreign", error: "foreign disk error" });
  expect(screen.queryByRole("alert")).toBeNull();
  emit({ type: "terminal.error", terminalId: record.id, error: "ENOSPC: 中文 log cannot be saved" });
  expect((await screen.findByRole("alert")).textContent).toBe("ENOSPC: 中文 log cannot be saved");
  expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output");
  await act(async () => device.input?.("echo retained\r"));
  expect(workbench).toHaveBeenCalledWith("terminal-write", { ...owner, id: record.id, data: "echo retained\r" });
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close"].includes(operation))).toEqual([]);
});

it("shows a read failure and retains queued plus later live output without a replay or new terminal", async () => {
  let rejectRead!: (error: Error) => void;
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => operation === "terminal-read" ? new Promise((_resolve, reject) => { rejectRead = reject; }) : response(operation, payload));
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(rejectRead).toBeTypeOf("function"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "queued 中文 output\r\n" });
  await act(async () => rejectRead(new Error("EACCES: saved terminal log unavailable")));
  expect((await screen.findByRole("alert")).textContent).toBe("EACCES: saved terminal log unavailable");
  await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("queued 中文 output\r\n"));
  emit({ type: "terminal.data", terminalId: "foreign", sequence: 5, data: "foreign output" });
  emit({ type: "terminal.data", terminalId: record.id, sequence: 5, data: "later live output" });
  expect(document.querySelector(".terminal-host")?.textContent).toBe("queued 中文 output\r\nlater live output");
  await act(async () => device.input?.("echo still manual\r"));
  expect(workbench).toHaveBeenCalledWith("terminal-write", { ...owner, id: record.id, data: "echo still manual\r" });
  expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-read")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close"].includes(operation))).toEqual([]);
});

it("does not deliver a disposed log error or queued output into the next conversation", async () => {
  let rejectRead!: (error: Error) => void;
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => operation === "terminal-read" && payload.sessionId === owner.sessionId ? new Promise((_resolve, reject) => { rejectRead = reject; }) : response(operation, payload));
  const view = render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(rejectRead).toBeTypeOf("function"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "old queued output" });
  view.rerender(<SessionWorkbench {...props} sessionId="next" />);
  await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output"));
  await act(async () => rejectRead(new Error("old log error")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output");
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close"].includes(operation))).toEqual([]);
});

it("keeps the successful read sequence boundary and appends each later event once", async () => {
  let resolveRead!: (value: unknown) => void;
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => operation === "terminal-read" ? new Promise(resolve => { resolveRead = resolve; }) : response(operation, payload));
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(resolveRead).toBeTypeOf("function"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 3, data: "already in saved log" });
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "queued after snapshot" });
  await act(async () => resolveRead({ text: "saved through 3|", sequence: 3 }));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 5, data: "|live 5" });
  expect(document.querySelector(".terminal-host")?.textContent).toBe("saved through 3|queued after snapshot|live 5");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-read")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close", "terminal-write"].includes(operation))).toEqual([]);
});

it("places an exit received during the first read after the saved log and each newer queued output", async () => {
  let resolveRead!: (value: unknown) => void;
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => operation === "terminal-read" ? new Promise(resolve => { resolveRead = resolve; }) : response(operation, payload));
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(resolveRead).toBeTypeOf("function"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 3, data: "already saved" });
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "new 中文 output|" });
  emit({ type: "terminal.exit", terminalId: "foreign", record: { ...record, id: "foreign", state: "exited", exitCode: 99 } });
  emit({ type: "terminal.exit", terminalId: record.id, record: { ...record, state: "exited", exitCode: 7 } });
  await act(async () => resolveRead({ text: "saved through 3|", sequence: 3 }));
  expect(document.querySelector(".terminal-host")?.textContent).toBe("saved through 3|new 中文 output|\r\n[退出码: 7]\r\n");
  expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-read")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close", "terminal-write"].includes(operation))).toEqual([]);
});

it("retains output before its exit when the first read fails without replaying a command", async () => {
  let rejectRead!: (error: Error) => void;
  workbench.mockImplementation(async (operation: string, payload: Record<string, unknown>) => operation === "terminal-read" ? new Promise((_resolve, reject) => { rejectRead = reject; }) : response(operation, payload));
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(rejectRead).toBeTypeOf("function"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "output before exit|" });
  emit({ type: "terminal.exit", terminalId: record.id, record: { ...record, state: "exited", exitCode: 7 } });
  await act(async () => rejectRead(new Error("EACCES: snapshot unavailable")));
  expect((await screen.findByRole("alert")).textContent).toBe("EACCES: snapshot unavailable");
  expect(document.querySelector(".terminal-host")?.textContent).toBe("output before exit|\r\n[退出码: 7]\r\n");
  expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-read")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close", "terminal-write"].includes(operation))).toEqual([]);
});

it("appends a later live exit once after initialization without another log read", async () => {
  render(<SessionWorkbench {...props} />);
  await waitFor(() => expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output"));
  emit({ type: "terminal.data", terminalId: record.id, sequence: 4, data: "|live output" });
  emit({ type: "terminal.exit", terminalId: record.id, record: { ...record, state: "exited", exitCode: 7 } });
  expect(document.querySelector(".terminal-host")?.textContent).toBe("saved output|live output\r\n[退出码: 7]\r\n");
  expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-read")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close", "terminal-write"].includes(operation))).toEqual([]);
});
