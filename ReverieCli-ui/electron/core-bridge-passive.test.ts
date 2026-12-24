
import { EventEmitter } from "node:events";
import { PassThrough } from "node:stream";
import { beforeEach, expect, it, vi } from "vitest";
import { CoreBridge } from "./core-bridge";
const mocks=vi.hoisted(()=>({ spawn:vi.fn(), shutdown:vi.fn() }));
vi.mock("node:child_process",()=>({spawn:mocks.spawn}));
vi.mock("node:fs",()=>({existsSync:()=>true,mkdirSync:()=>{}}));
vi.mock("./core-shutdown",()=>({requestCoreShutdown:mocks.shutdown}));
class FakeChild extends EventEmitter {
  stdout=new PassThrough(); stderr=new PassThrough(); stdin=new PassThrough();
  exitCode:number|null=null; signalCode:string|null=null; killed=false;
  finish(code=0) { this.exitCode=code; this.emit("exit",code,null); }
}
let fakeChildren: FakeChild[];
beforeEach(()=>{
  fakeChildren=[];
  mocks.spawn.mockReset().mockImplementation(()=>{
    const child=new FakeChild(); fakeChildren.push(child);
    queueMicrotask(()=>child.stdout.write('{"type":"ready","capabilities":{"actions":["getView"]}}\n'));
    return child;
  });
  mocks.shutdown.mockReset().mockImplementation(async(child: FakeChild)=>{child.finish(); return true;});
});
const fakeBridge=()=>new CoreBridge("C:/synthetic/project","C:/synthetic/core","C:/synthetic/mock.exe",vi.fn(),
  {settingsPath:"C:/synthetic/t",tempRoot:"C:/synthetic/t",discoveryRoots:[],log:vi.fn()});
it("canonical passive restart emits only one old-generation notice; existing stop/start behavior remains explicit",async()=>{
  const bridge=fakeBridge();
  const absent=vi.fn(), open=vi.fn();
  bridge.onPassiveViewBridgeClosed=absent;
  await bridge.start();
  const old=bridge.viewHostLifecycle();
  expect(old?.generation).toBe(1);
  bridge.onPassiveViewBridgeClosed=open;
  await bridge.restart();
  const newer=bridge.viewHostLifecycle();
  expect(newer).toEqual({...old,generation:2});
  expect(open.mock.calls).toEqual([[{type:"desktop.view-bridge-closed",bridgeIncarnation:old?.bridgeIncarnation,closedThrough:1,reason:"restarted"}]]);
  fakeChildren[0].finish();
  expect(open).toHaveBeenCalledTimes(1);
  expect(newer).toEqual(bridge.viewHostLifecycle());
  expect(absent).not.toHaveBeenCalled();
  expect(mocks.spawn).toHaveBeenCalledTimes(2);
  await bridge.stop("fixture closing",true,true);
  expect(mocks.spawn).toHaveBeenCalledTimes(2);
  expect(bridge.viewHostLifecycle()).toBeNull();
  expect(open.mock.calls[1][0]).toMatchObject({reason:"closed",closedThrough:2});
  expect(open).toHaveBeenCalledTimes(2);
});
it("abrupt owned exit marks the generation closed before rejecting an already pending read, and never auto starts", async()=>{
  const bridge=fakeBridge(), seen:string[]=[];
  bridge.onPassiveViewBridgeClosed=n=>{
    seen.push(n.reason);
    expect(bridge.viewHostLifecycle()).toBeNull();
  };
  await bridge.start();
  const written=new Promise<void>(done=>fakeChildren[0].stdin.once("data",()=>done()));
  const pending=bridge.request("getView",{sessionId:"fixture"})
    .catch((e:Error)=>{seen.push("read-rejected");return e;});
  await written;
  fakeChildren[0].finish(1);
  expect(await pending).toMatchObject({message:"Reverie core exited (1)"});
  expect(seen).toEqual(["exited","read-rejected"]);
  expect(mocks.spawn).toHaveBeenCalledTimes(1);
  expect(bridge.viewHostLifecycle()).toBeNull();
});
it("a different shared bridge or worker has a distinct owner lineage",async()=>{
  const main=fakeBridge(), worker=fakeBridge();
  const noticed=vi.fn(); main.onPassiveViewBridgeClosed=noticed;
  await main.start(); await worker.start();
  expect(main.viewHostLifecycle()?.bridgeIncarnation).not.toBe(worker.viewHostLifecycle()?.bridgeIncarnation);
  fakeChildren[1].finish();
  expect(noticed).not.toHaveBeenCalled();
  expect(main.viewHostLifecycle()?.generation).toBe(1);
  await main.stop("fixture closing",true,true);
});

