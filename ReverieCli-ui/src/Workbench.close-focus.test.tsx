// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { InteractiveView } from "./InteractiveView";
import { ViewPresentationProvider } from "./ViewPresentation";
import { Workbench } from "./Workbench";
import type { ViewSegment } from "./types";

vi.mock("./FileBrowser", () => ({ FileBrowser: () => null }));
vi.mock("./BrowserPanel", () => ({ BrowserPanel: () => null }));
vi.mock("./SessionWorkbench", () => ({ SessionWorkbench: () => null }));

const focusFrames = new Map<number, FrameRequestCallback>();
let nextFrame = 0;
const originalMove = Object.getOwnPropertyDescriptor(Element.prototype, "moveBefore");
const root = "C:/isolated-view-fixture";
const segment: ViewSegment = { title: "Host chrome fixture", viewId: "fixture-view", sessionId: "first", revision: 1, summary: "No embedded document is rendered.", status: "ready" };
const request = vi.fn((operation: string) => {
  if (operation !== "getView") throw new Error("Unexpected view IPC: " + operation);
  return new Promise<never>(() => {});
});
const workbench = vi.fn(async (operation: string) => {
  switch (operation) {
    case "reviews": return { reviews: [] };
    case "runs": return { runs: [] };
    case "snapshot": return { root, version: "fixture", indexVersion: "fixture", head: "fixture", branch: "main", scope: "working", base: "", conflicts: [], files: [] };
    default: throw new Error("Unexpected Workbench IPC: " + operation);
  }
});

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    const id = ++nextFrame;
    focusFrames.set(id, callback);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => { focusFrames.delete(id); });
  Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
  Object.defineProperty(window, "reverie", { configurable: true, value: { request, workbench } });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  Reflect.deleteProperty(window, "reverie");
  if (originalMove) Object.defineProperty(Element.prototype, "moveBefore", originalMove);
  else delete (Element.prototype as Partial<Element>).moveBefore;
  focusFrames.clear();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

const pane = (withView = false, owner = "first") => <ViewPresentationProvider>
  {withView && <InteractiveView segment={segment} />}
  <div className="composer"><textarea aria-label="Fixture composer" /></div>
  <button type="button">Outside action</button>
  <Workbench root={root} sessionId={owner} running={false} onDraft={vi.fn()} onReview={vi.fn()} />
</ViewPresentationProvider>;
const locate = (container: HTMLElement, selector: string) => {
  const control = container.querySelector<HTMLButtonElement>(selector);
  expect(control).toBeTruthy();
  return control!;
};
const panel = (container: HTMLElement) => locate(container, ".workbench-panel");
const openWorkbench = (container: HTMLElement) => fireEvent.click(locate(container, ".workbench-trigger"));
const closeWorkbench = (container: HTMLElement) => {
  const control = locate(container, ".workbench-header > button");
  control.focus();
  fireEvent.click(control);
  return control;
};
const flushFocusFrame = () => act(() => {
  const frames = [...focusFrames.values()];
  focusFrames.clear();
  frames.forEach(callback => callback(10));
});

it("closing the fullscreen workbench leaves focus on the restored inline opener", async () => {
  const { container } = render(pane(true));
  const opener = await waitFor(() => locate(container, '[data-view-mode="fullscreen"]'));
  opener.focus();
  fireEvent.click(opener);
  const returnControl = await waitFor(() => locate(container, '.workbench-view-slot [data-view-mode="inline"]'));
  expect(document.activeElement).toBe(returnControl);
  expect(container.querySelector("iframe")).toBeNull();

  closeWorkbench(container);
  expect(panel(container).getAttribute("aria-hidden")).toBe("true");
  expect(opener.closest('[data-display-mode="inline"]')).not.toBeNull();
  expect(document.activeElement).toBe(opener);
  flushFocusFrame();
  expect(document.activeElement).toBe(opener);
  expect(request.mock.calls.map(([operation]) => operation)).toEqual(["getView"]);
});

it("does not replace a deliberate focus move before the ordinary close fallback", () => {
  const { container } = render(pane());
  openWorkbench(container);
  closeWorkbench(container);
  const other = screen.getByRole("button", { name: "Outside action" });
  other.focus();
  flushFocusFrame();
  expect(document.activeElement).toBe(other);
});

it.each(["owner change", "reopen"] as const)("does not consume focus for a previous close after %s", change => {
  const rendered = render(pane());
  openWorkbench(rendered.container);
  const former = closeWorkbench(rendered.container);
  if (change === "owner change") rendered.rerender(pane(false, "second"));
  else openWorkbench(rendered.container);
  flushFocusFrame();
  expect(document.activeElement).toBe(former);
});

it("still restores the composer when the close displaced focus and nothing else claimed it", () => {
  const { container } = render(pane());
  openWorkbench(container);
  const former = closeWorkbench(container);
  expect(document.activeElement).toBe(former);
  flushFocusFrame();
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Fixture composer" }));
});

