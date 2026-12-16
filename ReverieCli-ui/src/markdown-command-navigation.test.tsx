// @vitest-environment jsdom
import {useState} from "react";
import {act, cleanup, fireEvent, render, screen, waitFor} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import {afterEach, beforeEach, expect, it, vi} from "vitest";
import {AnswerMarkdown} from "./AnswerMarkdown";
import {Workbench} from "./Workbench";
import {SessionWorkbench} from "./SessionWorkbench";
import {MarkdownTerminalSelectionContext} from "./markdown-terminal-selection";
import {showMarkdownTerminal, type MarkdownCommandOwner, type MarkdownCommandRequest} from "./markdown-command";
import type {DesktopState} from "./types";
import type {TerminalRecord} from "../electron/session-workspace";

const device = vi.hoisted(() => ({focus:vi.fn(),input: undefined as ((value:string)=>void)|undefined}));
vi.mock("@xterm/xterm", () => ({Terminal: class {
  cols=80; rows=24; options={}; host?:HTMLElement;
  open(host:HTMLElement){this.host=host;}
  loadAddon(){} dispose(){} clear(){}
  focus(){device.focus();if(this.host){this.host.tabIndex=-1;this.host.focus();}}
  write(text:string){if(this.host)this.host.textContent+=text;}
  hasSelection(){return false;} getSelection(){return "";}
  onData(callback:(text:string)=>void){device.input=callback;return {dispose(){device.input=undefined;}};}
  onSelectionChange() { return { dispose() {} }; }
  attachCustomKeyEventHandler(){}
}}));
vi.mock("@xterm/addon-fit", () => ({FitAddon:class {fit(){}}}));
vi.mock("@xterm/addon-search", () => ({SearchAddon:class {findNext(){}}}));

const owner:MarkdownCommandOwner={projectRoot:"G:/项目 根目录",sessionId:"reply",assistantId:"aio"};
const record=(id:string):TerminalRecord=>({id,projectRoot:owner.projectRoot,sessionId:owner.sessionId,...(owner.assistantId?{assistantId:owner.assistantId}:{}),cwd:owner.projectRoot,
  shell:"sh",pid:id==="manual"?11:22,state:"running",createdAt:"test",logPath:id+".log"});
const manual=record("manual");const selected=record("block");
const commandRecord = ({requestId, language}:MarkdownCommandRequest) => ({...selected, requestId, language});
const state={workspace:{mode:"reverie"}} as DesktopState;
const workbench=vi.fn();
const listeners=new Set<(event:Record<string,unknown>)=>void>();
function response(operation:string){
  if(operation==="terminals")return {terminals:[manual]};
  if(operation==="reviews")return {reviews:[]};
  if(operation==="actions")return {actions:[]};
  if(operation==="runs")return {runs:[]};
  if(operation==="goal")return {goal:null};
  if(operation==="notifications")return {notifications:[],muted:false,supported:false};
  return {};
}
function Shell({current=owner}:{current?:MarkdownCommandOwner}){
  const [open,setOpen]=useState(false);
  return <><AnswerMarkdown commandOwner={current}>{"```sh\necho selected\n```"}</AnswerMarkdown>
    <Workbench root={current.projectRoot} sessionId={current.sessionId} assistantId={current.assistantId} running={false} open={open} onOpenChange={setOpen} onDraft={()=>{}} onReview={async()=>"[]"} activityPanel={<p>Activity content</p>}>
      <SessionWorkbench root={current.projectRoot} sessionId={current.sessionId} assistantId={current.assistantId} running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/>
    </Workbench></>;
}
beforeEach(()=>{
  vi.stubGlobal("ResizeObserver",class {observe(){} disconnect(){}});
  let block:TerminalRecord;
  workbench.mockImplementation(async(operation:string,payload:MarkdownCommandRequest & {id?:string})=>{
    if(operation==="terminal-run-block"){
      block=commandRecord(payload);
      return {...payload,status:"submitted",reused:true,terminal:block};
    }
    if(operation==="terminal-read")return {record:payload.id===manual.id ? manual : block,text:`preserved ${payload.id} output\n`,sequence:3};
    return response(operation);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench,
    onEvent:(callback:(event:Record<string,unknown>)=>void)=>{listeners.add(callback);return ()=>listeners.delete(callback);}}});
});
afterEach(()=>{cleanup();listeners.clear();vi.resetAllMocks();vi.unstubAllGlobals();});

it("opens the existing pane, selects the returned terminal and preserves manual input/output",async()=>{
  const view=render(<Shell/>);
  expect(screen.queryByRole("button",{name:"用户终端"})).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"运行命令"}));
  await screen.findByText("已提交到用户终端");
  const block=await screen.findByRole("button",{name:/sh · 22/});
  expect(block.className).toBe("active");
  expect(screen.getByRole("button",{name:"用户终端"}).className).toBe("active");
  await waitFor(()=>expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  await act(async()=>device.input?.("echo manual\r"));
  expect(workbench).toHaveBeenCalledWith("terminal-write",{...owner,id:"block",requestId:callsFor("terminal-run-block")[0].requestId,data:"echo manual\r"});
  fireEvent.click(screen.getByRole("button",{name:/sh · 11/}));
  await waitFor(()=>expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved manual output"));
  act(()=>listeners.forEach(listener=>listener({type:"terminal.data",terminalId:"manual",data:"live manual output",sequence:4})));
  expect(view.container.querySelector(".terminal-host")?.textContent).toContain("live manual output");
  expect(workbench.mock.calls.filter(([op])=>op==="terminal-run-block")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([op])=>op==="terminal-create" || op==="terminal-close")).toEqual([]);
});

it("does not let a pre-selection refresh discard the just-submitted terminal",async()=>{
  let finish!:(value:unknown)=>void;
  workbench.mockImplementation(async(operation:string,payload:Record<string,unknown>)=>operation==="terminals"?new Promise(resolve=>{finish=resolve;}):operation==="terminal-read"?{text:"kept",sequence:0}:response(operation));
  const view=render(<MarkdownTerminalSelectionContext.Provider value={null}><SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/></MarkdownTerminalSelectionContext.Provider>);
  await waitFor(()=>expect(finish).toBeTypeOf("function"));
  view.rerender(<MarkdownTerminalSelectionContext.Provider value={{owner,terminal:selected}}><SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/></MarkdownTerminalSelectionContext.Provider>);
  await screen.findByRole("button",{name:/sh · 22/});
  await act(async()=>finish({terminals:[manual]}));
  expect(screen.getByRole("button",{name:/sh · 22/}).className).toBe("active");
});

it("consumes selection once and reloads current terminal state when the pane remounts",async()=>{
  render(<Shell/>);fireEvent.click(screen.getByRole("button",{name:"运行命令"}));
  await screen.findByRole("button",{name:/sh · 22/});
  fireEvent.click(screen.getByRole("button",{name:"Git 改动"}));
  let finish!:(value:unknown)=>void;
  const exited = {...commandRecord(callsFor("terminal-run-block")[0]),state:"exited",exitCode:7};
  workbench.mockImplementation(async(operation:string,payload:Record<string,unknown>)=>operation==="terminals"?new Promise(resolve=>{finish=resolve;}):operation==="terminal-read"?{record:exited,text:`current ${payload.id} output`,sequence:5}:response(operation));
  fireEvent.click(screen.getByRole("button",{name:"运行与终端"}));
  await waitFor(()=>expect(finish).toBeTypeOf("function"));
  expect(screen.queryByRole("button",{name:/sh · 22/})).toBeNull();
  await act(async()=>finish({terminals:[exited]}));
  expect(screen.getByRole("button",{name:/sh · 22 · 退出码 7/})).toBeTruthy();
  expect(workbench.mock.calls.filter(([op])=>op==="terminal-run-block")).toHaveLength(1);
});

it.each([{...owner,projectRoot:"G:/other"},{...owner,sessionId:"other"},{...owner,assistantId:undefined}])("ignores a foreign owner selection without opening another session's terminal",async(foreign)=>{
  const view=render(<Shell/>);
  act(()=>showMarkdownTerminal(foreign,selected));
  expect(view.container.querySelector(".workbench-panel")?.getAttribute("aria-hidden")).toBe("true");
  expect(screen.queryByRole("button",{name:/sh · 22/})).toBeNull();
});

it("keeps an already-mounted foreign terminal on its current tab",async()=>{
  render(<SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId={owner.assistantId} running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/>);
  await screen.findByRole("button",{name:/sh · 11/});
  fireEvent.click(screen.getByRole("button",{name:"目标与计划"}));
  act(()=>showMarkdownTerminal({...owner,sessionId:"other"},selected));
  expect(screen.getByRole("button",{name:"目标与计划"}).className).toBe("active");
});

it("a late Host response after navigation preserves the captured owner and cannot select the new pane",async()=>{
  let finish!:(value:unknown)=>void;let request!:MarkdownCommandRequest;
  workbench.mockImplementation(async(operation:string,payload:MarkdownCommandRequest)=>{if(operation==="terminal-run-block"){request=payload;return new Promise(resolve=>{finish=resolve;});}if(operation==="terminals")return {terminals:[]};return response(operation);});
  const view=render(<Shell/>);fireEvent.click(screen.getByRole("button",{name:"运行命令"}));
  await waitFor(()=>expect(finish).toBeTypeOf("function"));
  view.rerender(<Shell current={{...owner,sessionId:"new-session"}}/>);
  await act(async()=>finish({...request,status:"submitted",reused:true,terminal:commandRecord(request)}));
  expect(request).toMatchObject(owner);
  expect(screen.queryByRole("button",{name:/sh · 22/})).toBeNull();
  expect(screen.queryByText("已提交到用户终端")).toBeNull();
  expect(workbench.mock.calls.filter(([op])=>op==="terminal-run-block")).toHaveLength(1);
});

const switched = [
  { change: "project", next: { ...owner, projectRoot: "G:/另一目录" } },
  { change: "session", next: { ...owner, sessionId: "different" } },
  { change: "assistant", next: { projectRoot: owner.projectRoot, sessionId: owner.sessionId } },
];
const callsFor = (operation: string) => workbench.mock.calls.filter(([op]) => op === operation).map(([,payload]) => payload);

function holdTerminalResponse(operation: "terminal-read" | "terminal-run-block") {
  const original = workbench.getMockImplementation()!;
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  workbench.mockImplementation(async (op:string, payload:MarkdownCommandRequest & {id?:string}) => {
    const result = await original(op, payload);
    if (op === operation && (op !== "terminal-read" || payload.id === selected.id)) await pending;
    return result;
  });
  return async () => { await act(async () => release()); };
}

it.each(["{Enter}", " "])("terminal focus keeps Copy usable after keyboard Run %j and a late read", async key => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-read");
  const view = render(<Shell/>);
  const copy = screen.getByRole("button", {name:"复制代码"});
  const run = screen.getByRole("button", {name:"运行命令"});
  await user.tab(); expect(document.activeElement).toBe(copy);
  await user.tab(); expect(document.activeElement).toBe(run);
  await user.keyboard(key);
  await waitFor(() => expect(callsFor("terminal-read")).toContainEqual({...owner,id:selected.id,requestId:callsFor("terminal-run-block")[0].requestId}));
  copy.focus();
  await finish();
  expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output");
  expect(document.activeElement).toBe(copy);
  await user.keyboard("{Enter}");
  expect(await navigator.clipboard.readText()).toBe("echo selected\n");
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it.each(["terminal-run-block", "terminal-read"] as const)("terminal focus preserves edits begun while %s is pending", async operation => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse(operation);
  const view = render(<Shell/>);
  await user.click(screen.getByRole("button", {name:"运行命令"}));
  const target = operation === "terminal-read" ? selected : manual;
  await waitFor(() => expect(callsFor("terminal-read").some(item => item.id === target.id)).toBe(true));
  const search = screen.getByRole("textbox", {name:"终端搜索"}) as HTMLInputElement;
  await user.type(search, "first");
  await finish();
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  expect(document.activeElement).toBe(search);
  await user.keyboard(" second");
  expect(search.value).toBe("first second");
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it("terminal focus skips a collapsed panel when the selected read arrives", async () => {
  const finish = holdTerminalResponse("terminal-read");
  const view = render(<Shell/>);
  fireEvent.click(screen.getByRole("button", {name:"运行命令"}));
  await waitFor(() => expect(callsFor("terminal-read").some(item => item.id === selected.id)).toBe(true));
  fireEvent.click(screen.getByRole("button", {name:"收起右侧栏"}));
  expect(view.container.querySelector(".workbench-panel[inert]")).toBeTruthy();
  device.focus.mockClear();
  await finish();
  expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output");
  expect(device.focus).not.toHaveBeenCalled();
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it("terminal focus keeps a later choice of another Run button before acknowledgement", async () => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-run-block");
  const view = render(<><Shell/><AnswerMarkdown commandOwner={owner}>{"```sh\necho second\n```"}</AnswerMarkdown></>);
  const [run, other] = screen.getAllByRole("button", {name:"运行命令"});
  await user.click(run);
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved manual output"));
  other.focus();
  await finish();
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  expect(document.activeElement).toBe(other);
  expect(callsFor("terminal-run-block").map(call => call.code)).toEqual(["echo selected\n"]);
  expect(callsFor("terminal-write")).toEqual([]);
});

it("terminal focus respects a collapse before acknowledgement without replaying the block", async () => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-run-block");
  const view = render(<><Shell/><div className="composer"><textarea aria-label="草稿"/></div></>);
  await user.click(screen.getByRole("button", {name:"运行命令"}));
  await user.click(await screen.findByRole("button", {name:"收起右侧栏"}));
  const draft = screen.getByRole("textbox", {name:"草稿"}) as HTMLTextAreaElement;
  await waitFor(() => expect(document.activeElement).toBe(draft));
  await user.keyboard("draft");
  device.focus.mockClear();
  await finish();
  await screen.findByText("已提交到用户终端");
  expect(view.container.querySelector(".workbench-panel[inert]")).toBeTruthy();
  expect(document.activeElement).toBe(draft);
  await user.keyboard(" still here");
  expect(draft.value).toBe("draft still here");
  expect(device.focus).not.toHaveBeenCalled();
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it("terminal focus still follows an unobstructed open and an explicit manual tab selection", async () => {
  const user = userEvent.setup();
  const view = render(<Shell/>);
  await user.click(screen.getByRole("button", {name:"运行命令"}));
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  expect(document.activeElement).toBe(view.container.querySelector(".terminal-host"));
  device.focus.mockClear();
  await user.click(screen.getByRole("button", {name:/sh · 11/}));
  await waitFor(() => expect(device.focus).toHaveBeenCalledTimes(1));
  expect(document.activeElement).toBe(view.container.querySelector(".terminal-host"));
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it.each(["活动", "目标与计划"])("terminal focus leaves %s selected on a late acknowledgement", async name => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-run-block");
  render(<Shell/>);
  await user.click(screen.getByRole("button", {name:"运行命令"}));
  const tab = await screen.findByRole("button", {name});
  await user.click(tab);
  expect(tab.className).toBe("active");
  await finish();
  await screen.findByText("已提交到用户终端");
  expect(tab.className).toBe("active");
  expect(document.activeElement).toBe(tab);
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it("terminal focus never hands the Run key to an earlier manual shell while waiting for a reply", async () => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-run-block");
  const view = render(<Shell/>);
  const run = screen.getByRole("button", {name:"运行命令"});
  run.focus(); await user.keyboard("{Enter}");
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved manual output"));
  expect(device.focus).not.toHaveBeenCalled();
  await finish();
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  expect(device.focus).toHaveBeenCalledTimes(1);
  expect(document.activeElement).toBe(view.container.querySelector(".terminal-host"));
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(callsFor("terminal-write")).toEqual([]);
});

it.each(switched)("terminal ownership on $change change never reads the old selection as the new owner", async ({next}) => {
  const view = render(<Shell/>);
  fireEvent.click(screen.getByRole("button", { name:"运行命令" }));
  await screen.findByText("已提交到用户终端");
  await waitFor(() => expect(callsFor("terminal-read")).toContainEqual({ ...owner, id: selected.id, requestId:callsFor("terminal-run-block")[0].requestId }));
  let resolveList!: (value: unknown) => void;
  workbench.mockImplementation(async (op:string, payload:Record<string,unknown>) => {
    if (op === "terminals") return new Promise(resolve => { resolveList = resolve; });
    if (op === "terminal-read") return { text: String(payload.id), sequence: 1 };
    return response(op);
  });
  const start = workbench.mock.calls.length;
  view.rerender(<Shell current={next}/>);
  await waitFor(() => expect(resolveList).toBeTypeOf("function"));
  const beforeList = workbench.mock.calls.slice(start).filter(([op]) => op.startsWith("terminal-"));
  const fresh = { ...manual, assistantId: undefined, ...next, cwd: next.projectRoot, id:"new-terminal", pid: 33 };
  await act(async () => resolveList({ terminals:[fresh] }));
  await waitFor(() => expect(callsFor("terminal-read")).toContainEqual({ ...next, id: fresh.id }));
  await act(async () => device.input?.("manual input"));
  expect(callsFor("terminal-write")).toEqual([{ ...next, id:fresh.id, data:"manual input" }]);
  expect(callsFor("terminal-run-block")).toHaveLength(1);
  expect(beforeList).toEqual([]);
  expect(workbench.mock.calls.slice(start).filter(([op,payload]) => op.startsWith("terminal-") && payload.id === selected.id)).toEqual([]);
});

it.each(["terminal-write", "terminal-resize"])("terminal ownership discards a delayed %s failure after leaving the owner", async (operation) => {
  let fail!: (error: Error) => void;
  workbench.mockImplementation(async (op:string, payload:Record<string,unknown>) => {
    if (op === operation && payload.sessionId === owner.sessionId) return new Promise((_resolve, reject) => { fail = reject; });
    if (op === "terminals") return {terminals: [{ ...manual, sessionId:payload.sessionId }]};
    if (op === "terminal-read") return { text: String(payload.sessionId), sequence: 1 };
    return response(op);
  });
  const pane = (id:string) => <SessionWorkbench root={owner.projectRoot} sessionId={id} assistantId="aio" running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/>;
  const view = render(pane(owner.sessionId));
  await waitFor(() => expect(device.input).toBeTypeOf("function"));
  if (operation === "terminal-write") act(() => device.input?.("original"));
  await waitFor(() => expect(fail).toBeTypeOf("function"));
  view.rerender(pane("new-conversation"));
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("new-conversation"));
  await act(async () => fail(new Error("prior owner rejected")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(callsFor("terminal-run-block")).toEqual([]);
});

it("terminal ownership keeps a current manual writer failure visible without retry", async () => {
  workbench.mockImplementation(async (op:string) => {
    if (op === "terminal-write") throw new Error("current terminal rejected");
    if (op === "terminal-read") return { text:"current output", sequence:1 };
    return response(op);
  });
  render(<SessionWorkbench root={owner.projectRoot} sessionId={owner.sessionId} assistantId="aio" running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/>);
  await waitFor(() => expect(device.input).toBeTypeOf("function"));
  await act(async () => device.input?.("original"));
  expect((await screen.findByRole("alert")).textContent).toBe("current terminal rejected");
  expect(callsFor("terminal-write")).toEqual([{ ...owner, id:manual.id, data:"original" }]);
  expect(callsFor("terminal-run-block")).toEqual([]);
});

it.each(["ordinary", "aio"])("terminal ownership refuses a nested assistant mismatch in the %s pane", async (kind) => {
  const current: MarkdownCommandOwner = kind === "aio" ? owner : { projectRoot:owner.projectRoot, sessionId:owner.sessionId };
  const local = { ...manual, assistantId:current.assistantId };
  const foreign = { ...selected, assistantId:kind === "aio" ? undefined : "aio" as const };
  workbench.mockImplementation(async (op:string, payload:Record<string,unknown>) => {
    if (op === "terminals") return { terminals:[local] };
    if (op === "terminal-read") return { text:String(payload.id), sequence:1 };
    return response(op);
  });
  const consumed = vi.fn();
  const pane = <SessionWorkbench root={current.projectRoot} sessionId={current.sessionId} assistantId={current.assistantId} running={false} state={state} onDraft={()=>{}} onNavigate={()=>{}}/>;
  const view = render(<MarkdownTerminalSelectionContext.Provider value={null}>{pane}</MarkdownTerminalSelectionContext.Provider>);
  await screen.findByRole("button", {name:/sh · 11/});
  view.rerender(<MarkdownTerminalSelectionContext.Provider value={{ owner:current, terminal:foreign, onSelected:consumed }}>{pane}</MarkdownTerminalSelectionContext.Provider>);
  expect(callsFor("terminal-read")).toEqual([{ ...current, id:manual.id }]);
  expect(consumed).not.toHaveBeenCalled();
  expect(screen.getByRole("button", {name:/sh · 11/}).className).toBe("active");
  expect(screen.queryByRole("button", {name:/sh · 22/})).toBeNull();
  expect(callsFor("terminal-write")).toEqual([]);
});
it("keeps keyboard focus on the collapse control during a late Run acknowledgement", async () => {
  const user = userEvent.setup();
  const finish = holdTerminalResponse("terminal-run-block");
  const view = render(<Shell/>);
  await user.click(screen.getByRole("button", {name:"运行命令"}));
  const collapse = screen.getByRole("button", {name:"收起右侧栏"});
  collapse.focus();
  await finish();
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  expect(document.activeElement).toBe(collapse);
  await user.keyboard("{Enter}");
  expect(view.container.querySelector(".workbench-panel")?.hasAttribute("inert")).toBe(true);
  expect(callsFor("terminal-run-block")).toHaveLength(1);
});
it("focuses the matching command when the first terminal list beats acknowledgement", async () => {
  const original = workbench.getMockImplementation()!;
  let listed: TerminalRecord | undefined;
  workbench.mockImplementation(async (op:string,payload:MarkdownCommandRequest) => {
    if(op==="terminal-run-block") listed=commandRecord(payload);
    if(op==="terminals" && listed) return {terminals:[listed]};
    return original(op,payload);
  });
  const finish = holdTerminalResponse("terminal-run-block");
  const view = render(<Shell/>);
  fireEvent.click(screen.getByRole("button", {name:"运行命令"}));
  await waitFor(() => expect(view.container.querySelector(".terminal-host")?.textContent).toContain("preserved block output"));
  await finish();
  expect(document.activeElement).toBe(view.container.querySelector(".terminal-host"));
  expect(callsFor("terminal-run-block")).toHaveLength(1);
});
