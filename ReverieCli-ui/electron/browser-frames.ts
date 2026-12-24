import type { WebContents } from "electron";
import type { Rectangle } from "../src/generated/core-types";
import { OBSERVE_FUNCTION, VERIFY_OBSERVATION_FUNCTION } from "./browser-observation";
import { browserUrl, observedPage, type ObservedPage } from "./browser-policy";

const world = "reverie-browser-observer", binding = "__reverieInvalidate";
export interface BrowserFrame {
  id: string; context: number; session?: string; parentId?: string; parent?: BrowserFrame;
  owner?: string; page: ObservedPage;
}

// A child point must still land on its actual visible frame in every ancestor.
// Nontrivial CSS transforms are refused rather than guessing input coordinates.
const projection = String.raw`function (id, point, bounds) {
  const store = globalThis.__reverieBrowserObservation;
  if (!store || store.id !== id || store.dirty || !this.isConnected || this.tagName !== 'IFRAME') return null;
  for (let node = this; node; node = node.parentElement || node.getRootNode()?.host) {
    const style = getComputedStyle(node);
    if (style.transform !== 'none' || style.perspective !== 'none' || Number(style.zoom || 1) !== 1) return null;
  }
  const visible = store.describe(this)?.result.bounds, rect = this.getBoundingClientRect();
  if (!visible || !this.clientWidth || !this.clientHeight) return null;
  const x = rect.left + this.clientLeft, y = rect.top + this.clientTop;
  const hitPoint = {x: x + point.x, y: y + point.y};
  let hit = document.elementFromPoint(hitPoint.x, hitPoint.y);
  while (hit?.shadowRoot?.elementFromPoint) {
    const child = hit.shadowRoot.elementFromPoint(hitPoint.x, hitPoint.y);
    if (!child || child === hit) break;
    hit = child;
  }
  if (hit !== this) return null;
  const left = Math.max(visible.x, x, x + bounds.x), top = Math.max(visible.y, y, y + bounds.y);
  const right = Math.min(visible.x + visible.width, x + this.clientWidth, x + bounds.x + bounds.width);
  const bottom = Math.min(visible.y + visible.height, y + this.clientHeight, y + bounds.y + bounds.height);
  if (right <= left || bottom <= top || hitPoint.x < left || hitPoint.x >= right || hitPoint.y < top || hitPoint.y >= bottom) return null;
  return {point: hitPoint, bounds: {x:left,y:top,width:right-left,height:bottom-top}};
}`;

/** Only attached descendants of this WebContents are inspected; never global targets. */
export class BrowserFrames {
  private sessions = new Map<string, { id: string; parentId?: string; ready: Promise<void> }>();
  frames: BrowserFrame[] = [];
  constructor(private contents: WebContents, private invalidate: () => void) {
    contents.debugger.on("message", (_event, method, params, sessionId) => {
      if (method === "Target.attachedToTarget" && params.targetInfo.type === "iframe") {
        const entry = {id: params.targetInfo.targetId as string, parentId: params.targetInfo.parentFrameId as string | undefined,
          ready: this.enable(params.sessionId).catch(() => { this.sessions.delete(params.sessionId); })};
        this.sessions.set(params.sessionId, entry);
        this.invalidate();
      } else if (method === "Target.detachedFromTarget") {
        this.sessions.delete(params.sessionId); this.invalidate();
      } else if (method === "Runtime.bindingCalled" && params.name === binding && this.frames.some(frame =>
        frame.session === (sessionId || undefined) && frame.context === params.executionContextId)) {
        this.invalidate();
      } else if (["Page.frameNavigated", "Page.frameDetached", "Runtime.executionContextsCleared"].includes(method)) this.invalidate();
    });
  }

  private async enable(session?: string) {
    const send = (method: string, params = {}) => this.contents.debugger.sendCommand(method, params, session);
    await send("Page.enable"); await send("Runtime.enable");
    await send("Runtime.addBinding", {name:binding,executionContextName:world});
    await send("Page.setInterceptFileChooserDialog", {enabled:true,cancel:true});
    await send("Target.setAutoAttach", {autoAttach:true,waitForDebuggerOnStart:false,flatten:true});
  }

  async init() { await this.enable(); }

  async call(fn: string, args: unknown[], frame: Pick<BrowserFrame,"session"|"context">, objectId?: string, byValue = true) {
    const reply = await this.contents.debugger.sendCommand("Runtime.callFunctionOn", {
      ...(objectId ? {objectId} : {executionContextId:frame.context}), functionDeclaration:fn,
      arguments:args.map(value => ({value})), returnByValue:byValue,
    }, frame.session);
    if (reply.exceptionDetails) throw new Error("Browser document changed.");
    return reply.result;
  }

  async observe(id: string): Promise<BrowserFrame[]> {
    const frames: BrowserFrame[] = [], seen = new Set<string>();
    const collect = async (tree: any, session?: string, parentId?: string) => {
      const info = tree.frame;
      if (seen.has(info.id) || frames.length >= 64) return;
      seen.add(info.id);
      const {executionContextId} = await this.contents.debugger.sendCommand("Page.createIsolatedWorld", {frameId:info.id,worldName:world}, session);
      const frame = {id:info.id,context:executionContextId,session,parentId:info.parentId || parentId} as BrowserFrame;
      const origin = info.securityOrigin;
      // Opaque documents can be read, but can never receive a file authorization.
      const source = browserUrl(origin) && origin !== "about:blank" && new URL(origin).origin === origin ? origin + "/" : undefined;
      frame.page = observedPage((await this.call(OBSERVE_FUNCTION,[id,binding],frame)).value, frame.id, source);
      frames.push(frame);
      for (const child of tree.childFrames || []) await collect(child,session,frame.id);
    };
    await collect((await this.contents.debugger.sendCommand("Page.getFrameTree")).frameTree);
    for (const [session, entry] of this.sessions) {
      if (frames.length >= 64) break;
      await entry.ready;
      const tree = await this.contents.debugger.sendCommand("Page.getFrameTree", {}, session);
      await collect(tree.frameTree,session,entry.parentId);
    }
    this.frames = frames;
    for (const frame of frames.slice(1)) {
      frame.parent = frames.find(parent => parent.id === frame.parentId);
      if (!frame.parent) throw new Error("Browser frame ancestry changed.");
      const {backendNodeId} = await this.contents.debugger.sendCommand("DOM.getFrameOwner", {frameId:frame.id}, frame.parent.session);
      const {object} = await this.contents.debugger.sendCommand("DOM.resolveNode", {backendNodeId,executionContextId:frame.parent.context}, frame.parent.session);
      frame.owner = object.objectId;
      if (!frame.owner) throw new Error("Browser frame is unavailable.");
    }
    return frames;
  }

  async project(id: string, frame: BrowserFrame, point: {x:number;y:number}, bounds: Rectangle) {
    let result = {point,bounds}, current = frame;
    for (let depth = 0; current.parent; depth++) {
      if (depth >= 64 || !current.owner) throw new Error("Browser frame ancestry changed.");
      const reply = await this.call(projection,[id,result.point,result.bounds],current.parent,current.owner);
      if (!reply.value) return null;
      result = reply.value;
      current = current.parent;
    }
    return result;
  }

  async verify(id: string) {
    for (const frame of this.frames) if (!(await this.call(VERIFY_OBSERVATION_FUNCTION,[id],frame)).value) throw new Error("Browser observation expired.");
  }

  async release() {
    for (const frame of this.frames) if (frame.owner && frame.parent) {
      await this.contents.debugger.sendCommand("Runtime.releaseObject",{objectId:frame.owner},frame.parent.session).catch(() => {});
    }
    this.frames = [];
  }
}
