// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SessionWorkbench } from "./SessionWorkbench";
import { submitMarkdownCommand } from "./markdown-command";
import { MarkdownTerminalSelectionContext } from "./markdown-terminal-selection";
import type { DesktopState } from "./types";
import { TerminalManager, type TerminalRecord } from "../electron/session-workspace";

const saved=vi.hoisted(()=>({spawn:vi.fn(),readdir:vi.fn(),readFile:vi.fn(),open:vi.fn()}));
vi.mock("node-pty",()=>({spawn:saved.spawn}));
vi.mock("node:fs/promises",()=>{
  const fs={readdir:saved.readdir,readFile:saved.readFile,open:saved.open};
  return {default:fs,...fs};
});

const device=vi.hoisted(()=>({input:undefined as ((data:string)=>void)|undefined,key:undefined as ((event:KeyboardEvent)=>boolean)|undefined}));
vi.mock("@xterm/xterm",()=>({Terminal:class {
  cols=80;rows=24;options={};host?:HTMLElement;
  open(host:HTMLElement){this.host=host;} loadAddon(){} focus(){} clear(){} dispose(){if(this.host)this.host.textContent="";}
  write(text:string){if(this.host)this.host.textContent+=text;} hasSelection(){return false;} getSelection(){return "";}
  onData(callback:(text:string)=>void){device.input=callback;return {dispose(){device.input=undefined;}};}
  onSelectionChange(){return {dispose(){}};}
  attachCustomKeyEventHandler(callback:(event:KeyboardEvent)=>boolean){device.key=callback;}
}}));
vi.mock("@xterm/addon-fit",()=>({FitAddon:class {fit(){}}}));
vi.mock("@xterm/addon-search",()=>({SearchAddon:class {findNext(){}}}));
const owner={projectRoot:"G:/中文 项目",sessionId:"reply",assistantId:"aio" as const};
const first:TerminalRecord={...owner,id:"same-tab",requestId:"run-1",language:"python",pid:22,cwd:owner.projectRoot,shell:"python",logPath:"tab.log",createdAt:"first",state:"running"};
const second:TerminalRecord={...first,requestId:"run-2",pid:23,createdAt:"second"};
const workbench=vi.fn(),readText=vi.fn();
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
  Object.defineProperty(navigator,"clipboard",{configurable:true,value:{readText}});
});
afterEach(()=>{cleanup();listeners.clear();vi.resetAllMocks();vi.unstubAllGlobals();});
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
  workbench.mockImplementation(async(op:string)=>op==="terminal-read"?{record:first,text:"foreign output",sequence:7}:original(op));
  render(pane(second));await waitFor(()=>expect(events("terminal-read")).toHaveLength(1));
  expect(log()).not.toContain("foreign output");expect(screen.getByRole("alert")).toBeTruthy();
  expect(events("terminal-run-block")).toEqual([]);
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
