import { EventEmitter } from "node:events";
import { describe, expect, it, vi } from "vitest";
import type { WebContents } from "electron";
vi.mock("electron", () => ({}));
import { navigateHistory, navigateTo } from "./browser-page";

function fixture() {
  const contents = Object.assign(new EventEmitter(), {
    navigationHistory: {getActiveIndex:()=>1,getEntryAtIndex:()=>({url:"https://fixture.test/"}),goToOffset:vi.fn()},
    isLoadingMainFrame:()=>false,getURL:()=>"https://fixture.test/",stop:vi.fn(),
    reload:vi.fn(),loadURL:vi.fn((_url:string)=>new Promise<void>((_resolve,reject)=>{
      contents.stop.mockImplementation(()=>reject(new Error("ERR_ABORTED")));
    })),
  });
  return contents;
}

describe("owned browser navigation cancellation",()=>{
  it("stops an in-flight navigation and removes its cancellation listener",async()=>{
    const c=fixture(),abort=new AbortController(),begin=vi.fn();
    const pending=navigateTo(c as unknown as WebContents,"https://fixture.test/slow",begin,abort.signal);
    abort.abort();await expect(pending).rejects.toThrow();
    expect(begin).toHaveBeenCalledOnce();expect(c.stop).toHaveBeenCalledOnce();
    abort.abort();expect(c.stop).toHaveBeenCalledOnce();
  });
  it("stops a pending history traversal and releases all listeners",async()=>{
    const c=fixture(),abort=new AbortController();
    const pending=navigateHistory(c as unknown as WebContents,"back",()=>{},abort.signal);
    abort.abort();await expect(pending).rejects.toThrow();
    expect(c.stop).toHaveBeenCalledOnce();expect(c.eventNames()).toEqual([]);
  });
  it("does not dispatch an already cancelled navigation",async()=>{
    const c=fixture(),abort=new AbortController(),begin=vi.fn();abort.abort();
    await expect(navigateTo(c as unknown as WebContents,"https://fixture.test/",begin,abort.signal)).rejects.toThrow();
    expect(c.loadURL).not.toHaveBeenCalled();expect(begin).not.toHaveBeenCalled();expect(c.stop).not.toHaveBeenCalled();
  });
});

describe("browser history deadlines", () => {
  it.each(["reload", "back", "forward"] as const)("stops %s at its deadline and releases the listeners", async action => {
    vi.useFakeTimers();
    try {
      const c = fixture(), controller = new AbortController();
      const pending = navigateHistory(c as unknown as WebContents, action, () => {}, controller.signal);
      const failed = expect(pending).rejects.toThrow("Browser navigation did not complete.");
      vi.advanceTimersByTime(44999);
      expect(c.stop).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      await failed;
      expect(c.stop).toHaveBeenCalledOnce();
      expect(c.eventNames()).toEqual([]);
      controller.abort();
      expect(c.stop).toHaveBeenCalledOnce();
    } finally { vi.useRealTimers(); }
  });

  it("does not turn a cancelled reload into success on a synchronous completion event", async () => {
    const c = fixture(), controller = new AbortController();
    c.stop.mockImplementation(() => c.emit("did-finish-load"));
    const pending = navigateHistory(c as unknown as WebContents, "reload", () => {}, controller.signal);
    controller.abort();
    await expect(pending).rejects.toThrow("Browser navigation did not complete.");
    expect(c.eventNames()).toEqual([]);
    expect(c.stop).toHaveBeenCalledOnce();
  });

  it("leaves a later navigation alone after a successful reload", async () => {
    vi.useFakeTimers();
    try {
      const c = fixture(), controller = new AbortController();
      const pending = navigateHistory(c as unknown as WebContents, "reload", () => {}, controller.signal);
      c.emit("did-finish-load");
      await pending;
      controller.abort();
      vi.advanceTimersByTime(45000);
      expect(c.stop).not.toHaveBeenCalled();
      expect(c.eventNames()).toEqual([]);
    } finally { vi.useRealTimers(); }
  });
});
