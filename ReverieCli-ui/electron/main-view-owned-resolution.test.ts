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
const pick = (start: string, end: string) => {
  const a = source.indexOf(start), b = source.indexOf(end, a);
  if (a < 0 || b <= a) throw Error("Main View routing fixture anchors changed.");
  return source.slice(a, b);
};
const statements = pick('  if (action === "releaseView") {', '  if (["setViewState"')
  + pick('  if (action === "getView") {', '  if (["deleteSession",');
const routeFactory = new Function("deps", "const {bridge,viewHost,viewInstances,prepareViewResolution,assertCoreResponse,samePath,path,executors,stopBeforeStart}=deps;return "
  + stripTypeScriptTypes("async function route(action: string, payload: Record<string, unknown>) {" + statements + "}"));
const artifactRoot = path.resolve("synthetic-view-fixture");
const expected = {sessionId:"fixture-a", viewId:"shared-view", revision:1};
type Identity = typeof expected;
const deferred = <T>() => {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => {resolve=done;});
  return {promise, resolve};
};
const directory = (leaf: string) => path.join(artifactRoot, leaf);
const fixtureResponse = (owner: Identity, leaf = "ordinary") => ({
  type:"view.resolved",
  view:{...owner, title:"Synthetic view", summary:"Only an inert product fixture"},
  resolved:{directory:directory(leaf), viewsRoot:artifactRoot, entry:"index.html"},
});
beforeEach(() => {
  fsMock.realpath.mockReset().mockImplementation(async p => String(p));
  fsMock.stat.mockReset().mockResolvedValue({isDirectory:() => true});
  fsMock.readdir.mockReset().mockResolvedValue([{name:"index.html", isDirectory:() => false, isFile:() => true, isSymbolicLink:() => false}]);
  fsMock.lstat.mockReset().mockResolvedValue({size:32, isFile:() => true, isSymbolicLink:() => false});
  fsMock.open.mockReset().mockRejectedValue(Error("Opening actual or synthetic HTML is prohibited in this fixture."));
});

function testRoute(over: {
  reply?: (payload: Identity) => ReturnType<typeof fixtureResponse> | Promise<ReturnType<typeof fixtureResponse>>;
  prepare?: typeof prepareViewResolution;
} = {}) {
  const host = new ViewHost({root:artifactRoot});
  const registry = new ViewInstances();
  const bridge = {
    getProjectRoot:() => artifactRoot,
    start:async () => {},
    viewHostLifecycle:() => ({bridgeIncarnation:"owned-main-fixture", generation:1}),
    request:vi.fn(async (_action:string, payload:Identity) => over.reply ? over.reply(payload) : fixtureResponse(payload)),
  };
  const route = routeFactory({bridge, viewHost:host, viewInstances:registry, samePath, path, executors:new Map(), stopBeforeStart:new Set(),
    prepareViewResolution:over.prepare ?? prepareViewResolution, assertCoreResponse:(_action:string, result:unknown)=>result}) as
      (action:string, payload:Record<string, unknown>)=>Promise<{view:Identity & {interactionId:string; url:string; projectRoot?:string; bindingToken?:string}}>;
  return {host, registry, route, bridge};
}
const bindings = (host:ViewHost) => host.bindings().map(({token,sessionId,revision})=>({token,sessionId,revision}));
const idToRevoke = (interactionId: string) => ({interactionId});
const hasLease = (registry:ViewInstances, view:Identity & {interactionId:string}) => registry.require(view);

it("lets newer read B commit while A is still pending, rejects late A before any binding changes", async () => {
  const entered = deferred<void>(), readA = deferred<ReturnType<typeof fixtureResponse>>();
  const {host, registry, route} = testRoute({reply:owner=>{
    if (owner.revision===1) {entered.resolve(); return readA.promise;}
    return fixtureResponse(owner, "b");
  }});
  const a = route("getView", expected);
  const aResult = a.then(value=>({value}), error=>({error: String(error)}));
  await entered.promise;
  const b = (await route("getView", {...expected, revision:2})).view;
  const before = bindings(host);
  expect(before).toHaveLength(1);
  expect(before[0].revision).toBe(2);
  expect(b.projectRoot).toBeUndefined();
  expect(b.bindingToken).toBeUndefined();
  readA.resolve(fixtureResponse(expected, "a"));
  expect(await aResult).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(bindings(host)).toEqual(before);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("rechecks the authoritative ticket after mocked host I/O and immediately before publication", async () => {
  const entered = deferred<void>(), gate = deferred<void>();
  fsMock.realpath.mockImplementation(async p => {
    if (p === directory("a-delayed")) {entered.resolve(); await gate.promise;}
    return String(p);
  });
  const {host, registry, route} = testRoute({reply:owner=>fixtureResponse(owner, owner.revision===1 ? "a-delayed" : "b")});
  const a = route("getView", expected);
  const aResult = a.then(value=>({value}), error=>({error: String(error)}));
  await entered.promise;
  const b = (await route("getView", {...expected, revision:2})).view;
  const before = bindings(host);
  gate.resolve();
  expect(await aResult).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(bindings(host)).toEqual(before);
  expect(() => hasLease(registry, b)).not.toThrow();
  expect(fsMock.open).not.toHaveBeenCalled();
});

it("keeps unrelated authorized slots and releases only the token tied to the interaction ID", async () => {
  const {host, registry, route, bridge} = testRoute();
  const a = (await route("getView", expected)).view;
  expect(bridge.request).toHaveBeenCalledWith("getView", expected);
  const b = (await route("getView", {...expected, sessionId:"fixture-b"})).view;
  const before = bindings(host);
  expect(before.map(x=>x.sessionId)).toEqual(["fixture-a","fixture-b"]);
  const newerA = (await route("getView", {...expected, revision:2})).view;
  expect(() => hasLease(registry, a)).toThrow(/expired/);
  await route("releaseView", idToRevoke(a.interactionId));
  expect(bindings(host).map(x=>[x.sessionId,x.revision])).toEqual([["fixture-b",1],["fixture-a",2]]);
  await route("releaseView", idToRevoke(newerA.interactionId));
  expect(bindings(host)).toEqual([before[1]]);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it.each([
  {...expected, sessionId:"other-session"},
  {...expected, viewId:"other-view"},
  {...expected, revision:2},
])("rejects mismatched resolution owner/revision before retaining or binding any artifact", async actual => {
  const {host, route} = testRoute({reply:() => fixtureResponse(actual)});
  await expect(route("getView", expected)).rejects.toThrow(/does not match/);
  expect(host.bindings()).toHaveLength(0);
  expect(fsMock.realpath).not.toHaveBeenCalled();
});

it("rolls back only its own binding if reset happens after publication but before delivery", async () => {
  const entered = deferred<void>(), gate = deferred<void>();
  const prepare:typeof prepareViewResolution = async (...args) => {
    const value = await prepareViewResolution(...args);
    if (value.sessionId === expected.sessionId) { entered.resolve(); await gate.promise; }
    return value;
  };
  const {host, registry, route} = testRoute({prepare});
  const a = route("getView", expected);
  const result = a.then(value=>({value}), error=>({error: String(error)}));
  await entered.promise;
  const old = bindings(host)[0];
  registry.clear();
  // Reset may precede native storage cleanup; test exact rollback survives an intentionally still-present old binding.
  const b = (await route("getView", {...expected, sessionId:"fixture-b"})).view;
  expect(bindings(host).some(x=>x.token===old.token)).toBe(true);
  const newBinding = bindings(host).find(x=>x.sessionId==="fixture-b");
  gate.resolve();
  expect(await result).toEqual({error:expect.stringMatching(/expired/)});
  expect(bindings(host)).toEqual([newBinding]);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("never binds a response that completes after the existing bridge/session reset", async () => {
  const entered = deferred<void>(), wait = deferred<ReturnType<typeof fixtureResponse>>();
  const {host, registry, route} = testRoute({reply:()=>{
    entered.resolve(); return wait.promise;
  }});
  const a = route("getView", expected);
  const result = a.then(value=>({value}), error=>({error: String(error)}));
  await entered.promise;
  registry.clear();
  host.releaseAll();
  wait.resolve(fixtureResponse(expected));
  expect(await result).toEqual({error:expect.stringMatching(/expired/)});
  expect(bindings(host)).toEqual([]);
});

it("lets unrelated authorized views sharing a view identifier resolve independently while A remains pending", async () => {
  const entered = deferred<void>(), readA = deferred<ReturnType<typeof fixtureResponse>>();
  const {host, registry, route} = testRoute({reply: owner => {
    if (owner.sessionId === "fixture-a") { entered.resolve(); return readA.promise; }
    return fixtureResponse(owner, "b");
  }});
  const aPending = route("getView", expected);
  await entered.promise;
  const b = (await route("getView", {...expected, sessionId:"fixture-b"})).view;
  expect(bindings(host).map(x=>x.sessionId)).toEqual(["fixture-b"]);
  readA.resolve(fixtureResponse(expected, "a"));
  const a = (await aPending).view;
  expect(bindings(host).map(x=>x.sessionId)).toEqual(["fixture-b","fixture-a"]);
  expect(() => hasLease(registry, a)).not.toThrow();
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("requires a valid owner intake before starting SDK, without binding or resetting an existing owner", async () => {
  const {host, registry, route, bridge} = testRoute();
  const a = (await route("getView", expected)).view;
  const before = bindings(host);
  bridge.request.mockClear();
  await expect(route("getView", {...expected, revision:0})).rejects.toThrow(/Invalid view owner or revision/);
  expect(bridge.request).not.toHaveBeenCalled();
  expect(bindings(host)).toEqual(before);
  expect(() => hasLease(registry, a)).not.toThrow();
});

it.each([false, true])("keeps the public legacy latest read (explicit session: %s)", async explicitSession => {
  const latest = {...expected, revision:7};
  const jsonState = {revision:2, state:{cells:[1,2], status:"ready"}, updated_at:"2026-12-20T00:00:00Z"};
  const reply = fixtureResponse(latest);
  const {host, registry, route, bridge} = testRoute({reply:()=>({
    ...reply, view:{...reply.view, mimeType:"text/html", mcpApp:null, state:jsonState, callableTools:[], toolCalls:[]},
  })});
  const payload = {viewId:expected.viewId, ...(explicitSession ? {sessionId:expected.sessionId} : {})};
  const result = await route("getView", payload);
  expect(bridge.request).toHaveBeenCalledWith("getView", payload);
  expect(result.view).toMatchObject({...latest, mcpApp:null, state:jsonState, callableTools:[], toolCalls:[]});
  expect(JSON.stringify(result)).not.toContain(artifactRoot);
  expect(host.bindings()).toHaveLength(1);
  expect(() => hasLease(registry, result.view)).not.toThrow();
  expect(fsMock.open).not.toHaveBeenCalled();
});

it.each([false,true])("orders an omitted-session read against a known same owner (older omitted: %s)", async olderOmitted => {
  const entered = deferred<void>(), older = deferred<ReturnType<typeof fixtureResponse>>();
  const {host, registry, route} = testRoute({reply: payload=>{
    if ("olderFixture" in payload) {entered.resolve(); return older.promise;}
    return fixtureResponse({...expected, revision:2}, "b");
  }});
  const a = route("getView", {...(olderOmitted ? {viewId:expected.viewId} : expected), olderFixture:true});
  const aResult = a.then(value=>({value}), error=>({error:String(error)}));
  const stated = await Promise.race([entered.promise.then(()=>"entered"), aResult.then(()=>"rejected-before-read")]);
  expect(stated).toBe("entered");
  const b = (await route("getView", olderOmitted ? {...expected, revision:2} : {viewId:expected.viewId})).view;
  const now = bindings(host);
  older.resolve(fixtureResponse(expected, "a"));
  expect(await aResult).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(bindings(host)).toEqual(now);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("does not attach a missing-session request to an unrelated known session", async () => {
  const entered = deferred<void>(), older = deferred<ReturnType<typeof fixtureResponse>>();
  const {host, registry, route} = testRoute({reply: payload=>{
    if (!payload.sessionId) {entered.resolve(); return older.promise;}
    return fixtureResponse({...expected, sessionId:"known-b"}, "b");
  }});
  const a = route("getView", {viewId:expected.viewId});
  const aResult = a.then(value=>({value}), error=>({error:String(error)}));
  expect(await Promise.race([entered.promise.then(()=>"entered"), aResult.then(()=>"rejected-before-read")])).toBe("entered");
  const b = (await route("getView", {...expected, sessionId:"known-b"})).view;
  older.resolve(fixtureResponse(expected, "a"));
  const result = await aResult;
  expect(result).toHaveProperty("value.view.sessionId", expected.sessionId);
  expect(bindings(host).map(item => item.sessionId)).toEqual(["known-b",expected.sessionId]);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("honors original explicit noncurrent project routing without rebinding interaction authority", async () => {
  const explicit = path.resolve("another-authorized-project");
  const storeB = path.resolve("trusted-kernel-store-b");
  const {host, registry, route, bridge} = testRoute({reply: payload=>{
    const out = fixtureResponse(expected, "a");
    if ("projectRoot" in payload && payload.projectRoot === explicit) {
      return {...out, resolved:{directory:path.join(storeB,"fixture"),viewsRoot:storeB,entry:"index.html"}};
    }
    return out;
  }});
  const a = (await route("getView", expected)).view;
  const b = (await route("getView", {viewId:expected.viewId, projectRoot:explicit})).view;
  expect(bridge.request).toHaveBeenCalledWith("getView", {viewId:expected.viewId, projectRoot:explicit});
  expect(registry.require(b).projectRoot).toBe(artifactRoot); // same selected-bridge authority as pre-change main.
  expect(bindings(host)).toHaveLength(2);
  await route("releaseView", idToRevoke(a.interactionId));
  expect(bindings(host)).toHaveLength(1);
  expect(() => hasLease(registry, b)).not.toThrow();
});

it("does not permissively bind a plain JSON fragment lacking the authoritative managed entry", async () => {
  const {host, route} = testRoute({reply:()=>({type:"view.resolved", view:expected}) as ReturnType<typeof fixtureResponse>});
  await expect(route("getView", expected)).rejects.toThrow(/missing its authoritative path block/);
  expect(host.bindings()).toHaveLength(0);
});

it("uses the authoritative canonical store to compare differently spelled explicit roots", async () => {
  const entered = deferred<void>(), aGate = deferred<ReturnType<typeof fixtureResponse>>();
  const aliasA = path.resolve("synthetic-open-alias-a"), aliasB = path.resolve("synthetic-open-alias-b");
  const {host, registry, route} = testRoute({reply: payload=>{
    if ("projectRoot" in payload && payload.projectRoot === aliasA) {entered.resolve();return aGate.promise;}
    return fixtureResponse({...expected,revision:2},"b");
  }});
  const a = route("getView", {...expected, projectRoot:aliasA});
  const aResult = a.then(value=>({value}), error=>({error:String(error)}));
  await entered.promise;
  const b = (await route("getView", {...expected,revision:2,projectRoot:aliasB})).view;
  const existing = bindings(host);
  aGate.resolve(fixtureResponse(expected, "a"));
  expect(await aResult).toEqual({error:expect.stringMatching(/expired|superseded/)});
  expect(bindings(host)).toEqual(existing);
  expect(() => hasLease(registry, b)).not.toThrow();
});
