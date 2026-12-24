import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import { beforeEach, expect, it, vi } from "vitest";
import { ViewHost } from "./view-host";
import { ViewInstances } from "./view-interactions";
import { prepareViewResolution } from "./view-resolve";
import { samePath } from "./workspace-lifecycle";

const fsMock = vi.hoisted(() => ({realpath:vi.fn(), stat:vi.fn(), readdir:vi.fn(), lstat:vi.fn(), open:vi.fn()}));
vi.mock("node:fs/promises", () => fsMock);

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const pick = (start: string, end: string, from = 0) => {
  const a = source.indexOf(start, from), b = source.indexOf(end, a);
  if (a < 0 || b <= a) throw Error("Main view retirement fixture anchors changed");
  return source.slice(a, b);
};
const routeBody = pick('  if (action === "releaseView") {', '  if (["setViewState"')
  + pick('  if (action === "getView") {', '  if (["deleteSession",')
  + pick('  // Mirror the native selection rule:', '  const response = await bridge.request(action, payload);');
const routingFactory = new Function("d", "const {bridge,viewHost,viewInstances,prepareViewResolution,assertCoreResponse,samePath,path,executors,stopBeforeStart}=d;return "
  + stripTypeScriptTypes("async function route(action: string, payload: Record<string, unknown>) {" + routeBody + "return {}; }"));
const navigationBody = pick('  const retireWindowViews = () => {', '  mainWindow.once("ready-to-show"');
const navigationFactory = new Function("d", "let {mainWindow,bridge}=d; const {viewOwnerWindow,viewOwnerBridge,viewInstances,viewHost}=d;"
 + stripTypeScriptTypes(navigationBody) + "return (window, core) => { mainWindow = window; bridge = core; };");

const root = path.resolve("synthetic-retirement-fixture");
const visible = {sessionId:"session-a", viewId:"visible-view", revision:1};
const pending = {...visible, viewId:"pending-view"};
type Identity = typeof visible;
function deferred<T>() {
  let resolve!: (value: T) => void;
  return {promise:new Promise<T>(done => {resolve=done;}), resolve};
}
function nativeReply(owner: Identity) {
  return {type:"view.resolved", view:{...owner,title:"Inert chart",summary:"No HTML opened"},
    resolved:{directory:path.join(root,owner.viewId), entry:"index.html", viewsRoot:root}};
}
beforeEach(() => {
  fsMock.realpath.mockReset().mockImplementation(async p => String(p));
  fsMock.stat.mockReset().mockResolvedValue({isDirectory:() => true});
  fsMock.readdir.mockReset().mockResolvedValue([{name:"index.html", isDirectory:() => false, isFile:() => true, isSymbolicLink:() => false}]);
  fsMock.lstat.mockReset().mockResolvedValue({size:32, isFile:() => true, isSymbolicLink:() => false});
  fsMock.open.mockReset().mockRejectedValue(Error("Opening HTML is not part of this pure fixture"));
});

function fixture() {
  const host = new ViewHost({root});
  const registry = new ViewInstances();
  let notify!: (event: object, url: string, isInPlace: boolean, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number)=>void;
  const windowObj = {webContents:{on:(name: string, listener: typeof notify) => {if (name === "did-start-navigation") notify = listener;}}};
  const entered = deferred<void>(), held = deferred<ReturnType<typeof nativeReply>>();
  const bridge = {
    getProjectRoot:()=>root,
    start:async()=>{},
    viewHostLifecycle:()=>({bridgeIncarnation:"retirement-fixture", generation:1}),
    request:async (action:string, owner:Identity) => {
      if(action!=="getView") throw Error("Unexpected native route");
      if(owner.viewId===pending.viewId) { entered.resolve(); return held.promise; }
      return nativeReply(owner);
    }
  };
  const route = routingFactory({bridge, viewHost:host, viewInstances:registry, samePath, path, executors:new Map(), stopBeforeStart:new Set(),
    prepareViewResolution, assertCoreResponse:(_action:string, response:unknown) => response}) as
    (action:string,payload:Record<string,unknown>)=>Promise<{view:Identity & {interactionId:string}}>;
  const detachWindow = navigationFactory({mainWindow:windowObj, viewOwnerWindow:windowObj, bridge, viewOwnerBridge:bridge, viewInstances:registry, viewHost:host}) as
    (nextWindow:object, nextBridge:object)=>void;
  const nav = (isInPlace:boolean, isMainFrame:boolean) =>
    notify({isMainFrame,isSameDocument:isInPlace}, "file:///synthetic-reload", isInPlace, isMainFrame, 1, 2);
  const changeOwner = (windowChanged:boolean, bridgeChanged:boolean) =>
    detachWindow(windowChanged ? {replacement:true} : windowObj, bridgeChanged ? {replacement:true} : bridge);
  return {route, host, registry, entered, held, nav, changeOwner};
}

it("ordinary same-window document reload retires visible token even if old renderer already stopped, and fences pending read", async () => {
  const f = fixture();
  const prior = (await f.route("getView", visible)).view;
  const wait = f.route("getView", pending).then(value=>({value}), error=>({error:String(error)}));
  await f.entered.promise;
  expect(f.host.bindings()).toHaveLength(1);
  f.nav(false,true);
  expect(() => f.registry.require(prior)).toThrow(/expired/);
  // Old renderer may never emit this; if it does, an empty lease lookup must not be the only cleanup.
  await f.route("releaseView", {interactionId:prior.interactionId});
  f.held.resolve(nativeReply(pending));
  expect(await wait).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(f.host.bindings()).toHaveLength(0);
  expect(fsMock.open).not.toHaveBeenCalled();
});

it.each([[true,true],[false,false]])("non-replacing navigation keeps the current frame (in-place=%s, main-frame=%s)", async (inPlace, mainFrame) => {
  const f = fixture();
  const prior = (await f.route("getView", visible)).view;
  const before = f.host.bindings();
  f.nav(inPlace, mainFrame);
  expect(() => f.registry.require(prior)).not.toThrow();
  expect(f.host.bindings()).toEqual(before);
});

it.each([[true,false],[false,true],[true,true]])(
  "obsolete navigation cannot retire current bindings (window changed=%s, bridge changed=%s)", async (windowChanged, bridgeChanged) => {
  const f = fixture();
  // The handler below still belongs to the previous window.
  f.changeOwner(windowChanged, bridgeChanged);
  const current = (await f.route("getView", visible)).view;
  const before = f.host.bindings();
  f.nav(false, true);
  expect(() => f.registry.require(current)).not.toThrow();
  expect(f.host.bindings()).toEqual(before);
});

it("ordinary true session selection still retires prior binding and pending read", async () => {
  const f = fixture();
  const prior = (await f.route("getView", visible)).view;
  const wait = f.route("getView", pending).then(value=>({value}), error=>({error:String(error)}));
  await f.entered.promise;
  await f.route("getSession", {sessionId:"session-b", select:true});
  expect(() => f.registry.require(prior)).toThrow(/expired/);
  f.held.resolve(nativeReply(pending));
  expect(await wait).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(f.host.bindings()).toHaveLength(0);
});
