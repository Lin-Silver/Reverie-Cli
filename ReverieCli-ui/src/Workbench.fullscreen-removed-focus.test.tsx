// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Workbench } from "./Workbench";
import { InteractiveView } from "./InteractiveView";
import { ViewPresentationProvider } from "./ViewPresentation";
import type { ViewSegment } from "./types";

vi.mock("./FileBrowser", () => ({ FileBrowser: () => null }));
vi.mock("./BrowserPanel", () => ({ BrowserPanel: () => null }));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  delete (Element.prototype as Partial<Element>).moveBefore;
  localStorage.clear();
});

it.each([[true, false], [true, true], [false, false]] as const)(
  "on owner removal, restore only displaced fullscreen focus (%s, prior open: %s)",
  async (stillOwned, previouslyOpen) => {
    Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
    vi.stubGlobal("IntersectionObserver", undefined);
    const request = vi.fn((action: string) => {
    if (action !== "getView") throw Error("Unexpected test IPC " + action);
    return new Promise(() => {});
    });
    const workbench = vi.fn(async (operation: string) => {
    if (operation === "reviews") return { reviews: [] };
    if (operation === "runs") return { runs: [] };
    if (operation === "snapshot") return { root: "C:/owned-fixture", version: "fixture", indexVersion: "index", head: "head", branch: "main", scope: "working", base: "", conflicts: [], files: [] };
    throw new Error("Unexpected Workbench action " + operation);
    });
    Object.defineProperty(window, "reverie", { configurable: true, value: { request, workbench } });
    const segment: ViewSegment = { title: "Owned test view", viewId: "fixture-view", sessionId: "session", revision: 1, summary: "No frame in this test.", status: "ready" };
    const view = (mounted: boolean) => <ViewPresentationProvider>
    {mounted && <InteractiveView segment={segment} />}
    <div className="composer"><textarea aria-label="Current composer" /></div>
    <button type="button">Keep existing focus</button>
    <Workbench root="C:/owned-fixture" sessionId="session" running={false} onDraft={vi.fn()} onReview={vi.fn()} />
    </ViewPresentationProvider>;
    const rendered = render(view(true));
    const opener = await waitFor(() => {
    const element = rendered.container.querySelector<HTMLButtonElement>("[data-view-mode=fullscreen]");
    expect(element).toBeTruthy();
    return element!;
    });
    if (previouslyOpen) fireEvent.click(rendered.container.querySelector<HTMLButtonElement>(".workbench-trigger")!);
    const priorTab = previouslyOpen ? rendered.container.querySelector<HTMLElement>('.workbench-header button[aria-pressed="true"]') : null;
    opener.focus();
    fireEvent.click(opener);
    const fullscreenExit = await waitFor(() => {
    const element = rendered.container.querySelector<HTMLButtonElement>(".workbench-view-slot [data-view-mode=inline]");
    expect(element).toBeTruthy();
    return element!;
    });
    expect(document.activeElement).toBe(fullscreenExit);
    expect(rendered.container.querySelector("iframe")).toBeNull();
    const surviving = screen.getByRole("button", { name: "Keep existing focus" });
    if (!stillOwned) surviving.focus();
    await act(async () => { rendered.rerender(view(false)); await Promise.resolve(); });
    expect(fullscreenExit.isConnected).toBe(false);
    await waitFor(() => expect(document.activeElement).toBe(stillOwned ? priorTab ?? screen.getByRole("textbox", { name: "Current composer" }) : surviving));
    expect(request.mock.calls.map(([action]) => action)).toEqual(["getView"]);
    expect(rendered.container.querySelector("iframe")).toBeNull();
  },
);
