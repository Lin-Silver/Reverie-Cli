// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { BrowserPanelCommand, PanelTab } from "../electron/desktop-browser";
import { BrowserPanel } from "./BrowserPanel";

const root = "C:/synthetic-browser-panel";
const session = "synthetic-session";
const tab = { id: "fixture-a", title: "Synthetic tab", url: "https://fixture.invalid/a", busy: false, canGoBack: true, canGoForward: false } satisfies PanelTab;
const placementError = "Synthetic display is unavailable";
const actionError = "Synthetic reload is unavailable";

function pending() {
  let reject!: (reason: Error) => void;
  const promise = new Promise<never>((_, fail) => { reject = fail; });
  return { promise, reject };
}

function setup() {
  const placement = pending(), reload = pending();
  let displays = 0, actions = 0;
  const browserPanel = vi.fn((project: string, owner: string, command: BrowserPanelCommand) => {
    expect(project).toBe(root);
    expect(owner).toBe(session);
    if (command.operation === "list") return Promise.resolve([tab]);
    if (command.operation === "show") return ++displays === 1 ? placement.promise : Promise.resolve([]);
    if (command.operation === "reload") return ++actions === 1 ? reload.promise : Promise.resolve([]);
    if (command.operation === "hide") return Promise.resolve([]);
    throw Error("Unexpected synthetic operation: " + command.operation);
  });
  vi.stubGlobal("reverie", { browserPanel, onEvent: () => () => {} });
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    x: 0, y: 0, top: 0, left: 0, bottom: 100, right: 100, width: 100, height: 100, toJSON: () => ({}),
  });
  return { placement, reload, browserPanel };
}
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it.each(["placement", "reload"] as const)("retains two independent current-tab diagnostics and recovers only the resolved %s error", async first => {
  const { placement, reload, browserPanel } = setup();
  render(<BrowserPanel root={root} sessionId={session} />);
  const chooser = await screen.findByRole("combobox");
  const button = screen.getByRole("button", { name: "重新加载" });
  chooser.focus();
  fireEvent.click(button);
  const failPlacement = () => act(async () => placement.reject(Error(placementError)));
  const failReload = () => act(async () => reload.reject(Error(actionError)));
  if (first === "placement") { await failPlacement(); await failReload(); }
  else { await failReload(); await failPlacement(); }
  expect(screen.getByRole("alert").textContent).toContain(placementError);
  expect(screen.getByRole("alert").textContent).toContain(actionError);
  // Synthetic resize and explicit user-modelled retry resolve different host mock results.
  if (first === "placement") {
    await act(async () => { window.dispatchEvent(new Event("resize")); });
    expect(screen.getByRole("alert").textContent).toContain(actionError);
    expect(screen.getByRole("alert").textContent).not.toContain(placementError);
    await act(async () => fireEvent.click(button));
  } else {
    await act(async () => fireEvent.click(button));
    expect(screen.getByRole("alert").textContent).toContain(placementError);
    expect(screen.getByRole("alert").textContent).not.toContain(actionError);
    await act(async () => { window.dispatchEvent(new Event("resize")); });
  }
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(chooser);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(
    first === "placement" ? ["list", "show", "reload", "show", "reload"] : ["list", "show", "reload", "reload", "show"]);
});

it("does not double the exact same host diagnostic when both channels report it", async () => {
  const { placement, reload } = setup();
  render(<BrowserPanel root={root} sessionId={session} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新加载" }));
  await act(async () => placement.reject(Error(placementError)));
  await act(async () => reload.reject(Error(placementError)));
  const text = screen.getByRole("alert").textContent ?? "";
  expect(text.split(placementError)).toHaveLength(2);
  await act(async () => { window.dispatchEvent(new Event("resize")); });
  expect(screen.getByRole("alert").textContent).toContain(placementError);
});
