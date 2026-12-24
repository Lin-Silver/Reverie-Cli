// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import type { DesktopState } from "./types";

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const goal=(title:string)=>({title,conditions:"Actual tests pass",steps:[],validationCommands:"",revisions:[]});
const props={root:"C:/test",sessionId:"first",running:false,state:{workspace:{mode:"reverie"}} as DesktopState,onDraft:vi.fn(),onNavigate:vi.fn()};
function response(operation:string,title:string){return operation==="goal"?{goal:goal(title)}:operation==="terminals"?{terminals:[]}:operation==="actions"?{actions:[]}:operation==="runs"?{runs:[]}:{notifications:[],muted:false,supported:false};}

it("ignores a prior conversation refresh that resolves after the new owner",async()=>{
  let finish!:(value:unknown)=>void;
  const workbench=vi.fn((operation:string,payload:{sessionId:string})=>payload.sessionId==="first" && operation==="goal"?new Promise(resolve=>finish=resolve):Promise.resolve(response(operation,payload.sessionId)));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  const mounted=render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"目标与计划"}));
  await waitFor(()=>expect(workbench).toHaveBeenCalledTimes(5));
  mounted.rerender(<SessionWorkbench {...props} sessionId="second"/>);
  await waitFor(()=>expect((screen.getByRole("textbox",{name:"目标"}) as HTMLInputElement).value).toBe("second"));
  await act(async()=>finish({goal:goal("stale first")}));
  expect((screen.getByRole("textbox",{name:"目标"}) as HTMLInputElement).value).toBe("second");
});

it("does not overwrite an edited goal with a pending refresh",async()=>{
  let finish!:(value:unknown)=>void;let requests=0;
  const workbench=vi.fn((operation:string)=>operation==="goal" && requests++?new Promise(resolve=>finish=resolve):Promise.resolve(response(operation,"Saved")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"目标与计划"}));
  const field=await screen.findByRole("textbox",{name:"目标"});
  fireEvent.click(screen.getByRole("button",{name:"刷新"}));
  fireEvent.change(field,{target:{value:"Edited locally"}});
  await act(async()=>finish({goal:goal("Old server value")}));
  expect((field as HTMLInputElement).value).toBe("Edited locally");
});

function deferredRunList(){
  let resolve!:(result:unknown)=>void,reject!:(failure:Error)=>void;
  const promise=new Promise((yes,no)=>{resolve=yes;reject=no;});
  return {promise,resolve,reject};
}

it("distinguishes pending and failed run inventory from an explicitly confirmed empty retry",async()=>{
  const initial=deferredRunList(),retry=deferredRunList();
  const runReads=vi.fn().mockReturnValueOnce(initial.promise).mockReturnValueOnce(retry.promise);
  const workbench=vi.fn((operation:string)=>operation==="runs"?runReads():Promise.resolve(response(operation,"scope")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
  expect(screen.queryByText("暂无运行记录")).toBeNull();
  await act(async()=>initial.reject(new Error("Fixture run inventory offline")));
  expect(screen.getByRole("alert").textContent).toContain("Fixture run inventory offline");
  expect(screen.queryByText("暂无运行记录")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"刷新"}));
  expect(screen.queryByText("暂无运行记录")).toBeNull();
  await act(async()=>retry.resolve({runs:[]}));
  expect(screen.getByText("暂无运行记录")).toBeTruthy();
  expect(runReads).toHaveBeenCalledTimes(2);
  expect(workbench.mock.calls.map(([op])=>op).sort()).toEqual(["actions","actions","goal","goal","notifications","notifications","runs","runs","terminals","terminals"]);
});

it("labels same-owner run rows as the last confirmed snapshot after a failed refresh and hides them for a new session",async()=>{
  const retry=deferredRunList(),next=deferredRunList();
  const row={id:"old-run",sessionId:"first",state:"finished",model:"fixture-model",branch:"fixture-branch",createdAt:"2026-01-01",pid:7};
  const runReads=vi.fn().mockResolvedValueOnce({runs:[row]}).mockReturnValueOnce(retry.promise).mockReturnValueOnce(next.promise);
  const workbench=vi.fn((operation:string)=>operation==="runs"?runReads():Promise.resolve(response(operation,"scope")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  const view=render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
  expect(await screen.findByRole("button",{name:/fixture-model/})).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"刷新"}));
  await act(async()=>retry.reject(new Error("Fixture refresh offline")));
  expect(screen.getByRole("button",{name:/fixture-model/})).toBeTruthy();
  expect(screen.getByText("刷新失败。以下是上次确认的运行记录。")).toBeTruthy();
  view.rerender(<SessionWorkbench {...props} sessionId="second"/>);
  expect(screen.queryByRole("button",{name:/fixture-model/})).toBeNull();
  expect(screen.queryByText("刷新失败。以下是上次确认的运行记录。")).toBeNull();
  expect(screen.queryByText("暂无运行记录")).toBeNull();
  await act(async()=>next.resolve({runs:[]}));
  expect(screen.getByText("暂无运行记录")).toBeTruthy();
});

it("does not let an old first-visit failure erase a confirmed result after ordinary to AiO to ordinary with the same session ID",async()=>{
  const oldest=deferredRunList(),middle=deferredRunList(),latest=deferredRunList();
  const runReads=vi.fn().mockReturnValueOnce(oldest.promise).mockReturnValueOnce(middle.promise).mockReturnValueOnce(latest.promise);
  const workbench=vi.fn((operation:string,payload:{projectRoot:string;sessionId:string;assistantId?:string})=>operation==="runs"?runReads(payload):Promise.resolve(response(operation,"scope")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  const view=render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
  view.rerender(<SessionWorkbench {...props} assistantId="aio"/>);
  view.rerender(<SessionWorkbench {...props}/>);
  await act(async()=>latest.resolve({runs:[]}));
  expect(screen.getByText("暂无运行记录")).toBeTruthy();
  await act(async()=>oldest.reject(new Error("Old first-visit failure")));
  await act(async()=>middle.reject(new Error("Old other-session failure")));
  expect(screen.getByText("暂无运行记录")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(runReads.mock.calls.map(([owner])=>owner)).toEqual([{projectRoot:props.root,sessionId:props.sessionId},{projectRoot:props.root,sessionId:props.sessionId,assistantId:"aio"},{projectRoot:props.root,sessionId:props.sessionId}]);
});

it("ignores a superseded polling error after an explicit same-owner refresh confirms no runs",async()=>{
  vi.useFakeTimers();
  try{
    const older=deferredRunList(),newer=deferredRunList();
    const runReads=vi.fn().mockResolvedValueOnce({runs:[]}).mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise);
    const workbench=vi.fn((operation:string)=>operation==="runs"?runReads():Promise.resolve(response(operation,"scope")));
    Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
    render(<SessionWorkbench {...props}/>);
    fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
    await act(async()=>{});
    expect(screen.getByText("暂无运行记录")).toBeTruthy();
    await act(async()=>{await vi.advanceTimersByTimeAsync(2500);});
    expect(runReads).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button",{name:"刷新"}));
    await act(async()=>newer.resolve({runs:[]}));
    expect(screen.getByText("暂无运行记录")).toBeTruthy();
    await act(async()=>older.reject(new Error("Superseded polling error")));
    expect(screen.getByText("暂无运行记录")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(runReads).toHaveBeenCalledTimes(3);
  }finally{
    cleanup();
    vi.useRealTimers();
  }
});

it("confirms an empty run list even when the sibling notifications read fails first",async()=>{
  const recent=deferredRunList(),notifications=deferredRunList();
  const workbench=vi.fn((operation:string)=>operation==="runs"?recent.promise:operation==="notifications"?notifications.promise:Promise.resolve(response(operation,"scope")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
  await act(async()=>notifications.reject(new Error("Fixture notifications unavailable")));
  expect(screen.getByRole("alert").textContent).toContain("Fixture notifications unavailable");
  expect(screen.queryByText("无法读取运行记录。可刷新重试。")).toBeNull();
  expect(screen.queryByText("暂无运行记录")).toBeNull();
  await act(async()=>recent.resolve({runs:[]}));
  expect(screen.getByText("暂无运行记录")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("Fixture notifications unavailable");
  expect(workbench.mock.calls.map(([op])=>op).sort()).toEqual(["actions","goal","notifications","runs","terminals"]);
});

it("keeps newly confirmed rows when a sibling terminal directory read reports EACCES later",async()=>{
  const terminals=deferredRunList();
  const row={id:"fresh-run",sessionId:"first",state:"finished",model:"new-fixture-model",branch:"fixture-branch",createdAt:"2026-01-01",pid:7};
  const workbench=vi.fn((operation:string)=>operation==="terminals"?terminals.promise:operation==="runs"?Promise.resolve({runs:[row]}):Promise.resolve(response(operation,"scope")));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  render(<SessionWorkbench {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"运行记录"}));
  expect(await screen.findByRole("button",{name:/new-fixture-model/})).toBeTruthy();
  await act(async()=>terminals.reject(new Error("Fixture terminal directory EACCES")));
  expect(screen.getByRole("alert").textContent).toContain("Fixture terminal directory EACCES");
  expect(screen.getByRole("button",{name:/new-fixture-model/})).toBeTruthy();
  expect(screen.queryByText("刷新失败。以下是上次确认的运行记录。")).toBeNull();
  expect(screen.queryByText("无法读取运行记录。可刷新重试。")).toBeNull();
  expect(workbench.mock.calls.map(([op])=>op).sort()).toEqual(["actions","goal","notifications","runs","terminals"]);
});
