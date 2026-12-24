import { net, type DownloadItem, type IncomingMessage, type Session, type WebContents } from "electron";
import { randomUUID } from "node:crypto";
import { link, lstat, rm, writeFile } from "node:fs/promises";
import { once } from "node:events";
import { createWriteStream, watch, type FSWatcher } from "node:fs";
import { basename, dirname } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { browserUrl } from "./browser-policy";

/** Stream the reviewed link in the guest's Chromium Session. The Rust host owns the private staging file. */
export async function downloadLink(contents: WebContents, url: string, staged: string, signal: AbortSignal, origin = new URL(contents.getURL()).origin) {
  signal.throwIfAborted();
  const request = net.request({url, session:contents.session, origin,
    credentials:"include", redirect:"manual"});
  const controller = new AbortController();
  const cancelled = AbortSignal.any([signal,controller.signal]);
  const stop = () => request.abort();
  const closed = () => controller.abort();
  cancelled.addEventListener("abort",stop,{once:true});
  contents.once("destroyed",closed);
  request.on("error",error => controller.abort(error));
  request.on("redirect",(_status,method,next) => {
    if (method === "GET" && browserUrl(next) && next !== "about:blank") request.followRedirect();
    else controller.abort(new Error("Unsupported browser download redirect."));
  });
  try {
    const ready = once(request,"response",{signal:cancelled});
    request.end();
    const [response] = await ready as [IncomingMessage];
    if (response.statusCode < 200 || response.statusCode >= 300) throw new Error("Download HTTP status "+response.statusCode);
    if (!(response instanceof Readable)) throw new Error("Chromium returned an unreadable download.");
    await pipeline(response,createWriteStream(staged,{flags:"wx",mode:0o600}),{signal:cancelled});
  } catch (error) {
    request.abort(); throw error;
  } finally {
    cancelled.removeEventListener("abort",stop);
    contents.off("destroyed",closed);
  }
}

type NativeDownload = { url: string; used?: boolean; post?: { sent: boolean; blocked?: boolean }; accept: (item: DownloadItem) => void };
const pendingDownloads = new WeakMap<WebContents, NativeDownload>();
const activePostDownloads = new Map<number, NativeDownload>();
const downloadSessions = new WeakSet<Session>();

/** Block all downloads except the exact reviewed transfer for this guest's current request. */
export function configureBrowserDownloads(guestSession: Session): void {
  if (downloadSessions.has(guestSession)) return;
  downloadSessions.add(guestSession);
  guestSession.webRequest.onBeforeRequest((request, reply) => {
    const pending = request.webContentsId === undefined ? undefined : activePostDownloads.get(request.webContentsId);
    if (!pending?.post) { reply({}); return; }
    const allowed = !pending.post.sent && !pending.post.blocked && request.method === "POST"
      && request.resourceType === "mainFrame" && request.url === pending.url;
    if (allowed) pending.post.sent = true;
    reply({cancel: !allowed});
  });
  guestSession.on("will-download", (event, item, contents) => {
    const pending = contents && pendingDownloads.get(contents);
    if (pending && !pending.used && (!pending.post || pending.post.sent && !pending.post.blocked)
      && item.getURL() === pending.url && item.getURLChain().length === 1) {
      pending.used = true;
      pending.accept(item);
    } else {
      event.preventDefault();
    }
  });
}

export async function downloadBlob(contents: WebContents, url: string, staged: string, signal: AbortSignal, begin: () => void,
  origin = new URL(contents.getURL()).origin) {
  signal.throwIfAborted();
  const current = contents.getURL();
  if (!browserUrl(current) || current === "about:blank" || Buffer.byteLength(url) > 8192
    || !url.startsWith("blob:") || !browserUrl(url.slice(5)) || new URL(url).origin !== origin) {
    throw new Error("Browser-generated files must share the current page origin.");
  }
  return nativeDownload(contents, current, url, staged, signal, false, () => {
    begin();
    contents.downloadURL(url);
  });
}

export async function downloadPost(contents: WebContents, url: string, staged: string, signal: AbortSignal, submit: () => Promise<void>) {
  signal.throwIfAborted();
  const current = contents.getURL();
  if (!browserUrl(current) || current === "about:blank" || !browserUrl(url) || url === "about:blank"
    || new URL(current).origin !== new URL(url).origin || contents.isLoadingMainFrame()) {
    throw new Error("The reviewed POST download document is unavailable.");
  }
  return nativeDownload(contents, current, url, staged, signal, true, submit);
}

// Chromium's DownloadItem.done can precede creation/cleanup of the save path.
// Listen only for this transfer's files inside its private directory; the
// absolute cap also covers a missing watcher or continuous filesystem noise.
async function waitForEarlyNativeCleanup(temporary: string): Promise<void> {
  const filename = basename(temporary);
  await new Promise<void>(resolve => {
    let closed = false, watcher: FSWatcher | undefined;
    let quiet: ReturnType<typeof setTimeout> | undefined;
    const finish = () => {
      if (closed) return;
      closed = true;
      clearTimeout(quiet);
      clearTimeout(limit);
      watcher?.close();
      resolve();
    };
    const restart = () => {
      if (closed) return;
      clearTimeout(quiet);
      quiet = setTimeout(finish, 220);
    };
    const limit = setTimeout(finish, 425);
    restart();
    try {
      watcher = watch(dirname(temporary), { persistent:false }, (_event, name) => {
        if (name === null || name === filename || name === filename + ".crdownload") restart();
      });
      watcher.on("error", () => watcher?.close());
    } catch { /* Keep the bounded quiet timer if watch is unavailable. */ }
  });
}

async function nativeDownload(contents: WebContents, current: string, url: string, staged: string, signal: AbortSignal,
  post: boolean, dispatch: () => void | Promise<void>) {
  if (!downloadSessions.has(contents.session) || pendingDownloads.has(contents)) {
    throw new Error("Browser download is unavailable.");
  }
  try {
    await lstat(staged);
    throw new Error("Browser download destination already exists.");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
  }
  signal.throwIfAborted();
  if (contents.getURL() !== current || pendingDownloads.has(contents)) throw new Error("Browser document changed.");
  const temporary = staged + "." + randomUUID() + ".part";
  // Chromium on Windows can create its destination after reporting an early
  // cancellation. The Rust host must keep this original directory alive.
  const active = process.platform === "win32" ? temporary + ".active" : undefined;
  if (active) await writeFile(active, "", { flag:"wx", mode:0o600 });
  let cancelledBeforeWrite = false;
  try {
    signal.throwIfAborted();
    if (contents.getURL() !== current || pendingDownloads.has(contents)) throw new Error("Browser document changed.");
    await new Promise<void>((resolve, reject) => {
      let item: DownloadItem | undefined, settled = false, cancelled: unknown;
      function settle(error?: unknown) {
        if (settled) return;
        settled = true;
        if (pendingDownloads.get(contents) === lease) pendingDownloads.delete(contents);
        if (activePostDownloads.get(contentsId) === lease) activePostDownloads.delete(contentsId);
        clearTimeout(timer);
        signal.removeEventListener("abort", abort);
        contents.off("destroyed", destroyed);
        contents.off("did-start-navigation", navigated);
        contents.off("will-redirect", redirect);
        contents.off("did-navigate", committed);
        if (error) reject(error); else resolve();
      }
      function stop(error: unknown) {
        if (settled) return;
        cancelled = error;
        if (!item) {
          // A form POST is a navigation until Chromium receives download headers.
          // Stop only this guest's reviewed POST, never a replacement navigation.
          if (startedNavigation && lease.post?.sent && !lease.post.blocked && activePostDownloads.get(contentsId) === lease) {
            lease.post.blocked = true;
            try {
              if (!contents.isDestroyed() && contents.isLoadingMainFrame()) contents.stop();
            } catch { /* The guest may already be closing. */ }
          }
          settle(error);
          return;
        }
        if (active) {
          try { cancelledBeforeWrite ||= item.getReceivedBytes() === 0; }
          catch { cancelledBeforeWrite = true; }
        }
        try { item.cancel(); } catch { settle(error); }
      }
      const abort = () => stop(signal.reason ?? new Error("Browser download cancelled."));
      const contentsId = contents.id;
      const destroyed = () => stop(new Error("Browser document changed."));
      let startedNavigation = false;
      const navigated = (event: Electron.Event<Electron.WebContentsDidStartNavigationEventParams>) => {
        if (post && !startedNavigation && event.isMainFrame && !event.isSameDocument && event.url === url) {
          startedNavigation = true;
          return;
        }
        if (lease.post) lease.post.blocked = true; // Keep the request guard armed; do not release into a different navigation.
        else destroyed();
      };
      const committed = (_event: Electron.Event, committedUrl: string) => {
        // A normal top-level document committed for the reviewed POST. It is
        // not an attachment; stop waiting without stopping/replaying navigation.
        if (!item && startedNavigation && committedUrl === url && lease.post?.sent && !lease.post.blocked
          && activePostDownloads.get(contentsId) === lease) {
          settle(new Error("The approved POST returned a page instead of a download."));
        }
      };
      const redirect = (event: Electron.Event<Electron.WebContentsWillRedirectEventParams>) => {
        event.preventDefault();
        stop(new Error("Approved POST downloads cannot follow redirects."));
      };
      const lease: NativeDownload = { url, ...(post ? {post: {sent:false}} : {}), accept(download) {
        item = download;
        download.once("done", (_event, state) => settle(cancelled ?? (state === "completed" ? undefined : new Error("Chromium did not complete the download."))));
        try {
          if (signal.aborted || contents.getURL() !== current) { stop(new Error("Browser document changed or the download was cancelled.")); return; }
          download.setSavePath(temporary);
        } catch (error) { stop(error); }
      }};
      const timer = setTimeout(() => {
        const error = new Error("Browser download timed out.");
        stop(error);
        settle(error);
      }, 30000);
      pendingDownloads.set(contents, lease);
      if (post) {
        activePostDownloads.set(contentsId, lease);
        contents.on("will-redirect", redirect);
        contents.on("did-navigate", committed);
      }
      signal.addEventListener("abort", abort, { once: true });
      contents.once("destroyed", destroyed);
      contents.on("did-start-navigation", navigated);
      try { Promise.resolve(dispatch()).catch(stop); } catch (error) { stop(error); }
    });
    signal.throwIfAborted();
    await link(temporary, staged); // Publish the completed stage without replacing a pre-existing file.
  } finally {
    // DownloadItem.done is not a Windows filesystem barrier before the first
    // write. Keep the lease briefly so late native setup uses the original
    // directory instead of recreating it. The cancellation itself is immediate.
    if (cancelledBeforeWrite) await waitForEarlyNativeCleanup(temporary);
    await rm(temporary, { force: true }).catch(() => {});
    if (active) await rm(active, { force: true }).catch(() => {});
  }
}
