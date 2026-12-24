// @vitest-environment jsdom
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import type { DesktopState } from "./types";

const owner = { projectRoot: "G:/项目 根目录", sessionId: "paste-protocol" };
const clipboard = "first 中文\r\nsecond 😀\n0~";
const workbench = vi.fn();
let terminal: Terminal;
let handleKey: (event: KeyboardEvent) => boolean;

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("matchMedia", () => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} }));
  const open = Terminal.prototype.open;
  vi.spyOn(Terminal.prototype, "open").mockImplementation(function (this: Terminal, host) { terminal = this; open.call(this, host); });
  const attach = Terminal.prototype.attachCustomKeyEventHandler;
  vi.spyOn(Terminal.prototype, "attachCustomKeyEventHandler").mockImplementation(function (this: Terminal, handler) { handleKey = handler; attach.call(this, handler); });
  workbench.mockImplementation(async (operation: string) => {
    if (operation === "terminals") return { terminals: [{ ...owner, id: "terminal", cwd: owner.projectRoot, shell: "sh", pid: 11, state: "running", createdAt: "test", logPath: "test.log" }] };
    if (operation === "terminal-read") return { text: "READY", sequence: 1 };
    if (operation === "actions") return { actions: [] };
    if (operation === "runs") return { runs: [] };
    if (operation === "goal") return { goal: null };
    if (operation === "notifications") return { notifications: [], muted: false, supported: false };
    return {};
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench, onEvent: () => () => {} } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText: async () => clipboard } });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); workbench.mockReset(); });

it.each([
  [true, "\x1b[200~first 中文\rsecond 😀\r0~\x1b[201~"],
  [false, "first 中文\rsecond 😀\r0~"],
])("routes the paste shortcut through real xterm with bracketed mode %s", async (bracketed, expected) => {
  render(<SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} running={false} state={{ workspace: { mode: "reverie" } } as DesktopState} onDraft={() => {}} onNavigate={() => {}} />);
  await waitFor(() => expect(handleKey).toBeTypeOf("function"));
  await act(async () => { await new Promise<void>(resolve => terminal.write(bracketed ? "\x1b[?2004h" : "\x1b[?2004l", resolve)); });
  await act(async () => { expect(handleKey(new KeyboardEvent("keydown", { ctrlKey: true, shiftKey: true, code: "KeyV" }))).toBe(false); });
  await waitFor(() => expect(workbench.mock.calls.filter(([operation]) => operation === "terminal-write")).toEqual([
    ["terminal-write", { ...owner, id: "terminal", data: expected }],
  ]));
  expect(workbench.mock.calls.some(([operation]) => ["terminal-run-block", "terminal-create", "terminal-close"].includes(operation))).toBe(false);
});
