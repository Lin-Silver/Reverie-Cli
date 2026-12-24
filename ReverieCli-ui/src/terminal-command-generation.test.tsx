// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import { submitMarkdownCommand } from "./markdown-command";
import { MarkdownTerminalSelectionContext } from "./markdown-terminal-selection";
import type { DesktopState } from "./types";
import { TerminalManager, type ProjectAction, type TerminalRecord } from "../electron/session-workspace";

const saved=vi.hoisted(()=>({spawn:vi.fn(),readdir:vi.fn(),readFile:vi.fn(),open:vi.fn()}));
vi.mock("node-pty",()=>({spawn:saved.spawn}));
vi.mock("node:fs/promises",()=>{
  const fs={readdir:saved.readdir,readFile:saved.readFile,open:saved.open};
  return {default:fs,...fs};
});

const device=vi.hoisted(()=>({input:undefined as ((data:string)=>void)|undefined,key:undefined as ((event:KeyboardEvent)=>boolean)|undefined,selection:""}));
vi.mock("@xterm/xterm",()=>({Terminal:class {
  cols=80;rows=24;options={};host?:HTMLElement;
  open(host:HTMLElement){this.host=host;} loadAddon(){} focus(){} clear(){} dispose(){if(this.host)this.host.textContent="";}
  write(text:string){if(this.host)this.host.textContent+=text;} hasSelection(){return device.selection.length>0;} getSelection(){return device.selection;}
  private input?: (text:string)=>void;
  paste(text:string){this.input?.(text);}
  onData(callback:(text:string)=>void){
    this.input=callback;device.input=callback;
    return {dispose:()=>{this.input=undefined;if(device.input===callback)device.input=undefined;}};
  }
  onSelectionChange(){return {dispose(){}};}
  attachCustomKeyEventHandler(callback:(event:KeyboardEvent)=>boolean){device.key=callback;}
}}));
vi.mock("@xterm/addon-fit",()=>({FitAddon:class {fit(){}}}));
vi.mock("@xterm/addon-search",()=>({SearchAddon:class {findNext(){}}}));
const owner={projectRoot:"G:/中文 项目",sessionId:"reply",assistantId:"aio" as const};
const first:TerminalRecord={...owner,id:"same-tab",requestId:"run-1",language:"python",pid:22,cwd:owner.projectRoot,shell:"python",logPath:"tab.log",createdAt:"first",state:"running"};
const second:TerminalRecord={...first,requestId:"run-2",pid:23,createdAt:"second"};
const workbench=vi.fn(),readText=vi.fn(),writeText=vi.fn<(value:string)=>Promise<void>>();
const listeners=new Set<(event:Record<string,unknown>)=>void>();
let current:TerminalRecord;
const events=(operation:string)=>workbench.mock.calls.filter(([op])=>op===operation).map(([,payload])=>payload);
const log=()=>document.querySelector(".terminal-host")?.textContent;
function pane(terminal:TerminalRecord){
  current=terminal;
  return <MarkdownTerminalSelectionContext.Provider value={{owner,terminal}}>
    <SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} running={false} state={{workspace:{mode:"reverie"}} as DesktopState} onDraft={vi.fn()} onNavigate={vi.fn()}/>
  </MarkdownTerminalSelectionContext.Provider>;
}
beforeEach(()=>{
  vi.stubGlobal("ResizeObserver",class {observe(){} disconnect(){}});
  workbench.mockImplementation(async(op:string)=>{
    if(op==="terminal-read")return {text:current===first?"old":"old + exit 7 + new",sequence:1,record:current};
    if(op==="terminals")return {terminals:[current]};
    if(op==="notifications")return {notifications:[],muted:false,supported:false};
    return {actions:[],runs:[],goal:null};
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench,onEvent:(fn:(event:Record<string,unknown>)=>void)=>{listeners.add(fn);return ()=>listeners.delete(fn);}}});
  Object.defineProperty(navigator,"clipboard",{configurable:true,value:{readText,writeText}});
});
afterEach(()=>{cleanup();device.selection="";listeners.clear();vi.resetAllMocks();vi.unstubAllGlobals();});
it.each([
  {assistantId:undefined,state:"exited" as const,label:"退出码 7"},
  {assistantId:"aio" as const,state:"running" as const,label:"中断待核对"},
])("fits a cold terminal without a false owner error or a command replay ($state)",async({assistantId,state,label})=>{
  const record={...first,assistantId,state,...(state==="exited"?{exitCode:7}:{})};
  saved.readdir.mockResolvedValue([record.id+".log.json"]);
  saved.readFile.mockResolvedValue(JSON.stringify(record));
  saved.open.mockImplementation(async(file:string)=>{
    const data=Buffer.from(file.endsWith(record.id+".log")?"保留的输出":"");
    return {stat:async()=>({size:data.length}),read:async(buffer:Buffer)=>({bytesRead:data.copy(buffer)}),close:vi.fn()};
  });
  const manager=new TerminalManager(vi.fn());
  const other=workbench.getMockImplementation()!;
  workbench.mockImplementation(async(op,p)=>{
    if(op==="terminals")return {terminals:await manager.load(p.projectRoot,p.sessionId,p.assistantId)};
    if(op==="terminal-read")return manager.read(p.id,p.projectRoot,p.sessionId,p.assistantId,p.requestId);
    if(op==="terminal-resize")return manager.resize(p.id,p.projectRoot,p.sessionId,p.cols,p.rows,p.assistantId,p.requestId);
    return other(op,p);
  });
  const frame=vi.fn();vi.stubGlobal("requestAnimationFrame",frame);
  render(<SessionWorkbench root={record.projectRoot} sessionId={record.sessionId} assistantId={assistantId} running={false}
    state={{workspace:{mode:"reverie"}} as DesktopState} onDraft={vi.fn()} onNavigate={vi.fn()}/>);
  await waitFor(()=>expect(log()).toBe("保留的输出"));
  expect(screen.getByRole("button",{name:"python · 22 · "+label})).toBeTruthy();
  await act(async()=>{frame.mock.calls.at(-1)![0](0);device.input?.("ignored");});
  expect(events("terminal-resize")).toEqual([{projectRoot:record.projectRoot,sessionId:record.sessionId,
    ...(assistantId?{assistantId}:{}),id:record.id,requestId:record.requestId,cols:80,rows:24}]);
  expect(screen.queryByRole("alert")).toBeNull();expect(log()).toBe("保留的输出");
  expect(screen.queryByRole("button",{name:"结束进程"})).toBeNull();
  for(const op of ["terminal-run-block","terminal-create","terminal-write","terminal-close","action-run"])expect(events(op)).toEqual([]);
  expect(saved.spawn).not.toHaveBeenCalled();expect(manager.active()).toEqual([]);
});
it("rejects a stale command acknowledgement inside an otherwise correct owner",async()=>{
  const request={...owner,requestId:second.requestId!,language:"python" as const,code:"print(7)"};
  workbench.mockResolvedValueOnce({...request,status:"submitted",reused:true,terminal:first});
  await expect(submitMarkdownCommand(request)).rejects.toThrow(/归属/);
  expect(events("terminal-run-block")).toEqual([request]);
});
it("uses the readback exit when the command exited before the first subscription",async()=>{
  const original=workbench.getMockImplementation()!;
  let pending!:(value:unknown)=>void;
  workbench.mockImplementation(async(op:string)=>op==="terminals"?new Promise(resolve=>{pending=resolve;}):op==="terminal-read"?{record:{...first,state:"exited",exitCode:7},text:"fast failure",sequence:1}:original(op));
  render(pane(first));await waitFor(()=>expect(log()).toContain("fast failure"));
  expect(await screen.findByRole("button",{name:/python · 22 · 退出码 7/})).toBeTruthy();
  await act(async()=>pending({terminals:[first]}));
  expect(screen.getByRole("button",{name:/python · 22 · 退出码 7/})).toBeTruthy();
  expect(screen.queryByRole("button",{name:"结束进程"})).toBeNull();
  await act(async()=>device.input?.("ignored"));expect(events("terminal-write")).toEqual([]);
});
it("discards a wrong generation in the read response before showing its output",async()=>{
  const original=workbench.getMockImplementation()!;
  let reply!:(result:{record:TerminalRecord;text:string;sequence:number})=>void;
  workbench.mockImplementation(async(op:string)=>op==="terminal-read"
    ? new Promise<{record:TerminalRecord;text:string;sequence:number}>(resolve=>{reply=resolve;})
    : original(op));
  render(pane(second));await waitFor(()=>expect(events("terminal-read")).toHaveLength(1));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(log()).not.toContain("foreign output");
  await act(async()=>reply({record:first,text:"foreign output",sequence:7}));
  expect((await screen.findByRole("alert")).textContent).toContain("终端记录与当前命令不一致，请刷新终端。");
  expect(log()).not.toContain("foreign output");
  expect(events("terminal-run-block")).toEqual([]);
  expect(events("terminal-write")).toEqual([]);
});

it("binds the selected run to history read, resize, manual input and confirmed close",async()=>{
  render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  const selected={...owner,id:first.id,requestId:first.requestId};
  expect(events("terminal-read")).toEqual([selected]);
  await waitFor(()=>expect(events("terminal-resize")).toContainEqual({...selected,cols:80,rows:24}));
  await act(async()=>device.input?.("\x03"));expect(events("terminal-write")).toEqual([{...selected,data:"\x03"}]);
  fireEvent.click(screen.getByRole("button",{name:"结束进程"}));fireEvent.click(screen.getByRole("button",{name:"确认"}));
  await waitFor(()=>expect(events("terminal-close")).toEqual([{...selected,confirmed:true}]));
});
it("reloads retained output when the same tab gets a new process and drops delayed paste",async()=>{
  const view=render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  let resume!:(text:string)=>void;readText.mockImplementationOnce(()=>new Promise<string>(resolve=>{resume=resolve;}));
  expect(device.key?.(new KeyboardEvent("keydown",{ctrlKey:true,shiftKey:true,code:"KeyV"}))).toBe(false);
  view.rerender(pane(second));await act(async()=>resume("first only"));
  expect(events("terminal-write")).toEqual([]);
  await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  readText.mockResolvedValueOnce("second only");await act(async()=>{device.key?.(new KeyboardEvent("keydown",{ctrlKey:true,shiftKey:true,code:"KeyV"}));});
  expect(events("terminal-write")).toEqual([{...owner,id:second.id,requestId:second.requestId,data:"second only"}]);
  expect(events("terminal-run-block")).toEqual([]);
});
it("filters old output, errors and exits by request, even when tab id is identical",async()=>{
  render(pane(second));await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  const before=events("terminals").length;
  act(()=>listeners.forEach(fn=>{
    for(const requestId of [first.requestId,undefined]){
      fn({type:"terminal.data",terminalId:second.id,requestId,data:"unrelated"});
      fn({type:"terminal.error",terminalId:second.id,requestId,error:"stale"});
      fn({type:"terminal.exit",terminalId:second.id,requestId,record:{...first,exitCode:9}});
    }
    fn({type:"terminal.data",terminalId:second.id,requestId:second.requestId,data:"!"});
  }));
  expect(log()).toBe("old + exit 7 + new!");expect(screen.queryByRole("alert")).toBeNull();
  expect(events("terminals")).toHaveLength(before);
});
it("does not append a late read from the earlier command",async()=>{
  let resume!:(data:unknown)=>void;
  const original=workbench.getMockImplementation()!;
  workbench.mockImplementation(async(op:string)=>op==="terminal-read" && current===first?new Promise(resolve=>{resume=resolve;}):original(op));
  const view=render(pane(first));await waitFor(()=>expect(resume).toBeTypeOf("function"));
  view.rerender(pane(second));await act(async()=>resume({record:first,text:"late read",sequence:3}));
  await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  expect(events("terminal-run-block")).toEqual([]);
});

it("late subscription shows a read failure with the log and clears it for the next command",async()=>{
  const original=workbench.getMockImplementation()!;
  workbench.mockImplementation(async(op:string)=>op==="terminal-read" && current===first?
    {record:{...first,state:"exited",exitCode:7},text:"retained",sequence:1,persistenceError:"cleanup failed"}:original(op));
  const view=render(pane(first));await waitFor(()=>expect(log()).toBe("retained"));
  expect(screen.getByRole("alert").textContent).toContain("cleanup failed");
  expect(screen.getByRole("button",{name:/退出码 7/})).toBeTruthy();
  view.rerender(pane(second));await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  expect(screen.queryByRole("alert")).toBeNull();expect(events("terminal-run-block")).toEqual([]);
});
it("late subscription preserves a newer live error and a separate workbench error across tab changes",async()=>{
  let resume!:(data:unknown)=>void;const original=workbench.getMockImplementation()!;
  workbench.mockImplementation(async(op:string)=>{
    if(op==="terminal-read" && current===first)return new Promise(resolve=>{resume=resolve;});
    if(op==="terminal-create")throw new Error("create failed");
    return original(op);
  });
  const view=render(pane(first));await waitFor(()=>expect(resume).toBeTypeOf("function"));
  act(()=>listeners.forEach(fn=>fn({type:"terminal.error",terminalId:first.id,requestId:first.requestId,
    project_root:owner.projectRoot,session_id:owner.sessionId,assistant_id:owner.assistantId,error:"live failure"})));
  await act(async()=>resume({record:first,text:"log",sequence:1,persistenceError:"old failure"}));
  expect(screen.getByRole("alert").textContent).toContain("live failure");expect(log()).toBe("log");
  fireEvent.click(screen.getByRole("button",{name:"新终端"}));await screen.findByText("create failed");
  expect(screen.getAllByRole("alert")).toHaveLength(2);
  view.rerender(pane(second));await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  expect(screen.getByRole("alert").textContent).toBe("create failed");
});
it("keeps live terminal failures isolated when only the owner differs",async()=>{
  render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  const event={type:"terminal.error",terminalId:first.id,requestId:first.requestId,
    project_root:owner.projectRoot,session_id:owner.sessionId,assistant_id:owner.assistantId,error:"foreign failure"};
  for(const mismatch of [{project_root:"G:/other"},{session_id:"other"},{assistant_id:undefined}]){
    act(()=>listeners.forEach(fn=>fn({...event,...mismatch})));expect(screen.queryByRole("alert")).toBeNull();
  }
  act(()=>listeners.forEach(fn=>fn({...event,error:"selected failure"})));
  expect(screen.getByRole("alert").textContent).toBe("selected failure");expect(log()).toBe("old");
  act(()=>device.input?.("answer\r"));expect(events("terminal-write")).toEqual([{...owner,id:first.id,requestId:first.requestId,data:"answer\r"}]);
});
it("late subscription rejects persistence details from another owner",async()=>{
  const original=workbench.getMockImplementation()!;
  workbench.mockImplementation(async(op:string)=>op==="terminal-read"?{record:{...first,assistantId:undefined},text:"foreign log",persistenceError:"foreign error"}:original(op));
  render(pane(first));expect((await screen.findByRole("alert")).textContent).toContain("不一致");
  expect(document.body.textContent).not.toContain("foreign");expect(events("terminal-write")).toEqual([]);
});

const ordinaryTerminal:TerminalRecord={...first,projectRoot:"C:/ordinary-fixture",sessionId:"ordinary-fixture",assistantId:undefined,requestId:undefined,shell:"fixture-shell",language:undefined,createdAt:"2026-12-19T00:00:00.000Z"};
const ordinaryPane=()=> <SessionWorkbench root={ordinaryTerminal.projectRoot} sessionId={ordinaryTerminal.sessionId} running={false}
  state={{workspace:{mode:"reverie"}} as DesktopState} onDraft={vi.fn()} onNavigate={vi.fn()}/>;

it.each([
  [{state:"exited",exitCode:7},"退出码 7"],
  [{state:"interrupted"},"中断待核对"],
] as const)("shows an owned ordinary reopened terminal's definitive state before a stale list returns (%s)",async (finished,label)=>{
  const original=workbench.getMockImplementation()!;
  let readDone!:(receipt:unknown)=>void,oldList!:(receipt:unknown)=>void,listCount=0;
  vi.stubGlobal("requestAnimationFrame",vi.fn());
  workbench.mockImplementation(async(op,payload)=>{
    if(op==="terminals")return listCount++===0?{terminals:[ordinaryTerminal]}:new Promise(resolve=>{oldList=resolve;});
    if(op==="terminal-read")return new Promise(resolve=>{readDone=resolve;});
    return original(op,payload);
  });
  render(ordinaryPane());
  expect(await screen.findByRole("button",{name:/fixture-shell · 22 · 运行中/})).toBeTruthy();
  await waitFor(()=>expect(readDone).toBeTypeOf("function"));
  const refresh=screen.getByRole("button",{name:"刷新"});
  await waitFor(()=>expect((refresh as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(refresh);
  await waitFor(()=>expect(oldList).toBeTypeOf("function"));
  await act(async()=>readDone({record:{...ordinaryTerminal,...finished},text:"Synthetic retained output"}));
  expect(screen.getByRole("button",{name:"fixture-shell · 22 · "+label})).toBeTruthy();
  expect(screen.queryByRole("button",{name:"结束进程"})).toBeNull();
  await act(async()=>oldList({terminals:[ordinaryTerminal]}));
  expect(screen.getByRole("button",{name:"fixture-shell · 22 · "+label})).toBeTruthy();
  expect(screen.queryByRole("button",{name:"结束进程"})).toBeNull();
  expect(events("terminal-read")).toEqual([{id:ordinaryTerminal.id,projectRoot:ordinaryTerminal.projectRoot,sessionId:ordinaryTerminal.sessionId}]);
  for(const op of ["terminal-create","terminal-write","terminal-close","terminal-run-block","terminal-resize","action-run"]) expect(events(op)).toEqual([]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it.each([
  {id:"other-id"}, {projectRoot:"C:/other-fixture"},{sessionId:"other-session"}, {assistantId:"aio" as const},
])("does not take terminal status from a foreign ordinary read receipt (%o)",async scope=>{
  const original=workbench.getMockImplementation()!;
  vi.stubGlobal("requestAnimationFrame",vi.fn());
  workbench.mockImplementation(async(op,payload)=>{
    if(op==="terminals")return {terminals:[ordinaryTerminal]};
    if(op==="terminal-read")return {record:{...ordinaryTerminal,...scope,state:"exited",exitCode:9},text:"Neutral fixture"};
    return original(op,payload);
  });
  render(ordinaryPane());
  await waitFor(()=>expect(log()).toBe("Neutral fixture"));
  expect(screen.getByRole("button",{name:/fixture-shell · 22 · 运行中/})).toBeTruthy();
  expect(screen.queryByRole("button",{name:/退出码 9/})).toBeNull();
  for(const op of ["terminal-create","terminal-write","terminal-close","terminal-run-block","terminal-resize","action-run"]) expect(events(op)).toEqual([]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it.each([
  {caseName:"different PID", prior:{}, receipt:{pid:43}},
  {caseName:"different valid timestamp", prior:{}, receipt:{createdAt:"2026-12-19T00:00:01.000Z"}},
  {caseName:"both omit PID", prior:{pid:undefined}, receipt:{}},
  {caseName:"both have PID zero", prior:{pid:0}, receipt:{}},
  {caseName:"both have fractional PID", prior:{pid:2.5}, receipt:{}},
  {caseName:"both omit creation time", prior:{createdAt:undefined}, receipt:{}},
  {caseName:"both have an invalid creation timestamp", prior:{createdAt:"invalid"}, receipt:{}},
  {caseName:"both have an impossible calendar date", prior:{createdAt:"2026-02-30T00:00:00.000Z"}, receipt:{}},
])("does not promote a receipt with unproven ordinary terminal lifecycle ($caseName)",async ({prior,receipt})=>{
  const first={...ordinaryTerminal,...prior} as TerminalRecord;
  const candidate={...first,...receipt,state:"exited" as const,exitCode:9};
  const original=workbench.getMockImplementation()!;
  vi.stubGlobal("requestAnimationFrame",vi.fn());
  workbench.mockImplementation(async(op,payload)=>{
    if(op==="terminals")return {terminals:[first]};
    if(op==="terminal-read")return {record:candidate,text:"Fixture read complete"};
    return original(op,payload);
  });
  render(ordinaryPane());
  await waitFor(()=>expect(log()).toBe("Fixture read complete"));
  expect(screen.getByRole("button",{name:/fixture-shell.*运行中/})).toBeTruthy();
  expect(screen.queryByRole("button",{name:/退出码 9/})).toBeNull();
  for(const op of ["terminal-create","terminal-write","terminal-close","terminal-run-block","terminal-resize","action-run"]) expect(events(op)).toEqual([]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it.each([
  [{ state: "interrupted" }, "中断待核对"],
  [{ state: "interrupted", exitCode: 0, endedAt: "2026-12-20T04:00:00.000Z" }, "中断待核对"],
  [{ state: "exited", exitCode: 0, endedAt: "not-a-date" }, "验证通过 · 0"],
  [{ state: "exited", exitCode: 7, endedAt: "2026-12-20T04:00:00.000Z" }, "运行失败 · 7 · 2026-12-20T04:00:00.000Z"],
  [{ state: "exited" }, "退出码未知"],
] as const)("shows only confirmed exit details for an action record (%j)", async (receipt, expected) => {
  const action: ProjectAction = {
    id: "fake-action", name: "Synthetic action", command: "fixture description only",
    cwd: ".", envRefs: [], kind: "test",
  };
  const original = workbench.getMockImplementation()!;
  workbench.mockImplementation(async (operation: string) =>
    operation === "actions" ? { actions: [action] } : original(operation),
  );
  const record: TerminalRecord = { ...first, ...receipt, actionId: action.id };
  render(pane(record));
  fireEvent.click(screen.getByRole("button", { name: "项目动作" }));
  const card = (await screen.findByText(action.name)).closest("article");
  expect(card?.querySelector("small")?.textContent).toBe(expected);
  for (const operation of ["action-run", "terminal-create", "terminal-write", "terminal-close", "terminal-run-block"]) {
    expect(events(operation)).toEqual([]);
  }
  expect(saved.spawn).not.toHaveBeenCalled();
});

it.each([
  {kind:"missing", receipt:{state:"exited"}, label:"退出码未知"},
  {kind:"null", receipt:{state:"exited",exitCode:null}, label:"退出码未知"},
  {kind:"fractional", receipt:{state:"exited",exitCode:2.5}, label:"退出码未知"},
  {kind:"zero", receipt:{state:"exited",exitCode:0}, label:"退出码 0"},
  {kind:"nonzero", receipt:{state:"exited",exitCode:7}, label:"退出码 7"},
  {kind:"interrupted stale zero", receipt:{state:"interrupted",exitCode:0}, label:"中断待核对"},
  {kind:"invalid persisted state with stale zero", receipt:{state:"legacy-unknown",exitCode:0}, label:"退出码未知"},
])("shows only confirmed exit codes in an ordinary terminal tab ($kind)",async ({receipt,label})=>{
  const terminal={...ordinaryTerminal,...receipt} as unknown as TerminalRecord;
  const original=workbench.getMockImplementation()!;
  vi.stubGlobal("requestAnimationFrame",vi.fn());
  workbench.mockImplementation(async(op,payload)=>{
    if(op==="terminals")return {terminals:[terminal]};
    if(op==="terminal-read")return {record:terminal,text:"Synthetic retained output"};
    return original(op,payload);
  });
  render(ordinaryPane());
  expect(await screen.findByRole("button",{name:"fixture-shell · 22 · "+label})).toBeTruthy();
  await waitFor(()=>expect(log()).toBe("Synthetic retained output"));
  expect(screen.queryByRole("button",{name:"结束进程"})).toBeNull();
  expect(events("terminal-read")).toEqual([{id:ordinaryTerminal.id,projectRoot:ordinaryTerminal.projectRoot,sessionId:ordinaryTerminal.sessionId}]);
  for(const operation of ["terminal-create","terminal-write","terminal-close","terminal-run-block","terminal-resize","action-run"]) expect(events(operation)).toEqual([]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("consumes terminal copy shortcut without clearing clipboard when nothing is selected",async()=>{
  writeText.mockResolvedValue(undefined);
  render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  const copy=()=>device.key?.(new KeyboardEvent("keydown",{ctrlKey:true,shiftKey:true,code:"KeyC"}));
  const copied=()=>screen.queryByText("\u5df2\u590d\u5236",{selector:".composer-status"});
  await act(async()=>{expect(copy()).toBe(false);});
  expect(writeText.mock.calls).toEqual([]);
  expect(copied()).toBeNull();
  const selected="fixture \u4e2d\u6587\nsecond";
  device.selection=selected;
  await act(async()=>{expect(copy()).toBe(false);});
  expect(writeText.mock.calls).toEqual([[selected]]);
  expect(copied()).not.toBeNull();
  expect(events("terminal-write")).toEqual([]);
});

it("shows only the latest explicit terminal copy outcome and clears a copy failure on retry",async()=>{
  const failure="Fixture terminal clipboard denied";
  const selected="synthetic selection";
  writeText.mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error(failure)).mockResolvedValueOnce(undefined);
  render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  device.selection=selected;
  const copy=()=>device.key?.(new KeyboardEvent("keydown",{ctrlKey:true,shiftKey:true,code:"KeyC"}));
  const copied=()=>screen.queryByText("\u5df2\u590d\u5236",{selector:".composer-status"});
  await act(async()=>{expect(copy()).toBe(false);});
  expect(copied()).not.toBeNull();

  await act(async()=>{expect(copy()).toBe(false);});
  expect((await screen.findByRole("alert")).textContent).toContain(failure);
  expect(copied()).toBeNull();

  await act(async()=>{expect(copy()).toBe(false);});
  await waitFor(()=>expect(copied()).not.toBeNull());
  expect(screen.queryByText(failure)).toBeNull();
  expect(writeText.mock.calls).toEqual([[selected],[selected],[selected]]);
  expect(events("terminal-write")).toEqual([]);
});

it("ignores late clipboard rejection after newer success without hiding terminal error",async()=>{
  let rejectOld!:(reason:Error)=>void;
  writeText.mockImplementationOnce(()=>new Promise<void>((_,reject)=>{rejectOld=reject;})).mockResolvedValueOnce(undefined);
  render(pane(first));await waitFor(()=>expect(log()).toBe("old"));
  device.selection="ordinary synthetic text";
  const copy=()=>device.key?.(new KeyboardEvent("keydown",{ctrlKey:true,shiftKey:true,code:"KeyC"}));
  act(()=>listeners.forEach(fn=>fn({type:"terminal.error",terminalId:first.id,requestId:first.requestId,project_root:owner.projectRoot,session_id:owner.sessionId,assistant_id:owner.assistantId,error:"Fixture live terminal error"})));
  expect((await screen.findByRole("alert")).textContent).toBe("Fixture live terminal error");
  act(()=>{expect(copy()).toBe(false);});
  await act(async()=>{expect(copy()).toBe(false);});
  expect(screen.getByText("\u5df2\u590d\u5236",{selector:".composer-status"})).toBeTruthy();
  await act(async()=>rejectOld(new Error("Late older copy denial")));
  expect(screen.queryByText("Late older copy denial")).toBeNull();
  expect(screen.getByText("\u5df2\u590d\u5236",{selector:".composer-status"})).toBeTruthy();
  expect(screen.getAllByRole("alert").map(alert=>alert.textContent)).toEqual(["Fixture live terminal error"]);
  expect(events("terminal-write")).toEqual([]);
});


it.each(["another tab", "another request on the same tab"])("does not present a delayed stop failure on %s", async change=>{
  const other={...second,id:"other-tab"};
  const original=workbench.getMockImplementation()!;
  let rejectClose!:(error:Error)=>void;
  const pending=new Promise<never>((_resolve,reject)=>{rejectClose=reject;});
  workbench.mockImplementation(async(op,p)=>{
    if(op==="terminal-close")return pending;
    if(change==="another tab"){
      if(op==="terminals")return {terminals:[first,other]};
      if(op==="terminal-read")return {record:p.id===other.id?other:first,text:p.id===other.id?"second terminal":"first terminal"};
    }
    return original(op,p);
  });
  const view=render(pane(first));
  await waitFor(()=>expect(log()).toBe(change==="another tab"?"first terminal":"old"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  const closePayload={...owner,id:first.id,requestId:first.requestId,confirmed:true};
  expect(events("terminal-close")).toEqual([closePayload]);
  if(change==="another tab"){
    const otherTab=screen.getByRole("button",{name:/python.*23/});
    otherTab.focus();
    fireEvent.click(otherTab);
  }else{
    view.rerender(pane(second));
  }
  await waitFor(()=>expect(log()).toBe(change==="another tab"?"second terminal":"old + exit 7 + new"));
  const otherTab=screen.getByRole("button",{name:/python.*23/});
  otherTab.focus();
  await act(async()=>rejectClose(new Error("Stop was refused on terminal A")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(otherTab);
  expect(events("terminal-close")).toEqual([closePayload]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("shows the delayed stop failure only on the terminal that still owns the selection",async()=>{
  const original=workbench.getMockImplementation()!;
  let rejectClose!:(error:Error)=>void;
  const pending=new Promise<never>((_resolve,reject)=>{rejectClose=reject;});
  workbench.mockImplementation(async(op,p)=>op==="terminal-close"?pending:original(op,p));
  render(pane(first));
  await waitFor(()=>expect(log()).toBe("old"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  const search=screen.getAllByRole("textbox").at(-1)!;
  search.focus();
  await act(async()=>rejectClose(new Error("Stop was refused on the current terminal")));
  expect(screen.getByRole("alert").textContent).toBe("Stop was refused on the current terminal");
  expect(document.activeElement).toBe(search);
  expect(events("terminal-close")).toEqual([{...owner,id:first.id,requestId:first.requestId,confirmed:true}]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("invalidates an unconfirmed stop when the selected terminal request changes",async()=>{
  const view=render(pane(first));
  await waitFor(()=>expect(log()).toBe("old"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  expect(screen.getByRole("alertdialog").textContent).toContain("PID 22");
  view.rerender(pane(second));
  await waitFor(()=>expect(log()).toBe("old + exit 7 + new"));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(events("terminal-close")).toEqual([]);
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  expect(screen.getByRole("alertdialog").textContent).toContain("PID 23");
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  expect(events("terminal-close")).toEqual([{...owner,id:second.id,requestId:second.requestId,confirmed:true}]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("refreshes a successfully closed background terminal without moving the current selection or focus",async()=>{
  const other={...second,id:"other-tab"};
  const original=workbench.getMockImplementation()!;
  let finishClose!:(receipt:{closed:boolean})=>void;
  const pending=new Promise<{closed:boolean}>(resolve=>{finishClose=resolve;});
  let closed=false;
  workbench.mockImplementation(async(op,p)=>{
    if(op==="terminal-close"){const receipt=await pending;closed=true;return receipt;}
    if(op==="terminals")return {terminals:[closed?{...first,state:"exited",exitCode:7}:first,other]};
    if(op==="terminal-read")return {record:p.id===other.id?other:first,text:p.id===other.id?"second terminal":"first terminal"};
    return original(op,p);
  });
  render(pane(first));
  await waitFor(()=>expect(log()).toBe("first terminal"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  const otherTab=screen.getByRole("button",{name:/python.*23/});
  otherTab.focus();
  fireEvent.click(otherTab);
  await waitFor(()=>expect(log()).toBe("second terminal"));
  await act(async()=>finishClose({closed:true}));
  await screen.findByRole("button",{name:/python.*22.*\u9000\u51fa\u7801 7/});
  expect(otherTab.classList.contains("active")).toBe(true);
  expect(log()).toBe("second terminal");
  expect(document.activeElement).toBe(otherTab);
  expect(events("terminal-close")).toEqual([{...owner,id:first.id,requestId:first.requestId,confirmed:true}]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("keeps same-tab focus where the user moved it when a normal stop succeeds",async()=>{
  const exited:TerminalRecord={...first,state:"exited",exitCode:0};
  const original=workbench.getMockImplementation()!;
  let finishClose!:(receipt:{closed:boolean})=>void;
  const pending=new Promise<{closed:boolean}>(resolve=>{finishClose=resolve;});
  workbench.mockImplementation(async(op,p)=>{
    if(op==="terminal-close"){const receipt=await pending;current=exited;return receipt;}
    return original(op,p);
  });
  render(pane(first));
  await waitFor(()=>expect(log()).toBe("old"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  const search=screen.getByRole("textbox",{name:"\u7ec8\u7aef\u641c\u7d22"});
  search.focus();
  fireEvent.change(search,{target:{value:"keep my search"}});
  await act(async()=>finishClose({closed:true}));
  const selectedTab=await screen.findByRole("button",{name:/python.*22.*\u9000\u51fa\u7801 0/});
  expect(selectedTab.classList.contains("active")).toBe(true);
  expect(screen.queryByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"})).toBeNull();
  expect(document.activeElement).toBe(search);
  expect((search as HTMLInputElement).value).toBe("keep my search");
  expect(events("terminal-close")).toEqual([{...owner,id:first.id,requestId:first.requestId,confirmed:true}]);
  expect(saved.spawn).not.toHaveBeenCalled();
});

it("does not apply a successful old-owner stop response to a new owner with matching terminal IDs",async()=>{
  const other:TerminalRecord={...first,projectRoot:"C:/other",assistantId:undefined,pid:23};
  const original=workbench.getMockImplementation()!;
  let finishClose!:(receipt:{closed:boolean})=>void;
  const pending=new Promise<{closed:boolean}>(resolve=>{finishClose=resolve;});
  workbench.mockImplementation(async(op,p)=>{
    const record=p.projectRoot===other.projectRoot?other:first;
    if(op==="terminal-close")return pending;
    if(op==="terminals")return {terminals:[record]};
    if(op==="terminal-read")return {record,text:record===first?"first owner":"second owner"};
    return original(op,p);
  });
  const ownerPane=(record:TerminalRecord)=><SessionWorkbench root={record.projectRoot} sessionId={record.sessionId}
    assistantId={record.assistantId} running={false} state={{workspace:{mode:"reverie"}} as DesktopState}
    onDraft={vi.fn()} onNavigate={vi.fn()}/>;
  const view=render(ownerPane(first));
  await waitFor(()=>expect(log()).toBe("first owner"));
  fireEvent.click(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"}));
  fireEvent.click(screen.getByRole("button",{name:"\u786e\u8ba4"}));
  view.rerender(ownerPane(other));
  await waitFor(()=>expect(log()).toBe("second owner"));
  const inventory=events("terminals").slice();
  const otherTab=screen.getByRole("button",{name:/python.*23/});
  otherTab.focus();
  await act(async()=>finishClose({closed:true}));
  expect(events("terminals")).toEqual(inventory);
  expect(otherTab.classList.contains("active")).toBe(true);
  expect(document.activeElement).toBe(otherTab);
  expect(screen.getByRole("button",{name:"\u7ed3\u675f\u8fdb\u7a0b"})).toBeTruthy();
  expect(events("terminal-close")).toEqual([{...owner,id:first.id,requestId:first.requestId,confirmed:true}]);
  expect(saved.spawn).not.toHaveBeenCalled();
});