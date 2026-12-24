// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { InteractiveView } from "./InteractiveView";
import { version as desktopVersion } from "../package.json";
import type { ResolvedViewRef, ViewSegment } from "./types";
import { I18nProvider } from "./i18n";
import { ViewPresentationProvider, useViewPresentation } from "./ViewPresentation";

// InteractiveView is the P1 presentation of a kernel-minted view. It owns NO
// interactivity round-trip (setViewState/callViewTool is P2): it resolves the
// opaque handle through getView and paints the resolved bytes in a scripts-only
// sandboxed iframe, degrading to the summary text and recovering from errors.
// The HTML never enters the renderer DOM, so these tests pin the security seam:
// a scripts-only sandbox (never allow-same-origin), an opaque reverie-view URL,
// and never srcdoc/raw HTML.

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  delete (Element.prototype as Partial<Element>).moveBefore;
  localStorage.clear();
});

function PresentationSlots() {
  const presentation = useViewPresentation();
  return <div ref={presentation.setFullscreenSlot} data-testid="fullscreen-slot" />;
}

describe("RIU P4 presentation lifetime", () => {
  it("offers a compact pip summary without losing its text or recreating the frame", async () => {
    Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
    const request = vi.fn().mockResolvedValue(resolved());
    stubReverie(request);
    render(<ViewPresentationProvider><InteractiveView segment={segment()} /></ViewPresentationProvider>);
    const frame = await waitFor(() => { const frame = document.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    fireEvent.click(screen.getByRole("button", { name: "画中画" }));
    const expand = screen.getByRole("button", { name: "展开摘要" });
    expect(expand.getAttribute("aria-expanded")).toBe("false");
    expect(screen.getByText("Q3 bars.")).toBeTruthy();
    fireEvent.click(expand);
    expect(screen.getByRole("button", { name: "收起摘要" }).getAttribute("aria-expanded")).toBe("true");
    expect(document.querySelector(".view-pip-slot iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
  });

  it("keeps one instance when live and historical references hand off in one commit", async () => {
    Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "handoff" }));
    stubReverie(request);
    const ui = (history: boolean) => <ViewPresentationProvider>
      <div data-testid="live">{!history && <InteractiveView segment={segment()} />}</div>
      <div data-testid="history">{history && <InteractiveView segment={segment()} />}</div>
    </ViewPresentationProvider>;
    const { rerender, unmount } = render(ui(false));
    const frame = await waitFor(() => { const frame = screen.getByTestId("live").querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    rerender(ui(true));
    await act(async () => { await Promise.resolve(); });
    expect(screen.getByTestId("history").querySelector("iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request).not.toHaveBeenCalledWith("releaseView", expect.anything());
    unmount();
    expect(request).toHaveBeenCalledWith("releaseView", { interactionId: "handoff" });
  });

  it("rejects layout names as display modes and accepts the three standard modes", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    const { win, posted } = await readyFrame(request);
    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
    const capability = String(posted[0].result?.capability);
    post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });
    post(win, { jsonrpc: "2.0", id: "bad", method: "ui/request-display-mode", capability, params: { mode: "carousel" } });
    expect(posted.find(message => message.id === "bad")?.error?.message).toContain("layouts");
    post(win, { jsonrpc: "2.0", id: "good", method: "ui/request-display-mode", capability, params: { mode: "inline" } });
    expect(posted.find(message => message.id === "good")?.result).toEqual({ mode: "inline" });
    expect(request).not.toHaveBeenCalledWith("callViewTool", expect.anything());
  });

  it("releases a late resolution after unmount and rejects a mismatched instance", async () => {
    let resolve: (value: ReturnType<typeof resolved>) => void = () => {};
    const request = vi.fn().mockImplementation(() => new Promise(value => { resolve = value; }));
    stubReverie(request);
    const { unmount } = render(<InteractiveView segment={segment()} />);
    unmount();
    await act(async () => resolve(resolved({ interactionId: "late" })));
    expect(request).toHaveBeenCalledWith("releaseView", { interactionId: "late" });
    request.mockResolvedValue(resolved({ sessionId: "other", interactionId: "wrong" }));
    render(<InteractiveView segment={segment()} />);
    await screen.findByRole("alert");
    expect(request).toHaveBeenCalledWith("releaseView", { interactionId: "wrong" });
  });

  it("moves the same surface and frame between inline, Workbench and pip without resolving again", async () => {
    // Chromium's state-preserving move is exercised in the packaged acceptance.
    const move = vi.fn(function (this: Element, node: Node, child: Node | null) { this.insertBefore(node, child); });
    vi.stubGlobal("IntersectionObserver", undefined);
    Element.prototype.moveBefore = move;
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "lease-1" }));
    stubReverie(request);
    const { container } = render(<ViewPresentationProvider><InteractiveView segment={segment()} /><PresentationSlots /></ViewPresentationProvider>);
    const frame = await waitFor(() => { const frame = container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    const registeredWindow = frame.contentWindow!;
    fireEvent.click(screen.getByRole("button", { name: "在工作面板中放大" }));
    expect(screen.getByTestId("fullscreen-slot").querySelector("iframe")).toBe(frame);
    fireEvent.click(screen.getByRole("button", { name: "画中画" }));
    expect(document.querySelector(".view-pip-slot iframe")).toBe(frame);
    post(window, { type: "reverie:view-escape" });
    expect(document.querySelector(".view-pip-slot iframe")).toBe(frame);
    act(() => post(registeredWindow, { type: "reverie:view-escape" }));
    expect(container.querySelector(".interactive-view-anchor iframe")).toBe(frame);
    fireEvent.click(screen.getByRole("button", { name: "返回对话内" }));
    expect(container.querySelector(".interactive-view-anchor iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request).not.toHaveBeenCalledWith("releaseView", expect.anything());
    expect(document.activeElement?.getAttribute("data-view-mode")).toBe("fullscreen");
    delete (Element.prototype as Partial<Element>).moveBefore;
  });


  it.each(["Return inline", "Escape"])("puts focus back on the PiP opener after %s", async exit => {
    Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
    vi.stubGlobal("IntersectionObserver", undefined);
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "pip-focus" }));
    stubReverie(request);
    const { container } = render(<ViewPresentationProvider><InteractiveView segment={segment()} /><PresentationSlots /></ViewPresentationProvider>);
    const frame = await waitFor(() => { const frame = container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    const opener = screen.getByRole("button", { name: "画中画" });
    opener.focus();
    fireEvent.click(opener);
    const returnButton = screen.getByRole("button", { name: "返回对话内" });
    expect(document.querySelector(".view-pip-slot iframe")).toBe(frame);
    expect(document.activeElement).toBe(returnButton);

    if (exit === "Escape") fireEvent.keyDown(returnButton, { key: "Escape" });
    else fireEvent.click(returnButton);
    expect(container.querySelector(".interactive-view-anchor iframe")).toBe(frame);
    expect(document.activeElement).toBe(opener);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request).not.toHaveBeenCalledWith("releaseView", expect.anything());
  });



  it("forgets the PiP opener when the active frame errors and releases its lease", async () => {
    Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
    vi.stubGlobal("IntersectionObserver", undefined);
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "pip-error" }));
    stubReverie(request);
    const { container } = render(<ViewPresentationProvider><InteractiveView segment={segment()} /><PresentationSlots /></ViewPresentationProvider>);
    const frame = await waitFor(() => { const frame = container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    fireEvent.click(screen.getByRole("button", { name: "画中画" }));
    expect(document.querySelector(".view-pip-slot iframe")).toBe(frame);
    fireEvent.load(frame);
    fireEvent.load(frame);
    await screen.findByRole("alert");
    expect(request.mock.calls.filter(([action]) => action === "releaseView")).toEqual([["releaseView", { interactionId: "pip-error" }]]);
    const returnButton = screen.getByRole("button", { name: "返回对话内" });
    fireEvent.keyDown(returnButton, { key: "Escape" });
    expect(document.querySelector(".view-pip-slot iframe")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "在工作面板中放大" }));
  });


  it("keeps this validated title on a collapsed card while releasing the only frame", async () => {
    const request = vi.fn().mockResolvedValue(resolved({ title: "Validated report title", interactionId: "title-lease" }));
    stubReverie(request);
    const { container, unmount } = render(<InteractiveView segment={segment({ title: "" })} />);
    await screen.findByRole("region", { name: "Validated report title" });
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    await waitFor(() => expect(container.querySelector("iframe")).toBeNull());
    expect(screen.getByRole("region", { name: "Validated report title" })).toBeTruthy();
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request.mock.calls.filter(([action]) => action === "releaseView")).toEqual([["releaseView", { interactionId: "title-lease" }]]);
    expect(localStorage.getItem("reverie.view-presentation.v1")).not.toContain("Validated report title");
    unmount();
  });

  it("does not restore a previously resolved title after reopen access is denied or the owner changes", async () => {
    const request = vi.fn().mockImplementation((action, payload) => {
      if (action === "releaseView") return Promise.resolve({ type: "view.released" });
      if (payload.sessionId !== "sess-1" || request.mock.calls.filter(([method]) => method === "getView").length > 1)
        return Promise.reject(new Error("View is no longer accessible."));
      return Promise.resolve(resolved({ title: "Previous verified label", interactionId: "old-scope" }));
    });
    stubReverie(request);
    const { rerender, container } = render(<InteractiveView segment={segment({ title: "" })} />);
    await screen.findByRole("region", { name: "Previous verified label" });
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    await waitFor(() => expect(container.querySelector("iframe")).toBeNull());
    expect(screen.getByRole("region", { name: "Previous verified label" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "展开" }));
    expect((await screen.findByRole("alert")).textContent).toContain("View is no longer accessible");
    expect(screen.queryByText("Previous verified label")).toBeNull();
    rerender(<InteractiveView segment={segment({ title: "", sessionId: "other", viewId: "other-view" })} />);
    expect(screen.queryByText("Previous verified label")).toBeNull();
    expect(container.querySelector("iframe")).toBeNull();
  });

  it("hides a collapsed cached title when its view becomes unavailable", async () => {
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "title-lifecycle" }));
    stubReverie(request);
    const { rerender, container } = render(<InteractiveView segment={segment({ title: "" })} />);
    await screen.findByRole("region", { name: "Sales chart" });
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    await waitFor(() => expect(container.querySelector("iframe")).toBeNull());
    expect(screen.getByRole("region", { name: "Sales chart" })).toBeTruthy();
    rerender(<InteractiveView segment={segment({ title: "", status: "error", error: "Unavailable fixture" })} />);
    expect(screen.queryByText("Sales chart")).toBeNull();
    rerender(<InteractiveView segment={segment({ title: "" })} />);
    expect(screen.queryByText("Sales chart")).toBeNull();
    expect(container.querySelector("iframe")).toBeNull();
  });


  it("restores collapsed host presentation without resolving hidden content", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    stubReverie(request);
    const first = render(<InteractiveView segment={segment()} />);
    await waitFor(() => expect(first.container.querySelector("iframe")).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    await waitFor(() => expect(first.container.querySelector("iframe")).toBeNull());
    const persisted = JSON.parse(localStorage.getItem("reverie.view-presentation.v1") || "{}");
    first.unmount(); request.mockClear();
    localStorage.clear();
    render(<ViewPresentationProvider persisted={persisted}><InteractiveView segment={segment()} /></ViewPresentationProvider>);
    expect(screen.getByRole("button", { name: "展开" }).getAttribute("aria-expanded")).toBe("false");
    expect(request).not.toHaveBeenCalled();
  });

  it("updates language and host context without recreating the instance", async () => {
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "lease-1" }));
    stubReverie(request);
    const ui = (language: "zh-CN" | "en-US") => <I18nProvider language={language}><InteractiveView segment={segment()} /></I18nProvider>;
    const { container, rerender } = render(ui("zh-CN"));
    const frame = await waitFor(() => { const frame = container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    const postMessage = vi.spyOn(frame.contentWindow!, "postMessage");
    post(frame.contentWindow!, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
    const capability = postMessage.mock.calls[0][0].result.capability;
    post(frame.contentWindow!, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });
    rerender(ui("en-US"));
    expect(container.querySelector("iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    await waitFor(() => expect(postMessage).toHaveBeenCalledWith(expect.objectContaining({ method: "ui/notifications/host-context-changed", params: expect.objectContaining({ locale: "en-US" }) }), "*"));
  });

  it("applies the latest visibility change in a batch and preserves the live reply channel", async () => {
    const observers: Array<(entries: Partial<IntersectionObserverEntry>[]) => void> = [];
    vi.stubGlobal("IntersectionObserver", class {
      constructor(callback: (entries: Partial<IntersectionObserverEntry>[]) => void) { observers.push(callback); }
      observe() {} disconnect() {}
    });
    const request = vi.fn().mockImplementation((action: string) => Promise.resolve(action === "getView"
      ? resolved({ interactionId: "batch-lease" })
      : { type: "view.tool_result", viewId: "vabc123", callId: "batch-call", status: "success", output: "ok" }));
    stubReverie(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    act(() => observers[0]([{ isIntersecting: true, time: 1 }]));
    const frame = await waitFor(() => { const frame = container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame!; });
    const win = frame.contentWindow!;
    const posted = vi.spyOn(win, "postMessage");
    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
    const capability = posted.mock.calls[0][0].result.capability;
    post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });

    act(() => observers[0]([{ isIntersecting: false, time: 2 }, { isIntersecting: true, time: 3 }]));
    expect(container.querySelector("iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request).not.toHaveBeenCalledWith("releaseView", expect.anything());
    post(win, { jsonrpc: "2.0", id: "batch-rpc", method: "reverie/call-tool", capability, params: { toolName: "view_echo", callId: "batch-call", arguments: {} } });
    await waitFor(() => expect(posted).toHaveBeenCalledWith(expect.objectContaining({ id: "batch-rpc", result: expect.objectContaining({ status: "success" }) }), "*"));

    act(() => observers[0]([{ isIntersecting: true, time: 4 }, { isIntersecting: false, time: 5 }]));
    await waitFor(() => expect(container.querySelector("iframe")).toBeNull());
    expect(request).toHaveBeenCalledWith("releaseView", { interactionId: "batch-lease" });
    request.mockClear();
    post(win, { jsonrpc: "2.0", id: "late-rpc", method: "reverie/call-tool", capability, params: { toolName: "view_echo", callId: "late-call", arguments: {} } });
    expect(request).not.toHaveBeenCalledWith("callViewTool", expect.anything());
  });

  it("does not resolve 100 offscreen historical views and releases an instance leaving the viewport", async () => {
    const observers: Array<(entries: Partial<IntersectionObserverEntry>[]) => void> = [];
    const disconnect = vi.fn();
    vi.stubGlobal("IntersectionObserver", class {
      constructor(callback: (entries: Partial<IntersectionObserverEntry>[]) => void) { observers.push(callback); }
      observe() {} disconnect = disconnect;
    });
    const request = vi.fn().mockResolvedValue(resolved({ interactionId: "lease-1" }));
    stubReverie(request);
    const { unmount } = render(<>{Array.from({ length: 100 }, (_, i) => <InteractiveView key={i} segment={segment({ viewId: i ? `view-${i}` : "vabc123" })} />)}</>);
    expect(request).not.toHaveBeenCalled();
    act(() => observers[0]([{ isIntersecting: true }]));
    await waitFor(() => expect(document.querySelectorAll("iframe")).toHaveLength(1));
    const activeFrame = document.querySelector("iframe")!;
    const surface = activeFrame.closest("section")!.parentElement!;
    const posted = vi.spyOn(activeFrame.contentWindow!, "postMessage");
    post(activeFrame.contentWindow!, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
    const capability = posted.mock.calls[0][0].result.capability;
    post(activeFrame.contentWindow!, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });
    post(activeFrame.contentWindow!, { jsonrpc: "2.0", method: "ui/notifications/size-changed", capability, params: { height: 650 } });
    act(() => activeFrame.focus());
    act(() => observers[0]([{ isIntersecting: false }]));
    expect(document.querySelectorAll("iframe")).toHaveLength(1);
    await act(async () => { activeFrame.blur(); await Promise.resolve(); });
    await waitFor(() => expect(request).toHaveBeenCalledWith("releaseView", { interactionId: "lease-1" }));
    expect(document.querySelectorAll("iframe")).toHaveLength(0);
    expect(surface.style.getPropertyValue("--view-inline-height")).toBe("650px");
    expect(surface.querySelector(".interactive-view-placeholder")).toBeTruthy();
    act(() => observers[0]([{ isIntersecting: true }]));
    await waitFor(() => expect(document.querySelectorAll("iframe")).toHaveLength(1));
    expect(surface.style.getPropertyValue("--view-inline-height")).toBe("650px");
    unmount();
    expect(disconnect).toHaveBeenCalledTimes(100);
    vi.unstubAllGlobals();
  });
});

const segment = (over: Partial<ViewSegment> = {}): ViewSegment => ({
  sessionId: "sess-1",
  viewId: "vabc123",
  revision: 1,
  title: "Sales chart",
  summary: "Q3 bars.",
  status: "ready",
  ...over,
});

const resolved = (over: Partial<ResolvedViewRef> = {}) => ({
  type: "view.resolved" as const,
  view: {
    sessionId: "sess-1",
    viewId: "vabc123",
    revision: 1,
    title: "Sales chart",
    summary: "Q3 bars.",
    mimeType: "text/html",
    policyId: "local-offline-v1",
    url: "reverie-view://sess-1/vabc123/1/index.html",
    state: null,
    ...over,
  } satisfies ResolvedViewRef,
});

const stubReverie = (request: ReturnType<typeof vi.fn>) => {
  window.reverie = { request } as unknown as typeof window.reverie;
};

describe("InteractiveView", () => {
  it("resolves the opaque handle through getView and paints a scripts-only sandboxed iframe", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    stubReverie(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    const frame = await waitFor(() => {
      const found = container.querySelector("iframe");
      if (!found) throw new Error("iframe not yet rendered");
      return found;
    });
    expect(request).toHaveBeenCalledWith("getView", { sessionId: "sess-1", viewId: "vabc123", revision: 1 });
    expect(frame.getAttribute("src")).toBe("reverie-view://sess-1/vabc123/1/index.html");
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("sandbox")).not.toContain("allow-same-origin");
    expect(frame.hasAttribute("srcdoc")).toBe(false);
  });

  it("always shows the title and summary as degradation text", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    stubReverie(request);
    render(<InteractiveView segment={segment()} />);
    expect(screen.getByText("Sales chart")).toBeTruthy();
    expect(screen.getByText("Q3 bars.")).toBeTruthy();
    await waitFor(() => expect(request).toHaveBeenCalled());
  });

  it("expands a long summary without replacing the running view", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    stubReverie(request);
    const summary = "中文长摘要与参数比较。".repeat(30);
    const { container } = render(<I18nProvider language="zh-CN"><InteractiveView segment={segment({ summary })} /></I18nProvider>);
    const frame = await waitFor(() => { const found = container.querySelector("iframe"); expect(found).toBeTruthy(); return found; });
    const toggle = screen.getByRole("button", { name: "展开摘要" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: "收起摘要" }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText(summary).textContent).toBe(summary);
    expect(container.querySelector("iframe")).toBe(frame);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
  });

  it("recovers from a getView failure and retries on demand", async () => {
    const request = vi
      .fn()
      .mockRejectedValueOnce(new Error("view vabc123 is not stored"))
      .mockResolvedValueOnce(resolved());
    stubReverie(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByText("view vabc123 is not stored")).toBeTruthy();
    expect(container.querySelector("iframe")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试加载视图" }));
    await waitFor(() => {
      if (!container.querySelector("iframe")) throw new Error("iframe not rendered after retry");
    });
    expect(request).toHaveBeenCalledTimes(2);
  });



  it("keeps missing view replies retryable without exposing a renderer exception", async () => {
    let complete!: (value: ReturnType<typeof resolved>) => void;
    const request = vi.fn()
      .mockResolvedValueOnce(undefined)
      .mockImplementationOnce(() => new Promise(resolve => { complete = resolve; }));
    stubReverie(request);
    const { container } = render(<I18nProvider language="en-US"><button type="button">Other control</button><InteractiveView segment={segment({ title: "Retriable view" })} /></I18nProvider>);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("No view was returned. Reload the view to continue.");
    expect(container.querySelector("iframe")).toBeNull();
    const retry = screen.getByRole("button", { name: /retry|reload|重新/i });
    retry.focus();
    fireEvent.click(retry);
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Retriable view" }));
    expect(screen.queryByRole("alert")).toBeNull();
    const other = screen.getByRole("button", { name: "Other control" });
    other.focus();
    await act(async () => complete(resolved()));
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    expect(document.activeElement).toBe(other);
    const expected = ["getView", { sessionId: "sess-1", viewId: "vabc123", revision: 1 }];
    expect(request.mock.calls).toEqual([expected, expected]);
  });

  it("keeps a focused Retry in the same named region through a repeated error, without taking focus back later", async () => {
    let retryFailure!: (error: Error) => void;
    let retrySuccess!: (value: ReturnType<typeof resolved>) => void;
    const request = vi.fn()
      .mockRejectedValueOnce(new Error("view temporarily unavailable"))
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { retryFailure = reject; }))
      .mockImplementationOnce(() => new Promise(resolve => { retrySuccess = resolve; }));
    stubReverie(request);
    const { container } = render(<><button type="button">Other control</button><InteractiveView segment={segment({ title: "Owned retry region" })} /></>);
    await screen.findByRole("alert");
    const card = screen.getByRole("region", { name: "Owned retry region" });
    const retry = screen.getByRole("button", { name: "重试加载视图" });
    retry.focus();
    fireEvent.click(retry);
    expect(document.activeElement).toBe(card);
    expect(card.getAttribute("tabindex")).toBe("-1");
    await act(async () => retryFailure(new Error("view still unavailable")));
    expect((await screen.findByRole("alert")).textContent).toContain("view still unavailable");
    expect(document.activeElement).toBe(card);
    expect(container.querySelector("iframe")).toBeNull();

    const nextRetry = screen.getByRole("button", { name: "重试加载视图" });
    nextRetry.focus();
    fireEvent.click(nextRetry);
    expect(document.activeElement).toBe(card);
    const other = screen.getByRole("button", { name: "Other control" });
    other.focus();
    await act(async () => retrySuccess(resolved()));
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    expect(document.activeElement).toBe(other);
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(3);
  });

  it("leaves focus in place when the retry trigger was not focused", async () => {
    const request = vi.fn().mockRejectedValueOnce(new Error("ordinary load error")).mockResolvedValueOnce(resolved());
    stubReverie(request);
    const { container } = render(<><button type="button">Other control</button><InteractiveView segment={segment()} /></>);
    await screen.findByRole("alert");
    const other = screen.getByRole("button", { name: "Other control" });
    other.focus();
    fireEvent.click(screen.getByRole("button", { name: "重试加载视图" }));
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    expect(document.activeElement).toBe(other);
  });


  it("shows the kernel error for a view_error segment and never calls getView", () => {
    const request = vi.fn();
    stubReverie(request);
    const { container } = render(
      <InteractiveView segment={segment({ status: "error", error: "artifact resolves outside the workspace", viewId: "", title: "", summary: "" })} />,
    );
    expect(screen.getByRole("alert").textContent).toContain("artifact resolves outside the workspace");
    expect(container.querySelector("iframe")).toBeNull();
    expect(request).not.toHaveBeenCalled();
  });

  it("degrades to the summary for a view minted by a newer schema, without fetching", () => {
    const request = vi.fn();
    stubReverie(request);
    const { container } = render(<InteractiveView segment={segment({ schemaVersion: 2 })} />);
    expect(screen.getByText("Q3 bars.")).toBeTruthy();
    expect(container.querySelector("iframe")).toBeNull();
    expect(request).not.toHaveBeenCalled();
  });
});

// RIU P2 host wiring: InteractiveView mounts the restricted ViewChannel + the
// ViewInteractionController against the live frame. These pin the host seam -- the
// capability is issued ONLY through the handshake, a message that lacks it never
// routes, an accepted gated call reaches the SAME frame as a JSON-RPC reply, and
// tearing the frame down drops any later message (no post into a dead frame).

type Posted = { id?: string | null; result?: Record<string, unknown>; error?: { message: string } };

async function readyFrame(request: ReturnType<typeof vi.fn>) {
  stubReverie(request);
  const utils = render(<InteractiveView segment={segment()} />);
  const frame = (await waitFor(() => {
    const found = utils.container.querySelector("iframe");
    if (!found) throw new Error("iframe not yet rendered");
    return found;
  })) as HTMLIFrameElement;
  const win = frame.contentWindow as Window;
  const posted: Posted[] = [];
  vi.spyOn(win, "postMessage").mockImplementation((message: unknown) => { posted.push(message as Posted); });
  return { ...utils, frame, win, posted };
}

function post(win: Window, data: Record<string, unknown>) {
  window.dispatchEvent(new MessageEvent("message", { source: win, data }));
}

describe("InteractiveView P2 interactivity", () => {
  it("initializes an unchanged standard component and keeps its transparent canvas on the host theme", async () => {
    const response = resolved();
    const toolResult = { content: [{ type: "text", text: "Public" }], _meta: { private: "UI only" } };
    const request = vi.fn().mockResolvedValue({ ...response, view: { ...response.view, mcpApp: { toolInput: { arguments: {} }, toolResult } } });
    const { win, posted, frame } = await readyFrame(request);
    expect(frame.style.background).toBe("var(--bg)");
    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: { protocolVersion: "2026-01-26", appInfo: { name: "Standard", version: "1" }, appCapabilities: {} } });
    expect(posted[0]).toMatchObject({ id: "init", result: { hostInfo: { name: "Reverie", version: desktopVersion } } });
    post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized" });
    expect(posted).toEqual(expect.arrayContaining([
      expect.objectContaining({ method: "ui/notifications/tool-input", params: { arguments: {} } }),
      expect.objectContaining({ method: "ui/notifications/tool-result", params: toolResult }),
    ]));
  });


  it("coalesces repeated collapse clicks while the view close acknowledgement is pending", async () => {
    const response = resolved();
    const request = vi.fn().mockResolvedValue({ ...response, view: { ...response.view, interactionId: "close-fixture", mcpApp: { toolInput: {}, toolResult: {} } } });
    const { win, posted, container } = await readyFrame(request);
    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: { protocolVersion: "2026-01-26", appInfo: { name: "Standard", version: "1" }, appCapabilities: {} } });
    post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized" });
    const collapse = container.querySelector<HTMLButtonElement>("button[aria-expanded='true']")!;
    expect(collapse).toBeTruthy();
    collapse.focus();
    fireEvent.click(collapse);
    fireEvent.click(collapse);
    expect(collapse.getAttribute("aria-disabled")).toBe("true");
    const closing = posted.filter(message => (message as Posted & { method?: string }).method === "ui/resource-teardown");
    expect(closing).toHaveLength(1);
    expect(document.activeElement).toBe(collapse);
    await act(async () => post(win, { jsonrpc: "2.0", id: closing[0].id, result: {} }));
    expect(collapse.getAttribute("aria-expanded")).toBe("false");
    expect(collapse.getAttribute("aria-disabled")).toBeNull();
    expect(container.querySelector("iframe")).toBeNull();
    expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(1);
    expect(request.mock.calls.filter(([action]) => action === "releaseView")).toHaveLength(1);
  });

  it("a frame claiming user-gesture can only stage a proposal until the host button is clicked", async () => {
    const request = vi.fn().mockResolvedValue(resolved());
    const listener = vi.fn((event: Event) => event.preventDefault());
    window.addEventListener("reverie:view-followup", listener);
    try {
      const { win, posted } = await readyFrame(request);
      post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
      const capability = String(posted[0].result?.capability);
      post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });
      post(win, { jsonrpc: "2.0", id: "auto", method: "ui/message", capability, params: { source: "user-gesture", text: "Explain selection" } });
      const confirm = await screen.findByRole("button", { name: "发送追问" });
      expect(listener).not.toHaveBeenCalled();
      fireEvent.click(confirm);
      expect(listener).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("button", { name: "发送追问" })).toBeTruthy();
      window.removeEventListener("reverie:view-followup", listener);
      fireEvent.click(confirm);
      expect(screen.queryByRole("button", { name: "发送追问" })).toBeNull();
      expect(request).not.toHaveBeenCalledWith("runPrompt", expect.anything());
    } finally { window.removeEventListener("reverie:view-followup", listener); }
  });

  it("answers the frame handshake with a scoped capability and routes a gated tool call back", async () => {
    const request = vi.fn().mockImplementation((action: string) =>
      action === "getView"
        ? Promise.resolve(resolved())
        : Promise.resolve({ type: "view.tool_result", viewId: "vabc123", callId: "c1", status: "success", output: "ok", duplicate: false }),
    );
    const { win, posted } = await readyFrame(request);

    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: { protocolVersion: "1" } });
    await waitFor(() => expect(posted.length).toBeGreaterThan(0));
    const capability = String(posted[0].result?.capability ?? "");
    expect(capability.length).toBeGreaterThan(0);

    post(win, { jsonrpc: "2.0", method: "ui/notifications/initialized", capability });
    post(win, { jsonrpc: "2.0", id: "t1", method: "reverie/call-tool", capability, params: { toolName: "view_echo", callId: "c1", arguments: { text: "hi" }, source: "user-gesture" } });
    await waitFor(() => expect(request).toHaveBeenCalledWith("callViewTool", expect.objectContaining({ viewId: "vabc123", toolName: "view_echo", callId: "c1", source: "component" })));
    await waitFor(() => expect(posted.some((m) => m.id === "t1")).toBe(true));
    expect(posted.find((m) => m.id === "t1")?.result?.status).toBe("success");
  });

  it("ignores a frame message that never presented the issued capability", async () => {
    const request = vi.fn().mockImplementation((action: string) =>
      action === "getView" ? Promise.resolve(resolved()) : Promise.resolve({ type: "view.tool_result", viewId: "vabc123", callId: "c1", status: "success" }),
    );
    const { win } = await readyFrame(request);
    post(win, { jsonrpc: "2.0", id: "t1", method: "reverie/call-tool", capability: "guessed", params: { toolName: "view_echo", callId: "c1" } });
    await new Promise((r) => setTimeout(r, 25));
    expect(request).not.toHaveBeenCalledWith("callViewTool", expect.anything());
  });

  it("drops a late frame message after the view is torn down", async () => {
    const request = vi.fn().mockImplementation((action: string) =>
      action === "getView" ? Promise.resolve(resolved()) : Promise.resolve({ type: "view.tool_result", viewId: "vabc123", callId: "c1", status: "success" }),
    );
    const { win, posted, unmount } = await readyFrame(request);
    post(win, { jsonrpc: "2.0", id: "init", method: "ui/initialize", params: {} });
    await waitFor(() => expect(posted.length).toBeGreaterThan(0));
    const capability = String(posted[0].result?.capability ?? "");
    unmount();
    post(win, { jsonrpc: "2.0", id: "t1", method: "reverie/call-tool", capability, params: { toolName: "view_echo", callId: "c1", source: "user-gesture" } });
    await new Promise((r) => setTimeout(r, 25));
    expect(request).not.toHaveBeenCalledWith("callViewTool", expect.anything());
  });
});


describe("main-owned passive bridge closure", () => {
  const closed = (closedThrough: number, bridgeIncarnation = "owned-main") =>
    ({ type: "desktop.view-bridge-closed", bridgeIncarnation, closedThrough, reason: "restarted" });
  const stamped = (generation: number, bridgeIncarnation = "owned-main") => {
    const response = resolved({ interactionId: "retired-by-main" });
    return { ...response, view: { ...response.view, hostLifecycle: { bridgeIncarnation, generation } } };
  };
  const surface = (request: ReturnType<typeof vi.fn>) => {
    const handlers = new Set<(data: Record<string, unknown>) => void>();
    const onEvent = (c: (data: Record<string, unknown>) => void) => { handlers.add(c); return () => handlers.delete(c); };
    window.reverie = { request, onEvent } as unknown as typeof window.reverie;
    const emit = (wire: Record<string, unknown>) => {
      if (!handlers.size) throw new Error("No registered actual onEvent callback");
      act(() => { for (const fn of handlers) fn(wire); });
    };
    return { emit };
  };
  it("withdraws the displayed frame via trusted onEvent without a release, retry, or other IPC; explicit retry alone reloads", async () => {
    const request = vi.fn().mockResolvedValueOnce(stamped(1)).mockResolvedValueOnce(stamped(2)).mockResolvedValue({ type: "view.released" });
    const { emit } = surface(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    const original = await waitFor(() => { const frame=container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame; });
    emit(closed(99, "other-main"));
    emit({ type:"prompt.event", event:closed(1) });
    // Same string on the DOM is not trusted main/preload transport.
    act(() => window.dispatchEvent(new MessageEvent("message", { data:closed(1) })));
    expect(container.querySelector("iframe")).toBe(original);
    emit(closed(1));
    expect((await screen.findByRole("alert")).textContent).toContain("The view host closed");
    expect(container.querySelector("iframe")).toBeNull();
    expect(screen.getByText("Q3 bars.")).toBeTruthy();
    expect(request.mock.calls.map(([action])=>action)).toEqual(["getView"]);
    fireEvent.click(screen.getByRole("button",{name:"重试加载视图"}));
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    emit(closed(1));
    expect(container.querySelector("iframe")).toBeTruthy();
    expect(request.mock.calls.map(([action])=>action)).toEqual(["getView","getView"]);
  });
  it("does not mount when the trusted close arrives before the old read promise settles", async () => {
    let deliver!: (r: ReturnType<typeof stamped>) => void;
    const request = vi.fn().mockImplementationOnce(() => new Promise(res => { deliver=res; }));
    const { emit } = surface(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    await waitFor(() => expect(request).toHaveBeenCalledTimes(1));
    emit(closed(1));
    await act(async () => { deliver(stamped(1)); });
    expect((await screen.findByRole("alert")).textContent).toContain("The view host closed");
    expect(container.querySelector("iframe")).toBeNull();
    expect(request.mock.calls.map(([action])=>action)).toEqual(["getView"]);
  });
  it("keeps the current generation if the existing main callback receives only older closure notices", async () => {
    const request = vi.fn().mockResolvedValue(stamped(5));
    const { emit } = surface(request);
    const { container } = render(<InteractiveView segment={segment()} />);
    const original = await waitFor(() => { const frame=container.querySelector("iframe"); expect(frame).toBeTruthy(); return frame; });
    emit(closed(4)); emit(closed(2));
    expect(container.querySelector("iframe")).toBe(original);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(request.mock.calls.map(([action])=>action)).toEqual(["getView"]);
  });
});



describe("passive owner remount hold", () => {
  const closed = (closedThrough: number, bridgeIncarnation = "owned-hold") =>
    ({type:"desktop.view-bridge-closed",bridgeIncarnation,closedThrough,reason:"restarted"});
  const stamp=(generation:number,over:Partial<ResolvedViewRef>={})=>{
    const r=resolved({interactionId:"mock-prior-lease",...over});
    return {...r,view:{...r.view,hostLifecycle:{bridgeIncarnation:"owned-hold",generation}}};
  };
  function events(request: ReturnType<typeof vi.fn>){
    const subscribers=new Set<(e:Record<string,unknown>)=>void>();
    const onEvent=(s:(e:Record<string,unknown>)=>void)=>{subscribers.add(s);return ()=>subscribers.delete(s);};
    window.reverie={request,onEvent} as unknown as typeof window.reverie;
    return (e:Record<string,unknown>)=>act(()=>{for(const s of [...subscribers])s(e);});
  }
  const display=(key:"ours"|"elsewhere"|"neither")=><ViewPresentationProvider scope="project-test">
    {key==="ours" && <InteractiveView key="our-card" segment={segment()}/>}
    {key==="elsewhere" && <InteractiveView key="other-owner" segment={segment({sessionId:"other-session"})}/>}
  </ViewPresentationProvider>;
  const getView=(r:ReturnType<typeof vi.fn>)=>r.mock.calls.filter(([k])=>k==="getView");
  it("keeps the same withdrawn owner passive across real React remount and lets a different session load",async()=>{
    let seededReads = 0;
    const request=vi.fn((action:string,payload:{sessionId?:string})=>Promise.resolve(action==="getView"
      ? stamp(++seededReads===1?1:2,{sessionId:payload.sessionId}) : {type:"view.released"}));
    const emit=events(request);
    const ui=render(display("ours"));
    await waitFor(()=>expect(ui.container.querySelector("iframe")).toBeTruthy());
    emit(closed(1));
    await screen.findByRole("alert");
    await act(async()=>{ui.rerender(display("neither"));await Promise.resolve();});
    ui.rerender(display("ours"));
    await act(async()=>{await Promise.resolve();});
    expect(screen.getByRole("alert")).toBeTruthy();
    expect(ui.container.querySelector("iframe")).toBeNull();
    expect(getView(request)).toHaveLength(1);
    ui.rerender(display("elsewhere"));
    await waitFor(()=>expect(ui.container.querySelector("iframe")).toBeTruthy());
    expect(getView(request).map(([,p])=>p.sessionId)).toEqual(["sess-1","other-session"]);
    ui.rerender(display("ours"));
    await screen.findByRole("alert");
    expect(getView(request)).toHaveLength(2);
    fireEvent.click(screen.getByRole("button",{name:"重试加载视图"}));
    await waitFor(()=>expect(ui.container.querySelector("iframe")).toBeTruthy());
    expect(getView(request).map(([,p])=>p.sessionId)).toEqual(["sess-1","other-session","sess-1"]);
  });
  it("only offers an explicit host reread when its withdrawn card is expanded", async () => {
    let reads = 0;
    const request = vi.fn((action: string, _payload: unknown) => {
      if (action === "getView") {
        if (++reads === 1) return Promise.resolve(stamp(1));
        if (reads === 2) return Promise.resolve(stamp(2, { interactionId: "mock-reopened-lease" }));
      }
      if (action === "releaseView") return Promise.resolve({ type: "view.released" });
      return Promise.reject(new Error("Unexpected collapsed-retry fixture action: " + action));
    });
    const emit = events(request);
    const { container, unmount } = render(display("ours"));
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    emit(closed(1));
    expect((await screen.findByRole("alert")).textContent).toContain("The view host closed");

    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    await screen.findByRole("button", { name: "展开" });
    expect(screen.getByRole("alert").textContent).toContain("The view host closed");
    expect(container.querySelector("iframe")).toBeNull();
    expect(request.mock.calls.map(([action]) => action)).toEqual(["getView"]);
    expect(screen.queryByRole("button", { name: "重试加载视图" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "展开" }));
    const retry = await screen.findByRole("button", { name: "重试加载视图" });
    expect(screen.getByRole("alert").textContent).toContain("The view host closed");
    expect(request.mock.calls.map(([action]) => action)).toEqual(["getView"]);
    fireEvent.click(retry);
    await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
    expect(request.mock.calls.map(([action]) => action)).toEqual(["getView", "getView"]);
    expect(request.mock.calls[1]?.[1]).toEqual(request.mock.calls[0]?.[1]);
    unmount();
    expect(request.mock.calls.map(([action]) => action)).toEqual(["getView", "getView", "releaseView"]);
    expect(request.mock.calls[2]?.[1]).toEqual({ interactionId: "mock-reopened-lease" });
  });
  it("holds a pending-rejection owner after closure through collapse and visibility changes",async()=>{
    let reject!: (e:Error)=>void;
    const request=vi.fn().mockImplementationOnce(()=>new Promise((_r,j)=>reject=j)).mockResolvedValue(stamp(2));
    const emit=events(request);
    render(display("ours"));
    await waitFor(()=>expect(getView(request)).toHaveLength(1));
    emit(closed(1));
    await act(async()=>{reject(new Error("Owned bridge closed"));});
    await screen.findByRole("alert");
    fireEvent.click(screen.getByRole("button",{name:"收起"}));
    fireEvent.click(await screen.findByRole("button",{name:"展开"}));
    await act(async()=>{await Promise.resolve();});
    expect(getView(request)).toHaveLength(1);
    expect(screen.getByRole("alert")).toBeTruthy();
    fireEvent.click(screen.getByRole("button",{name:"重试加载视图"}));
    await waitFor(()=>expect(getView(request)).toHaveLength(2));
  });
  it("does not release a late-success lease after the trusted closure when old card is no longer hosted",async()=>{
    let finish!: (r:ReturnType<typeof stamp>)=>void;
    const request=vi.fn().mockImplementationOnce(()=>new Promise(r=>finish=r)).mockResolvedValue({type:"view.released"});
    const emit=events(request);
    const ui=render(display("ours"));
    await waitFor(()=>expect(getView(request)).toHaveLength(1));
    emit(closed(1));
    await act(async()=>{ui.rerender(display("neither"));await Promise.resolve();});
    await act(async()=>{finish(stamp(1));});
    expect(request.mock.calls).toEqual([["getView",{sessionId:"sess-1",viewId:"vabc123",revision:1}]]);
  });
});



describe("passive pending close before visibility update", () => {
  it("does not create a replacement read by reopening while the old response is still pending", async()=>{
    let reject!: (e:Error)=>void;
    const subscribers=new Set<(v:Record<string,unknown>)=>void>();
    const request=vi.fn().mockImplementationOnce(()=>new Promise((_r,j)=>reject=j)).mockResolvedValue(resolved());
    window.reverie={request,onEvent:(cb:(v:Record<string,unknown>)=>void)=>{subscribers.add(cb);return ()=>subscribers.delete(cb);}} as unknown as typeof window.reverie;
    render(<ViewPresentationProvider scope="same-project"><InteractiveView segment={segment()}/></ViewPresentationProvider>);
    await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
    act(()=>{for (const dispatch of subscribers) dispatch({type:"desktop.view-bridge-closed",bridgeIncarnation:"owned-pending",closedThrough:1,reason:"exited"});});
    fireEvent.click(screen.getByRole("button",{name:"收起"}));
    fireEvent.click(await screen.findByRole("button",{name:"展开"}));
    await act(async()=>{await Promise.resolve();});
    expect(request.mock.calls.map(([name])=>name)).toEqual(["getView"]);
    await act(async()=>{reject(new Error("Owned child closed"));});
    expect((await screen.findByRole("alert")).textContent).toContain("The view host closed");
    expect(request.mock.calls.map(([name])=>name)).toEqual(["getView"]);
  });
});



describe("passive window owner across project switches", () => {
  it("remembers the A cutoff while B owns the same IDs, then keeps A passive until explicit Retry", async () => {
    const listeners = new Set<(ev:Record<string,unknown>)=>void>();
    let reads = 0;
    const request = vi.fn(async(action:string, _payload:unknown) => {
      if (action==="releaseView") return {type:"view.released"};
      if (action!=="getView") throw Error("Unexpected test IPC: "+action);
      const generation=++reads;
      const reply=resolved({interactionId:"fixture-"+generation});
      return {...reply,view:{...reply.view,summary:"fixture-"+generation,hostLifecycle:{bridgeIncarnation:"one-owned-window",generation}}};
    });
    const onEvent=(listener:(ev:Record<string,unknown>)=>void)=>{
      listeners.add(listener); return ()=>listeners.delete(listener);
    };
    window.reverie={request,onEvent} as unknown as typeof window.reverie;
    const appScope=(projectRoot:string)=><ViewPresentationProvider scope={projectRoot}>
      <InteractiveView segment={segment()} />
    </ViewPresentationProvider>;
    const ui=render(appScope("C:/synthetic-a"));
    await waitFor(()=>expect(ui.container.querySelector("iframe")).toBeTruthy());
    expect(ui.container.querySelector(".interactive-view-anchor")?.getAttribute("data-view-key")).toContain("C:/synthetic-a:");
    const originalSubscriptions=[...listeners];
    expect(originalSubscriptions.length).toBeGreaterThan(0);
    await act(async()=>{ui.rerender(appScope("C:/synthetic-b")); await Promise.resolve();});
    await waitFor(()=>expect(reads).toBe(2));
    expect([...listeners]).toEqual(originalSubscriptions);
    const partB=await waitFor(()=>{
      const anchor=ui.container.querySelector(".interactive-view-anchor[data-view-key^='C:/synthetic-b:']");
      expect(anchor?.querySelector("iframe")).toBeTruthy();return anchor?.querySelector("iframe");
    });
    act(()=>{for(const fn of [...listeners]) fn({type:"desktop.view-bridge-closed",bridgeIncarnation:"one-owned-window",closedThrough:1,reason:"restarted"});});
    expect(ui.container.querySelector("iframe")).toBe(partB);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(reads).toBe(2);
    await act(async()=>{ui.rerender(appScope("C:/synthetic-a")); await Promise.resolve();});
    expect(reads).toBe(2);
    expect((await screen.findByRole("alert")).textContent).toContain("The view host closed");
    expect(ui.container.querySelector("iframe")).toBeNull();
    expect(screen.getByText("Q3 bars.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button",{name:"重试加载视图"}));
    await waitFor(()=>expect(reads).toBe(3));
    await waitFor(()=>expect(ui.container.querySelector("iframe")).toBeTruthy());
    expect(request.mock.calls.filter(([action])=>action==="getView").map(([,payload])=>payload))
      .toEqual(Array(3).fill({sessionId:"sess-1",viewId:"vabc123",revision:1}));
  });
});
it.each([["A","B"],["B","A"]])("keeps transfer focus on new presentation: %s before %s", async (first, second) => {
  Element.prototype.moveBefore = function (node, child) { this.insertBefore(node, child); };
  const request = vi.fn(async (action: string, data: { viewId: string }) => action === "getView"
    ? resolved({ viewId: data.viewId, title: data.viewId, interactionId: "lease-"+data.viewId,
      url: "reverie-view://sess-1/"+data.viewId+"/1/index.html" }) : undefined);
  stubReverie(request);
  const { container } = render(<ViewPresentationProvider>
    {[first,second].map(id => <InteractiveView key={id} segment={segment({viewId:id,title:id})}/>)}
    <PresentationSlots />
  </ViewPresentationProvider>);
  await waitFor(() => expect(container.querySelectorAll("iframe")).toHaveLength(2));
  const pick = (id: string) => screen.getByRole("region", {name:id})
    .querySelector<HTMLButtonElement>("[data-view-mode=pip]")!;
  pick("A").focus(); fireEvent.click(pick("A"));
  expect(document.activeElement?.closest("section")?.getAttribute("aria-label")).toBe("A");
  pick("B").focus(); fireEvent.click(pick("B"));
  expect(document.querySelector(".view-pip-slot section")?.getAttribute("aria-label")).toBe("B");
  expect(document.activeElement?.getAttribute("data-view-mode")).toBe("inline");
  expect(document.activeElement?.closest("section")?.getAttribute("aria-label")).toBe("B");
  expect(request.mock.calls.filter(([action]) => action === "getView")).toHaveLength(2);
});
