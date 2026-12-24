import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { mkdtempSync, readdirSync, rmdirSync, unlinkSync, watch, writeFileSync, type FSWatcher } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Session, WebContents } from "electron";
import { describe, expect, it, vi } from "vitest";
vi.mock("electron", () => ({}));
vi.mock("node:fs", async importOriginal => {
  const actual = await importOriginal<typeof import("node:fs")>();
  return { ...actual, watch: vi.fn(actual.watch) };
});
import { configureBrowserDownloads, downloadBlob, downloadPost } from "./browser-download";

const url = "https://fixture.test/export";
const destination = () => join(tmpdir(), "reverie-post-" + randomUUID());

function fixture() {
  const onBeforeRequest = vi.fn();
  const session = Object.assign(new EventEmitter(), { webRequest: { onBeforeRequest } });
  configureBrowserDownloads(session as unknown as Session);
  const contents = Object.assign(new EventEmitter(), {
    id: 42, session, stop: vi.fn(), isDestroyed: () => false,
    getURL: () => "https://fixture.test/", isLoadingMainFrame: vi.fn(() => false),
  });
  const submit = () => {
    contents.isLoadingMainFrame.mockReturnValue(true);
    contents.emit("did-start-navigation", { isMainFrame: true, isSameDocument: false, url });
  };
  const send = () => {
    const reply = vi.fn();
    onBeforeRequest.mock.calls[0][0]({ method: "POST", resourceType: "mainFrame", url, webContentsId: contents.id }, reply);
    return reply.mock.calls[0][0];
  };
  const run = (signal: AbortSignal, dispatch: () => Promise<void>) =>
    downloadPost(contents as unknown as WebContents, url, destination(), signal, dispatch);
  return { contents, submit, send, run };
}

describe("reviewed POST cancellation before response headers", () => {

  it.each([200, 422])("settles when the approved POST commits an ordinary HTML response (%s)", async status => {
    const { contents, submit, send, run } = fixture();
    const controller = new AbortController();
    const waiting = new Error("Fixture fallback: the completed document left the download pending.");
    await expect(run(controller.signal, async () => {
      submit();
      expect(send()).toEqual({ cancel: false });
      contents.emit("did-navigate", {}, url, status, "");
      // End a broken fixture immediately rather than wait for the production 30s deadline.
      queueMicrotask(() => controller.abort(waiting));
    })).rejects.toThrow(/returned a page instead of a download/i);
    expect(contents.stop).not.toHaveBeenCalled();
    expect(contents.eventNames()).toEqual([]);
    expect(send()).toEqual({});
  });

  it("stops only the submitted navigation with the guard held through stop", async () => {
    const { contents, submit, send, run } = fixture();
    const controller = new AbortController();
    const duringStop = vi.fn();
    contents.stop.mockImplementation(() => duringStop(send()));
    await expect(run(controller.signal, async () => {
      submit();
      expect(send()).toEqual({ cancel: false });
      controller.abort();
      controller.abort();
    })).rejects.toThrow(/aborted/i);
    expect(duringStop).toHaveBeenCalledWith({ cancel: true });
    expect(contents.stop).toHaveBeenCalledOnce();
    expect(contents.eventNames()).toEqual([]);
    expect(send()).toEqual({});
  });

  it.each(["same URL", "other URL"])("never stops a replacement navigation (%s)", async kind => {
    const { contents, submit, send, run } = fixture();
    const controller = new AbortController();
    await expect(run(controller.signal, async () => {
      submit();
      expect(send()).toEqual({ cancel: false });
      contents.emit("did-start-navigation", {
        isMainFrame: true, isSameDocument: false, url: kind === "same URL" ? url : "https://fixture.test/next",
      });
      expect(send()).toEqual({ cancel: true });
      controller.abort();
    })).rejects.toThrow(/aborted/i);
    expect(contents.stop).not.toHaveBeenCalled();
    expect(contents.eventNames()).toEqual([]);
    expect(send()).toEqual({});
  });

  it("does not stop a matching navigation before its request is authorized", async () => {
    const { contents, submit, run } = fixture();
    const controller = new AbortController();
    await expect(run(controller.signal, async () => {
      submit();
      controller.abort();
    })).rejects.toThrow(/aborted/i);
    expect(contents.stop).not.toHaveBeenCalled();
    expect(contents.eventNames()).toEqual([]);
  });

  it("settles once and unlocks the guest even if stop throws during teardown", async () => {
    const { contents, submit, send, run } = fixture();
    const controller = new AbortController();
    contents.stop.mockImplementation(() => { throw new Error("Guest gone"); });
    await expect(run(controller.signal, async () => {
      submit();
      expect(send()).toEqual({ cancel: false });
      controller.abort();
    })).rejects.toThrow(/aborted/i);
    expect(contents.stop).toHaveBeenCalledOnce();
    expect(contents.eventNames()).toEqual([]);
    expect(send()).toEqual({});
  });
});

describe("native Blob stage ownership", () => {
  it.skipIf(process.platform !== "win32")("protects the original private stage from late Windows writes after native cancellation", async () => {
    const arena = mkdtempSync(join(tmpdir(), "reverie-native-blob-"));
    const staged = join(arena, "download"), blob = "blob:https://fixture.test/local";
    const controller = new AbortController();
    const { contents } = fixture();
    const cancel = vi.fn();
    const fakeWatcher = Object.assign(new EventEmitter(), { close: vi.fn() });
    let activity!: (kind: string, name: string) => void;
    let isWatched!: () => void;
    const watching = new Promise<void>(resolve => { isWatched = resolve; });
    vi.mocked(watch).mockImplementationOnce(((_dir: string, _options: unknown, callback: typeof activity) => {
      activity = callback;
      isWatched();
      return fakeWatcher as unknown as FSWatcher;
    }) as typeof watch);
    vi.useFakeTimers();
    const item = Object.assign(new EventEmitter(), {
      getURL: () => blob, getURLChain: () => [blob], getReceivedBytes: () => 0,
      cancel, setSavePath: vi.fn<(file: string) => void>(),
    });
    let notified!: () => void;
    const started = new Promise<void>(resolve => { notified = resolve; });
    const sendBlob = vi.fn(() => {
      contents.session.emit("will-download", { preventDefault: vi.fn() }, item, contents);
      notified();
    });
    Object.assign(contents, { downloadURL: sendBlob });
    const work = downloadBlob(contents as unknown as WebContents, blob, staged, controller.signal, () => {});
    const outcome = work.catch(error => error);
    let retainedContents: string[];
    let stateDuringAbort: string[];
    try {
      await Promise.race([started, outcome]);
      expect(sendBlob).toHaveBeenCalledOnce();
      const [file] = item.setSavePath.mock.calls[0];
      const part = file.slice(arena.length + 1);
      retainedContents = readdirSync(arena);
      writeFileSync(join(arena, "unrelated"), "unrelated", { flag: "wx" });
      controller.abort();
      expect(cancel).toHaveBeenCalledOnce();
      stateDuringAbort = readdirSync(arena);
      item.emit("done", {}, "cancelled");
      // A native write task may run after DownloadItem's done notification.
      await watching;
      await vi.advanceTimersByTimeAsync(90);
      expect(readdirSync(arena).sort()).toEqual([part + ".active", "unrelated"].sort());
      writeFileSync(file, "owned late temporary bytes", { flag: "wx" });
      activity("rename", part);
      await vi.advanceTimersByTimeAsync(160);
      expect(readdirSync(arena)).toContain(part + ".active");
      // Further events reset the quiet timer, but not the absolute cap.
      activity("change", part);
      await vi.advanceTimersByTimeAsync(150);
      activity("change", part);
      expect(fakeWatcher.close).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(26);
      expect(fakeWatcher.close).toHaveBeenCalledOnce();
      await expect(outcome).resolves.toBeInstanceOf(Error);
      expect(retainedContents).toEqual([part + ".active"]);
      expect(stateDuringAbort.sort()).toEqual([part + ".active", "unrelated"].sort());
      expect(readdirSync(arena)).toEqual(["unrelated"]);
    } finally {
      controller.abort();
      item.emit("done", {}, "cancelled");
      await vi.advanceTimersByTimeAsync(500);
      await outcome;
      vi.useRealTimers();
      // Leave the evidence on failure rather than recursively deleting an unexpected path.
      if (readdirSync(arena).every(name => name === "unrelated")) {
        if (readdirSync(arena).includes("unrelated")) unlinkSync(join(arena, "unrelated"));
        rmdirSync(arena);
      }
    }
  });
});
