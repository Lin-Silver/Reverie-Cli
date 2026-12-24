// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import { I18nProvider } from "./i18n";
import type { DesktopState } from "./types";
import type { TerminalRecord } from "../electron/session-workspace";
import type { MarkdownCommandOwner } from "./markdown-command";

const searchCalls = vi.hoisted(() => vi.fn());
vi.mock("@xterm/xterm", () => ({ Terminal: class {
  cols = 80; rows = 24; options = {}; host?: HTMLElement;
  open(host: HTMLElement) { this.host = host; }
  loadAddon() {} focus() {} clear() {}
  write(text: string) { if (this.host) this.host.textContent += text; }
  dispose() { if (this.host) this.host.textContent = ""; }
  hasSelection() { return false; }
  onData() { return { dispose() {} }; }
  onSelectionChange() { return { dispose() {} }; }
  attachCustomKeyEventHandler() {}
} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-search", () => ({ SearchAddon: class { findNext(value: string) { searchCalls(value); } } }));
vi.mock("./WorkspaceManager", () => ({ WorkspaceManager: () => null }));

const bridge = vi.fn();
const state = { workspace: { mode: "reverie" } } as DesktopState;
const ownerA = { projectRoot: "C:/synthetic/project-a", sessionId: "synthetic-a" };
const pane = (owner: MarkdownCommandOwner) => <I18nProvider language="en-US">
  <SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} state={state} running={false} onDraft={() => {}} onNavigate={() => {}} />
</I18nProvider>;
const query = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Search terminal" });
const next = () => screen.getByRole<HTMLButtonElement>("button", { name: "Find next" });
const host = () => document.querySelector(".terminal-host");
const witness = (owner: MarkdownCommandOwner) => owner.projectRoot + "/" + owner.sessionId + "/" + (owner.assistantId ?? "ordinary");
const record = (owner: MarkdownCommandOwner): TerminalRecord => ({
  ...owner, id: "same-synthetic-terminal", cwd: owner.projectRoot, shell: "fixture-shell", pid: 41,
  state: "exited", exitCode: 0, createdAt: "2026-12-20T00:00:00.000Z", logPath: "synthetic.log",
});
async function loaded(owner: MarkdownCommandOwner) { await waitFor(() => expect(host()?.textContent).toBe(witness(owner))); }

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  bridge.mockImplementation(async (operation: string, owner: MarkdownCommandOwner) => {
    switch (operation) {
      case "terminals": return { terminals: [record(owner)] };
      case "terminal-read": return { record: record(owner), text: witness(owner), sequence: 0 };
      case "actions": return { actions: [] };
      case "runs": return { runs: [] };
      case "goal": return { goal: null };
      case "notifications": return { notifications: [], muted: false, supported: false };
      case "terminal-resize": return {};
      default: throw new Error("Unexpected synthetic IPC request: " + operation);
    }
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench: bridge, onEvent: () => () => {} } });
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(window, "reverie");
});

describe.each([
  ["project", { ...ownerA, projectRoot: "C:/synthetic/project-b" }],
  ["session", { ...ownerA, sessionId: "synthetic-b" }],
  ["assistant", { ...ownerA, assistantId: "aio" as const }],
] as const)("terminal display search across a new %s", (_name, ownerB) => {
  it("clears the other owner's search even if terminal ID and PID are reused, and it does not return with the old owner", async () => {
    const view = render(pane(ownerA));
    await loaded(ownerA);
    const oldQuery = "first-owner-synthetic-term";
    fireEvent.change(query(), { target: { value: oldQuery } });
    expect(query().value).toBe(oldQuery);
    expect(searchCalls.mock.calls).toEqual([[oldQuery]]);
    view.rerender(pane(ownerB));
    expect(query().value).toBe("");
    await loaded(ownerB);
    expect(next().disabled).toBe(true);
    fireEvent.click(next());
    expect(searchCalls.mock.calls).toEqual([[oldQuery]]);
    const newQuery = "second-owner-synthetic-term";
    fireEvent.change(query(), { target: { value: newQuery } });
    fireEvent.click(next());
    expect(searchCalls.mock.calls).toEqual([[oldQuery], [newQuery], [newQuery]]);
    view.rerender(pane(ownerA));
    expect(query().value).toBe("");
    await loaded(ownerA);
    expect(next().disabled).toBe(true);
    expect(searchCalls.mock.calls).toEqual([[oldQuery], [newQuery], [newQuery]]);
    expect(bridge.mock.calls.every(([operation]) =>
      ["terminals", "terminal-read", "actions", "runs", "goal", "notifications", "terminal-resize"].includes(operation)
    )).toBe(true);
  });
});
it("preserves and applies the live search when the owner does not change", async () => {
  const view = render(pane(ownerA));
  await loaded(ownerA);
  fireEvent.change(query(), { target: { value: "same-owner-live-search" } });
  view.rerender(pane({ ...ownerA }));
  expect(query().value).toBe("same-owner-live-search");
  fireEvent.click(next());
  expect(searchCalls.mock.calls).toEqual([["same-owner-live-search"], ["same-owner-live-search"]]);
});

