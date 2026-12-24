import type { WebContents } from "electron";
import { lstat } from "node:fs/promises";
import { downloadBlob, downloadLink, downloadPost } from "./browser-download";
import type { BrowserAction, PageObservation } from "../src/generated/core-types";
import { saveBrowserImage } from "./browser-artifacts";
import { FOCUS_ELEMENT_FUNCTION, RESOLVE_ELEMENT_FUNCTION, SCROLL_FUNCTION, SUBMIT_POST_FORM_FUNCTION, VERIFY_FOCUSED_ELEMENT_FUNCTION, VERIFY_KEY_FUNCTION } from "./browser-observation";
import { browserUrl, pngDimensions, type ObservedPage } from "./browser-policy";
import { BrowserFrames, type BrowserFrame } from "./browser-frames";
const keys = {
  enter: ["Enter",13], tab: ["Tab",9], escape: ["Escape",27], backspace: ["Backspace",8], delete: ["Delete",46],
  space: [" ",32], arrow_up: ["ArrowUp",38], arrow_down: ["ArrowDown",40], arrow_left: ["ArrowLeft",37], arrow_right: ["ArrowRight",39],
  home: ["Home",36], end: ["End",35], page_up: ["PageUp",33], page_down: ["PageDown",34],
} as const;

export type HistoryAction = "back" | "forward" | "reload";

/** Electron's history methods return before Chromium commits the navigation. */
export async function navigateHistory(contents: WebContents, action: HistoryAction, begin: () => void, signal?: AbortSignal) {
  signal?.throwIfAborted();
  const history = contents.navigationHistory;
  const offset = action === "back" ? -1 : action === "forward" ? 1 : 0;
  const index = history.getActiveIndex() + offset;
  const entry = history.getEntryAtIndex(index);
  if (!entry || !browserUrl(entry.url) || contents.isLoadingMainFrame()) throw new Error("Browser history entry is unavailable.");

  await new Promise<void>((resolve, reject) => {
    let settled = false;
    function finish(error?: Error) {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      signal?.removeEventListener("abort", abort);
      contents.off("did-finish-load", loaded);
      contents.off("did-navigate-in-page", inPage);
      contents.off("did-fail-load", failed);
      contents.off("destroyed", interrupted);
      contents.off("render-process-gone", interrupted);
      if (error) reject(error); else resolve();
    }
    function loaded() {
      if (history.getActiveIndex() === index && browserUrl(contents.getURL())) finish();
      else interrupted();
    }
    function inPage(_event: Electron.Event, _url: string, mainFrame: boolean) {
      if (offset && mainFrame && history.getActiveIndex() === index) loaded();
    }
    function failed(_event: Electron.Event, _code: number, _description: string, _url: string, mainFrame: boolean) {
      if (mainFrame) interrupted();
    }
    function interrupted() { finish(new Error("Browser navigation did not complete.")); }
    function abort() {
      if (settled) return;
      // Detach first: stop() can emit loading events synchronously.
      interrupted();
      try { contents.stop(); }
      catch { /* The guest may already be tearing down. */ }
    }
    const timer = setTimeout(abort, 45000);
    contents.once("did-finish-load", loaded);
    contents.on("did-navigate-in-page", inPage);
    contents.on("did-fail-load", failed);
    contents.once("destroyed", interrupted);
    contents.once("render-process-gone", interrupted);
    signal?.addEventListener("abort", abort, {once:true});
    try {
      begin();
      if (offset) history.goToOffset(offset); else contents.reload();
    } catch (error) { finish(error instanceof Error ? error : new Error(String(error))); }
  });
}

export async function navigateTo(contents: WebContents, url: string, begin: () => void, signal: AbortSignal) {
  signal.throwIfAborted();
  const stop = () => contents.stop();
  signal.addEventListener("abort",stop,{once:true});
  try { begin(); await contents.loadURL(url); signal.throwIfAborted(); }
  finally { signal.removeEventListener("abort",stop); }
}

async function captureHiddenPng(contents: WebContents, check: () => void): Promise<Buffer> {
  const retryable = (error: unknown) => /UnknownVizError/i.test(error instanceof Error ? error.message : String(error));
  for (let attempt = 0; ; attempt++) {
    try {
      const png = (await contents.capturePage()).toPNG();
      if (png.length > 0 || attempt >= 5) return png;
    } catch (error) {
      if (!retryable(error) || attempt >= 5) throw error;
    }
    check();
    await new Promise(resolve => setTimeout(resolve, 50 * (attempt + 1)));
    check();
  }
}

/** The guest page never receives the adapter token or a caller-supplied expression. */
export class BrowserPage {
  private frames: BrowserFrames;
  private snapshot?: { id: string; page?: ObservedPage; references: Map<string, {frame:BrowserFrame;localId:string;point:{x:number;y:number};bounds:PageObservation["elements"][number]["bounds"]}> };

  constructor(private contents: WebContents, private invalidate: () => void) {
    this.frames = new BrowserFrames(contents,invalidate);
  }

  async init() {
    await this.frames.init();
  }

  async observe(id: string, root: string, visible: boolean, check: () => void, postDownload = false): Promise<Omit<PageObservation, "tab">> {
    const debug = this.contents.debugger;
    await this.frames.release();
    const snapshot = this.snapshot = {id,references:new Map()} as NonNullable<BrowserPage["snapshot"]>;
    const frames = await this.frames.observe(id);
    const page: ObservedPage = {viewport:frames[0].page.viewport,elements:[]};
    for (const [index,frame] of frames.entries()) for (const item of frame.page.elements) {
      if (page.elements.length >= 256) break;
      const projected = await this.frames.project(id,frame,item.point,item.element.bounds);
      if (!projected) continue;
      const elementId = "f" + index + "_" + item.element.element_id;
      snapshot.references.set(elementId,{frame,localId:item.element.element_id,point:item.point,bounds:item.element.bounds});
      page.elements.push({element:{...item.element,element_id:elementId,bounds:projected.bounds},point:projected.point});
    }
    check();
    // CDP waits for the first frame of a visible guest. A hidden guest needs
    // Electron's capturePage to wake its compositor without selecting the view;
    // software Viz can transiently reject the first hidden capture with UnknownVizError.
    const png = visible
      ? Buffer.from((await debug.sendCommand("Page.captureScreenshot", {format:"png",captureBeyondViewport:false})).data,"base64")
      : await captureHiddenPng(this.contents, check);
    const size = pngDimensions(png);
    if (snapshot !== this.snapshot) throw new Error("Browser observation expired.");
    await this.frames.verify(id);
    check();
    await saveBrowserImage(root, id, png);
    check();
    this.snapshot = { ...snapshot, page };
    return { viewport: page.viewport, elements: page.elements.map(({element}) => {
      if (postDownload) return element;
      const {post_download_url: _privateUrl, ...legacy} = element;
      return legacy;
    }), screenshot: { image_id: id, returned_width: size.width,
      returned_height: size.height, capture: { x: 0, y: 0, width: page.viewport.width, height: page.viewport.height } } };
  }

  async act(action: Exclude<BrowserAction, {action:"open"|"list"|"observe"}>, begin: () => void, signal: AbortSignal) {
    const snapshot = this.snapshot;
    if (!snapshot?.page || action.target.observation_id !== snapshot.id) throw new Error("Browser observation expired.");
    const debug = this.contents.debugger;
    const element = "element_id" in action && action.element_id ? snapshot.page.elements.find(item => item.element.element_id === action.element_id) : undefined;
    const reference = element && snapshot.references.get(element.element.element_id);
    let frame = reference?.frame || this.frames.frames[0];
    const call = (fn:string,args:unknown[],objectId?:string,byValue=true) => this.frames.call(fn,args,frame,objectId,byValue);
    let objectId: string | undefined;
    try {
      signal.throwIfAborted();
      await this.frames.verify(snapshot.id);
      if (reference) {
        const projected = await this.frames.project(snapshot.id,frame,reference.point,reference.bounds);
        if (!projected || JSON.stringify(projected.point) !== JSON.stringify(element!.point)
          || JSON.stringify(projected.bounds) !== JSON.stringify(element!.element.bounds)) throw new Error("Browser frame changed.");
      }
      if (action.action === "key") {
        for (const candidate of this.frames.frames) {
          if ((await this.frames.call("function () { return document.hasFocus() && document.activeElement?.tagName !== 'IFRAME'; }",[],candidate)).value) frame = candidate;
        }
        if (!(await call(VERIFY_KEY_FUNCTION,[snapshot.id])).value) throw new Error("Browser focus changed.");
      }
      if (action.action === "download_post") {
        if (!element) throw new Error("Unknown browser export control.");
        objectId = (await call(RESOLVE_ELEMENT_FUNCTION,
          [snapshot.id, reference!.localId, action.action, action.origin, false, action.url], undefined, false)).objectId;
        if (!objectId) throw new Error("Browser export form changed.");
        await downloadPost(this.contents, action.url, action.path, signal, async () => {
          signal.throwIfAborted();
          begin();
          const submitted = await call(SUBMIT_POST_FORM_FUNCTION,
            [snapshot.id, reference!.localId, action.origin, action.url]);
          if (!submitted.value) throw new Error("Browser export form changed before submission.");
        });
        return;
      }
      if ("element_id" in action && action.element_id) {
        if (!element) throw new Error("Unknown browser element.");
        let directory = false;
        if (action.action === "upload") {
          // The core has already approved and snapshotted this path. Do not
          // follow a link or guess the upload type from the page or filename.
          const staged = await lstat(action.path);
          if (staged.isSymbolicLink() || (!staged.isFile() && !staged.isDirectory())) {
            throw new Error("Browser upload requires a staged file or directory.");
          }
          directory = staged.isDirectory();
          signal.throwIfAborted();
        }
        objectId = (await call(RESOLVE_ELEMENT_FUNCTION, [snapshot.id, reference!.localId, action.action, action.action === "upload" ? action.origin : null, directory], undefined, false)).objectId;
        if (!objectId) throw new Error("Browser element changed.");
      }
      if (action.action === "back" || action.action === "forward" || action.action === "reload") {
        await navigateHistory(this.contents, action.action, begin, signal);
        return;
      }
      if (action.action === "download") {
        const url = (await call("function () { return this.href; }", [], objectId!)).value;
        if (typeof url === "string" && url.startsWith("blob:")) {
          await downloadBlob(this.contents, url, action.path, signal, begin, element!.element.origin);
          return;
        }
        if (!browserUrl(url) || url === "about:blank") throw new Error("Choose an HTTP(S) download link.");
        begin();
        await downloadLink(this.contents, url, action.path, signal, element!.element.origin);
        return;
      }
      if (action.action === "navigate") {
        await navigateTo(this.contents,action.url,begin,signal);
        return;
      }
      begin();
      switch (action.action) {
        case "upload":
          await debug.sendCommand("DOM.setFileInputFiles", {objectId, files:[action.path]}, frame.session);
          break;
        case "close": break; // The owner disposes the verified guest.
        case "click": {
          const point = element!.point;
          await debug.sendCommand("Input.dispatchMouseEvent", {type:"mousePressed", ...point, button:"left", clickCount:1});
          await debug.sendCommand("Input.dispatchMouseEvent", {type:"mouseReleased", ...point, button:"left", clickCount:1});
          break;
        }
        case "type": {
          if (!element?.element.editable || !objectId) throw new Error("Browser element is not editable.");
          if (!(await call(FOCUS_ELEMENT_FUNCTION, [action.replace], objectId)).value ||
              !(await call(VERIFY_FOCUSED_ELEMENT_FUNCTION, [reference!.localId], objectId)).value) throw new Error("Browser focus changed.");
          await debug.sendCommand("Input.insertText", {text:action.text});
          break;
        }
        case "key": {
          const [key,code] = keys[action.key];
          const params = {key,windowsVirtualKeyCode:code,modifiers:action.shift?8:0};
          await debug.sendCommand("Input.dispatchKeyEvent", {type:"keyDown",...params, ...(action.key === "space" || action.key === "enter" ? {text:action.key === "space" ? " " : "\r"} : {})});
          await debug.sendCommand("Input.dispatchKeyEvent", {type:"keyUp",...params});
          break;
        }
        case "scroll": {
          const result = await call(SCROLL_FUNCTION, [snapshot.id,reference?.localId ?? null,action.delta_x,action.delta_y], objectId);
          if (!result.value) throw new Error("Browser scroll target changed.");
          break;
        }
      }
    } finally {
      this.snapshot = undefined;
      if (objectId) await debug.sendCommand("Runtime.releaseObject", {objectId}, frame.session).catch(() => {});
      await this.frames.release();
    }
  }
}
