import { EventEmitter } from "node:events";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BrowserWindow, Session } from "electron";
import type { BrowserAction, BrowserRequest } from "../src/generated/core-types";
import { BROWSER_PROTOCOL } from "./browser-policy";

const mocks = vi.hoisted(() => ({ views: [] as unknown[], defaultSession: {}, load: undefined as undefined | ((url: string) => Promise<void>), command: undefined as undefined | ((method: string, params: unknown) => Promise<unknown>) }));
vi.mock("electron", async () => {
  const { EventEmitter } = await import("node:events");
  class Debugger extends EventEmitter {
    attached = false;
    attach() { this.attached = true; }
    isAttached() { return this.attached; }
    detach() { this.attached = false; this.emit("detach", {}, "requested"); }
    sendCommand(method: string, params?: unknown) { return mocks.command ? mocks.command(method, params) : Promise.resolve({}); }
  }
  class Contents extends EventEmitter {
    navigationHistory = { canGoBack: () => false, canGoForward: () => false };
    debugger = new Debugger();
    url = "about:blank"; title = "Fixture"; destroyed = false;
    windowOpen = undefined as undefined | (() => { action: string });
    async loadURL(url: string) { this.emit("did-start-navigation", { url }); await mocks.load?.(url); if (this.destroyed) throw new Error("Destroyed"); this.url = url; this.emit("did-frame-navigate", {}, url); }
    getURL() { return this.url; }
    getTitle() { return this.title; }
    isLoading() { return false; }
    isDestroyed() { return this.destroyed; }
    setWindowOpenHandler(handler: () => { action: string }) { this.windowOpen = handler; }
    close() { this.destroyed = true; this.emit("destroyed"); }
  }
  class WebContentsView {
    webContents = new Contents(); visible = false; bounds = {};
    constructor(readonly options: unknown) { mocks.views.push(this); }
    setBounds(bounds: unknown) { this.bounds = bounds; }
    setVisible(visible: boolean) { this.visible = visible; }
  }
  return { WebContentsView, session: { defaultSession: mocks.defaultSession } };
});
import { BrowserHost } from "./browser-host";

function deferred<T>() { let resolve!: (value: T) => void; const promise = new Promise<T>(r => { resolve = r; }); return { promise, resolve }; }
interface FakeView { options: { webPreferences: Record<string, unknown> }; visible: boolean; webContents: EventEmitter & { url: string; destroyed: boolean; debugger: EventEmitter; windowOpen(): { action: string } } }
const hosts: BrowserHost[] = [];
function fixture(resolveSession?: () => Session | Promise<Session>) {
  const parent = new EventEmitter() as EventEmitter & { isDestroyed(): boolean; getContentSize(): number[]; contentView: { addChildView: ReturnType<typeof vi.fn>; removeChildView: ReturnType<typeof vi.fn> } };
  parent.isDestroyed = () => false; parent.getContentSize = () => [800, 600]; parent.contentView = { addChildView: vi.fn(), removeChildView: vi.fn() };
  const guestSession = { setPermissionCheckHandler: vi.fn(), setPermissionRequestHandler: vi.fn(), setDevicePermissionHandler: vi.fn(), setDisplayMediaRequestHandler: vi.fn(), setBluetoothPairingHandler: vi.fn(), on: vi.fn(), webRequest: { onBeforeRequest: vi.fn() } };
  const onInvalidated = vi.fn(); const onChanged = vi.fn();
  const host = new BrowserHost({ parent: parent as unknown as BrowserWindow, host: { host_id: "host-1", generation: "generation-1" }, resolveSession: resolveSession ?? (() => guestSession as unknown as Session), onInvalidated, onChanged });
  hosts.push(host);
  return { host, parent, guestSession, onInvalidated, onChanged };
}
function request(action: BrowserAction = { action: "list" }, overrides: Partial<BrowserRequest> = {}): BrowserRequest {
  return { protocol: BROWSER_PROTOCOL, request_id: `request-${crypto.randomUUID()}`, host: { host_id: "host-1", generation: "generation-1" },
    scope: { project_root: path.resolve("."), session_id: "session-1", run_id: "run-1" }, profile: { mode: "ephemeral", profile_id: "profile-1" }, action, ...overrides };
}
function view(): FakeView { return mocks.views[mocks.views.length - 1] as FakeView; }
afterEach(async () => { for (const host of hosts.splice(0)) await host.dispose(); mocks.views.length = 0; mocks.load = undefined; mocks.command = undefined; });

describe("Electron browser host lifecycle", () => {
  it("lazily creates isolated guests and applies deny-by-default permissions", async () => {
    const { host, guestSession } = fixture();
    expect(mocks.views).toHaveLength(0);
    expect((await host.receive(request())).outcome).toEqual({ status: "completed", result: { type: "listed", tabs: [] } });
    const result = await host.receive(request({ action: "open", url: "https://example.invalid/?token=hidden#private" }));
    expect(result.outcome.status).toBe("completed");
    expect(view().options.webPreferences).toMatchObject({ show: true, sandbox: true, contextIsolation: true, nodeIntegration: false, nodeIntegrationInWorker: false, nodeIntegrationInSubFrames: false, webviewTag: false, webSecurity: true });
    expect(view().options.webPreferences).not.toHaveProperty("preload");
    expect(view().webContents.windowOpen()).toEqual({ action: "deny" });
    expect(guestSession.setPermissionCheckHandler.mock.calls[0][0]()).toBe(false);
    const reply = vi.fn(); guestSession.setPermissionRequestHandler.mock.calls[0][0]({}, "media", reply); expect(reply).toHaveBeenCalledWith(false);
    const preventDefault = vi.fn(); guestSession.on.mock.calls[0][1]({ preventDefault }); expect(preventDefault).toHaveBeenCalledOnce();
    const networkDecision = vi.fn();
    guestSession.webRequest.onBeforeRequest.mock.calls[0][0]({webContentsId: 1},networkDecision);
    expect(networkDecision).toHaveBeenCalledWith({});
    expect(host.state().tabs[0].tab.url).toBe("https://example.invalid/");
  });

  it("does not start a POST download with an unnegotiated adapter", async () => {
    const { host } = fixture();
    const result = await host.receive(request({action:"download_post",target:{tab_id:"tab-1",observation_id:"snapshot",revision:1},
      element_id:"export",origin:"https://fixture.test",url:"https://fixture.test/export",path:path.resolve("stage.bin")}));
    expect(result.outcome).toMatchObject({status:"failed",delivery:"not_started"});
    expect(mocks.views).toHaveLength(0);
  });

  it("binds tabs to the full ownership and explicit profile tuple", async () => {
    const { host } = fixture(); await host.receive(request({ action: "open", url: "about:blank" }));
    for (const overrides of [
      { scope: { ...request().scope, session_id: "other" } }, { scope: { ...request().scope, run_id: "other" } },
      { scope: { ...request().scope, project_root: path.resolve("..") } }, { profile: { mode: "persistent" as const, profile_id: "profile-1" } },
      { profile: { mode: "ephemeral" as const, profile_id: "other" } },
    ]) expect((await host.receive(request({ action: "list" }, overrides))).outcome).toEqual({ status: "completed", result: { type: "listed", tabs: [] } });
    const listed = await host.receive(request()); expect(listed.outcome.status === "completed" && listed.outcome.result.type === "listed" && listed.outcome.result.tabs).toHaveLength(1);
  });

  it("rejects mismatched hosts and the application's default Session before opening pages", async () => {
    const { host } = fixture(() => mocks.defaultSession as Session);
    expect((await host.receive(request({ action: "open", url: "about:blank" }))).outcome).toEqual({ status: "failed", delivery: "not_started" });
    expect((await host.receive(request({ action: "open", url: "about:blank" }, { host: { host_id: "host-1", generation: "wrong" } }))).outcome).toEqual({ status: "failed", delivery: "not_started" });
    expect(mocks.views).toHaveLength(0);
  });

  it("cancels before dispatch without creating guests or resolving profile storage", async () => {
    const resolveSession = vi.fn(); const { host } = fixture(resolveSession);
    const input = request({ action: "open", url: "about:blank" }); const pending = host.receive(input); host.cancel(input.request_id);
    expect((await pending).outcome).toEqual({ status: "failed", delivery: "not_started" });
    expect(resolveSession).not.toHaveBeenCalled(); expect(mocks.views).toHaveLength(0);
  });

  it("reports unknown after delivery begins and quarantines the owner until the native call settles", async () => {
    const loading = deferred<void>(), entered = deferred<void>(); mocks.load = async () => { entered.resolve(); await loading.promise; };
    const { host } = fixture(); const input = request({ action: "open", url: "https://example.invalid/" }); const pending = host.receive(input);
    await entered.promise; host.cancel(input.request_id);
    expect((await pending).outcome).toEqual({ status: "failed", delivery: "unknown" });
    expect((await host.receive(request())).outcome).toEqual({ status: "failed", delivery: "not_started" });
    expect(host.state().busy).toBe(1);
    loading.resolve(); await vi.waitFor(() => expect(host.state().busy).toBe(0));
    expect(view().webContents.destroyed).toBe(true); expect(host.state().tabs).toHaveLength(0);
  });

  it("stops only the pending open on cancellation and keeps the existing visible tab", async () => {
    const { host } = fixture();
    await host.receive(request({ action: "open", url: "about:blank" }));
    const previous = view(), previousTab = host.state().tabs[0].tab;
    host.setVisible(true, previousTab.tab_id);
    const previousStop = vi.fn();
    Object.assign(previous.webContents, { stop: previousStop });

    const loading = deferred<void>(), entered = deferred<void>();
    mocks.load = vi.fn(async () => { entered.resolve(); await loading.promise; });
    const opening = request({ action: "open", url: "https://example.invalid/slow" });
    const pending = host.receive(opening);
    await entered.promise;
    const next = view(), stop = vi.fn(() => loading.resolve());
    Object.assign(next.webContents, { stop });
    try {
      host.cancel(opening.request_id);
      host.cancel(opening.request_id);
      expect((await pending).outcome).toEqual({ status: "failed", delivery: "unknown" });
      expect(stop).toHaveBeenCalledOnce();
      expect(previousStop).not.toHaveBeenCalled();
      await vi.waitFor(() => expect(host.state().busy).toBe(0));
      expect(next.webContents.destroyed).toBe(true);
      expect(previous.visible).toBe(true);
      expect(previous.webContents.destroyed).toBe(false);
      expect((await host.receive(request())).outcome).toEqual({ status: "completed", result: { type: "listed", tabs: [previousTab] } });
      expect(mocks.load).toHaveBeenCalledOnce();
    } finally { loading.resolve(); }
  });

  it("retires only the crashed renderer, notifies closure once, and rejects its old tab", async () => {
    const { host, parent, onInvalidated } = fixture();
    await host.receive(request({ action: "open", url: "about:blank" }));
    const survivor = view(), active = host.state().tabs[0].tab;
    host.setVisible(true, active.tab_id);
    await host.receive(request({ action: "open", url: "https://example.invalid/second" }));
    const crashed = view(), lost = host.state().tabs[1].tab;

    crashed.webContents.emit("render-process-gone", {}, { reason: "crashed" });
    expect(crashed.webContents.destroyed).toBe(true);
    expect(crashed.webContents.eventNames()).toEqual([]);
    expect(crashed.webContents.debugger.eventNames()).toEqual([]);
    expect(parent.contentView.removeChildView).toHaveBeenCalledExactlyOnceWith(crashed);
    expect((await host.receive(request({ action: "observe", tab_id: lost.tab_id }))).outcome).toEqual({ status: "failed", delivery: "not_started" });
    expect(onInvalidated).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      tab_id: lost.tab_id, revision: lost.revision + 1, closed: true,
    }));
    expect(host.state().tabs.map(item => item.tab)).toEqual([active]);
    expect(survivor.visible).toBe(true);
    expect(survivor.webContents.destroyed).toBe(false);
    expect(mocks.views).toHaveLength(2);
  });

  it("does not replay an open interrupted by renderer loss or release its owner early", async () => {
    const { host, onInvalidated } = fixture();
    const loading = deferred<void>(), entered = deferred<void>();
    mocks.load = vi.fn(async () => { entered.resolve(); await loading.promise; });
    const pending = host.receive(request({ action: "open", url: "https://example.invalid/loading" }));
    await entered.promise;
    try {
      view().webContents.emit("render-process-gone", {}, { reason: "crashed" });
      expect((await pending).outcome).toEqual({ status: "failed", delivery: "unknown" });
      expect(host.state().tabs).toHaveLength(0);
      expect(host.state().busy).toBe(1);
      expect((await host.receive(request())).outcome).toEqual({ status: "failed", delivery: "not_started" });
    } finally { loading.resolve(); }
    await vi.waitFor(() => expect(host.state().busy).toBe(0));
    expect(onInvalidated).not.toHaveBeenCalled(); // The failed open never advertised a tab.
    expect(mocks.load).toHaveBeenCalledOnce();
    expect(mocks.views).toHaveLength(1);
  });

  it("unlocks another tab of the same run when closing a pending sidebar reload", async () => {
    const { host } = fixture();
    await host.receive(request({ action: "open", url: "http://127.0.0.1/first" }));
    const first = view().webContents, firstId = host.state().tabs[0].tab.tab_id;
    await host.receive(request({ action: "open", url: "http://127.0.0.1/second" }));
    const second = view().webContents, secondId = host.state().tabs[1].tab.tab_id;
    const reload = vi.fn(), stopFirst = vi.fn(), stopSecond = vi.fn();
    Object.assign(first, {
      isLoadingMainFrame: () => false,
      navigationHistory: {
        canGoBack: () => false, canGoForward: () => false, getActiveIndex: () => 0,
        getEntryAtIndex: () => ({ url: first.url }),
      },
      reload, stop: stopFirst,
      // An Electron guest can be destroyed after its listeners were removed.
      close: () => queueMicrotask(() => { first.destroyed = true; first.emit("destroyed"); }),
    });
    Object.assign(second, { stop: stopSecond });
    vi.useFakeTimers();
    const pending = host.navigateTab(firstId, "reload").catch(error => error);
    try {
      expect(reload).toHaveBeenCalledOnce();
      expect(host.state().tabs.find(tab => tab.tab.tab_id === secondId)?.busy).toBe(true);
      host.closeTab(firstId);
      await vi.advanceTimersByTimeAsync(0);
      expect(first.destroyed).toBe(true);
      expect(host.state().tabs.map(tab => [tab.tab.tab_id, tab.busy])).toEqual([[secondId, false]]);
      expect(await pending).toMatchObject({ message: "Browser navigation did not complete." });
      expect(stopFirst).toHaveBeenCalledOnce();
      expect(stopSecond).not.toHaveBeenCalled();
      expect(second.destroyed).toBe(false);
      expect(first.eventNames()).toEqual([]);
    } finally {
      await vi.advanceTimersByTimeAsync(45_000);
      await pending;
      vi.useRealTimers();
    }
  });

  it("moves stable list results without needless revision changes and invalidates resized views", async () => {
    const { host, onInvalidated } = fixture(); await host.receive(request({ action: "open", url: "about:blank" }));
    const first = host.state().tabs[0].tab.revision; await host.receive(request()); await host.receive(request());
    expect(host.state().tabs[0].tab.revision).toBe(first);
    host.setBounds({ x: 10, y: 20, width: 640, height: 480 });
    await host.receive(request()); expect(onInvalidated).toHaveBeenCalledOnce(); expect(host.state().tabs[0].tab.revision).toBeGreaterThan(first);
    expect(() => host.setBounds({ x: -1, y: 0, width: 640, height: 480 })).toThrow();
  });

  it("waits for cancelled native browser work to settle before disposal completes", async () => {
    const loading = deferred<void>(), entered = deferred<void>();
    mocks.load = async () => { entered.resolve(); await loading.promise; };
    const { host } = fixture();
    const opening = request({ action: "open", url: "https://example.invalid/loading" });
    const pending = host.receive(opening);
    await entered.promise;
    host.cancel(opening.request_id);
    expect((await pending).outcome).toEqual({ status: "failed", delivery: "unknown" });
    let disposed = false;
    const disposal = host.dispose().then(() => { disposed = true; });
    await Promise.resolve();
    expect(disposed).toBe(false);
    loading.resolve();
    await disposal;
    expect(disposed).toBe(true);
    expect(host.state().busy).toBe(0);
  });
  it("closes every guest rather than only removing its view and releases listeners", async () => {
    const { host, parent } = fixture(); await host.receive(request({ action: "open", url: "about:blank" })); const first = view();
    await host.receive(request({ action: "open", url: "about:blank" })); const second = view();
    host.setVisible(true, host.state().tabs[0].tab.tab_id); expect(first.visible).toBe(true); expect(second.visible).toBe(false);
    await host.dispose();
    expect(first.webContents.destroyed).toBe(true); expect(second.webContents.destroyed).toBe(true);
    expect(parent.contentView.removeChildView).toHaveBeenCalledTimes(2); expect(first.webContents.eventNames()).toEqual([]); expect(second.webContents.debugger.eventNames()).toEqual([]);
    expect((await host.receive(request())).outcome).toEqual({ status: "failed", delivery: "not_started" });
  });

  it("blocks dangerous navigations and retires a detached debugger without reloading", async () => {
    const { host } = fixture(); await host.receive(request({ action: "open", url: "about:blank" }));
    for (const name of ["will-frame-navigate", "will-navigate", "will-redirect"]) { const preventDefault = vi.fn(); view().webContents.emit(name, { url: "file:///C:/secret", preventDefault }); expect(preventDefault).toHaveBeenCalledOnce(); }
    view().webContents.debugger.emit("detach", {}, "DevTools");
    expect(host.state().tabs[0].available).toBe(false);
    expect((await host.receive(request())).outcome).toEqual({ status: "completed", result: { type: "listed", tabs: [] } });
    expect(mocks.views).toHaveLength(1);
  });
});
