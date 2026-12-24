// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Workbench } from "./Workbench";
import { ViewPresentationProvider, useViewPresentation } from "./ViewPresentation";

afterEach(()=>cleanup());
const snapshot={root:"C:/project",version:"captured-version",indexVersion:"index",head:"head",branch:"main",scope:"working",base:"",conflicts:[],files:[{path:"src/bug.ts",status:"M",binary:false,additions:1,deletions:1}]};
const props={root:"C:/project",sessionId:"first",running:false,onDraft:vi.fn(),onReview:vi.fn(async()=>"not JSON")};
function reply(operation:string){return operation==="list-directory"?{directory:".",entries:[],truncated:false}:operation==="reviews"?{reviews:[]}:operation==="runs"?{runs:[]}:snapshot;}

function ViewModeButtons(){const view=useViewPresentation();return <><button onClick={()=>view.select("view","View","fullscreen")}>test-fullscreen</button><button onClick={()=>view.select("view","View","inline")}>test-inline</button></>;}
it("restores the prior panel on inline return and respects an explicit tab or close",async()=>{
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench:vi.fn(async(operation:string)=>reply(operation))}});
  const {container}=render(<ViewPresentationProvider><ViewModeButtons/><Workbench {...props}/></ViewPresentationProvider>);
  fireEvent.click(screen.getByRole("button",{name:"test-fullscreen"}));
  await waitFor(()=>expect(container.querySelector(".workbench-panel")?.getAttribute("aria-hidden")).toBeNull());
  fireEvent.click(screen.getByRole("button",{name:"test-inline"}));
  await waitFor(()=>expect(container.querySelector(".workbench-panel")?.getAttribute("aria-hidden")).toBe("true"));
  fireEvent.click(screen.getByRole("button",{name:"工作面板"}));
  fireEvent.click(screen.getByRole("button",{name:"文件"}));
  fireEvent.click(screen.getByRole("button",{name:"test-fullscreen"}));
  fireEvent.click(screen.getByRole("button",{name:"test-inline"}));
  await waitFor(()=>expect(screen.getByRole("button",{name:"文件"}).getAttribute("aria-pressed")).toBe("true"));
  fireEvent.click(screen.getByRole("button",{name:"test-fullscreen"}));
  fireEvent.click(screen.getByRole("button",{name:"Git 改动"}));
  await waitFor(()=>expect(screen.getByRole("button",{name:"Git 改动"}).getAttribute("aria-pressed")).toBe("true"));
  fireEvent.click(screen.getByRole("button",{name:"test-fullscreen"}));
  fireEvent.click(screen.getByRole("button",{name:"收起右侧栏"}));
  await waitFor(()=>expect(container.querySelector(".workbench-panel")?.getAttribute("aria-hidden")).toBe("true"));
});

it("does not replace the current checkout with a prior owner's Git response",async()=>{
  let finish!:(value:unknown)=>void;
  const workbench=vi.fn((operation:string,payload:{sessionId:string})=>operation==="snapshot" && payload.sessionId==="first"?new Promise(resolve=>finish=resolve):Promise.resolve(operation==="snapshot"?{...snapshot,files:[]}:reply(operation)));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  const mounted=render(<Workbench {...props}/>);fireEvent.click(screen.getByRole("button",{name:"工作面板"}));
  await waitFor(()=>expect(finish).toBeTypeOf("function"));mounted.rerender(<Workbench {...props} sessionId="second"/>);
  await screen.findByText("没有改动");await act(async()=>finish(snapshot));expect(screen.queryByText("src/bug.ts")).toBeNull();expect(screen.queryByRole("alert")).toBeNull();
});

it("does not show a stale file preview after switching conversations",async()=>{
  let finish!:(value:unknown)=>void;
  const workbench=vi.fn((operation:string)=>operation==="preview"?new Promise(resolve=>finish=resolve):Promise.resolve(reply(operation)));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  const mounted=render(<Workbench {...props}/>);
  act(()=>window.dispatchEvent(new CustomEvent("reverie:file-open",{detail:{path:"first.txt"}})));
  await waitFor(()=>expect(finish).toBeTypeOf("function"));mounted.rerender(<Workbench {...props} sessionId="second"/>);
  await act(async()=>finish({path:"C:/project/first.txt",relativePath:"first.txt",kind:"text",text:"Old owner content",version:"old",offset:0,next:null,size:17,totalLines:1,modifiedAt:"now"}));
  expect(screen.queryByText("Old owner content")).toBeNull();expect(screen.queryByRole("alert")).toBeNull();
});

it("shows invalid review output as an error and preserves it in the saved record",async()=>{
  const workbench=vi.fn(async(operation:string)=>operation==="patch"?{path:"src/bug.ts",version:snapshot.version,text:"@@ -10,1 +10,1 @@\n-old\n+new",offset:0,next:null,totalLines:3,hunks:[],binary:false}:reply(operation));
  Object.defineProperty(window,"reverie",{configurable:true,value:{workbench}});
  render(<Workbench {...props}/>);act(()=>window.dispatchEvent(new CustomEvent("reverie:workbench",{detail:{tab:"review"}})));
  await waitFor(()=>expect((screen.getByRole("button",{name:"开始只读审查"}) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole("button",{name:"开始只读审查"}));
  await screen.findByText("审查输出格式无效，请查看原文或重新审查");expect(screen.getByText("not JSON")).toBeTruthy();
  expect(workbench).toHaveBeenCalledWith("save-reviews",expect.objectContaining({reviews:[expect.objectContaining({output:"not JSON",formatError:expect.any(String),findings:[]})]}));
});

function browserFixture() {
  const a = {id:"same-a",title:"A tab",url:"about:blank",busy:false,canGoBack:false,canGoForward:false};
  const b = {...a,id:"same-b",title:"B tab before closing",canGoBack:true};
  const liveB = {...b,title:"B tab from the new list"};
  let next: Promise<(typeof a)[]> | undefined;
  const browserPanel = vi.fn((root: string, sessionId: string, command: {operation:string;tab?:string}) => {
    if (command.operation !== "list") return Promise.resolve([]);
    const result = next;
    next = undefined;
    return result ?? Promise.resolve([a,b]);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{
    workbench:vi.fn(async(operation:string)=>reply(operation)),browserPanel,
    onEvent:()=>()=>undefined,
  }});
  vi.stubGlobal("ResizeObserver",class { observe() {} disconnect() {} });
  const bounds = vi.spyOn(HTMLElement.prototype,"getBoundingClientRect").mockReturnValue({
    x:0,y:0,top:0,left:0,bottom:100,right:100,width:100,height:100,toJSON:()=>({}),
  });
  const open = async () => {
    await act(async () => { fireEvent.click(screen.getByRole("button",{name:"工作面板"})); });
    if (screen.queryByRole("button",{name:"浏览器"})?.getAttribute("aria-pressed") !== "true") {
      await act(async () => { fireEvent.click(screen.getByRole("button",{name:"浏览器"})); });
    }
  };
  const close = () => act(async () => { fireEvent.click(screen.getByRole("button",{name:"收起右侧栏"})); });
  const chooseB = async () => {
    const picker = await screen.findByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"});
    await act(async () => { fireEvent.change(picker,{target:{value:b.id}}); });
    expect(picker.value).toBe(b.id);
  };
  const delayNext = () => {
    let resolve!:(items:(typeof a)[])=>void, reject!:(reason:Error)=>void;
    next = new Promise((done,fail)=>{resolve=done;reject=fail;});
    return Object.assign(resolve,{reject});
  };
  const placeSince = (since:number) => browserPanel.mock.calls.slice(since).flatMap(([, , command]) => command.operation === "show" ? [command.tab] : []);
  const cleanupFixture = () => { cleanup(); bounds.mockRestore(); vi.unstubAllGlobals(); };
  return {a,b,liveB,browserPanel,open,close,chooseB,delayNext,placeSince,cleanupFixture};
}

it("restores only the previously selected tab freshly confirmed after reopening the workbench",async()=>{
  const fixture = browserFixture();
  try {
    render(<Workbench {...props}/>);
    await fixture.open();
    await fixture.chooseB();
    const beforeClosing = fixture.browserPanel.mock.calls.length;
    await fixture.close();
    expect(screen.queryByRole("combobox",{name:"浏览器标签页"})).toBeNull();
    const afterClosing = fixture.browserPanel.mock.calls.length;
    expect(fixture.browserPanel.mock.calls.slice(beforeClosing).map(([, , command])=>command.operation)).toEqual(["hide"]);

    const resolve = fixture.delayNext();
    await fixture.open();
    expect(screen.getByRole("status").textContent).toBe("正在加载…");
    expect(screen.queryByRole("combobox",{name:"浏览器标签页"})).toBeNull();
    expect(screen.queryByText(fixture.b.title)).toBeNull();
    expect(fixture.placeSince(afterClosing)).toEqual([]);

    await act(async () => resolve([fixture.a,fixture.liveB]));
    const picker = screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"});
    expect(picker.value).toBe(fixture.b.id);
    expect(picker.title).toBe(fixture.liveB.title);
    expect(screen.queryByText(fixture.b.title)).toBeNull();
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.b.id]);
    expect(fixture.browserPanel.mock.calls.slice(afterClosing).map(([, , command])=>command.operation)).toEqual(["list","show"]);
  } finally { fixture.cleanupFixture(); }
});

it("uses the first fresh tab when the previous selection no longer exists and does not restore it by ID later",async()=>{
  const fixture = browserFixture();
  try {
    render(<Workbench {...props}/>);
    await fixture.open();
    await fixture.chooseB();
    await fixture.close();
    const missing = fixture.delayNext();
    const afterClosing = fixture.browserPanel.mock.calls.length;
    await fixture.open();
    await act(async () => missing([fixture.a]));
    expect(screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"}).value).toBe(fixture.a.id);
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.a.id]);
    await fixture.close();
    const later = fixture.delayNext();
    await fixture.open();
    await act(async () => later([fixture.a,fixture.liveB]));
    expect(screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"}).value).toBe(fixture.a.id);
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.a.id,fixture.a.id]);
  } finally { fixture.cleanupFixture(); }
});

it.each([
  {root:"C:/other-project"},
  {sessionId:"second"},
  {assistantId:"aio" as const},
])("does not reuse a selected tab in another workbench owner (%o)",async (owner)=>{
  const fixture = browserFixture();
  try {
    const view = render(<Workbench {...props}/>);
    await fixture.open();
    await fixture.chooseB();
    await fixture.close();
    const resolve = fixture.delayNext();
    const afterClosing = fixture.browserPanel.mock.calls.length;
    view.rerender(<Workbench {...props} {...owner}/>);
    await fixture.open();
    expect(screen.queryByRole("combobox",{name:"浏览器标签页"})).toBeNull();
    expect(fixture.placeSince(afterClosing)).toEqual([]);
    await act(async () => resolve([fixture.a,fixture.liveB]));
    expect(screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"}).value).toBe(fixture.a.id);
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.a.id]);
    expect(fixture.browserPanel.mock.calls.slice(afterClosing).map(([root,sessionId])=>[root,sessionId]))
      .toEqual(Array.from({length:2},()=>[owner.root ?? props.root,owner.sessionId ?? props.sessionId]));
  } finally { fixture.cleanupFixture(); }
});

it("retains only the selection ID through a reopened list error until a deliberate retry confirms the tab",async()=>{
  const fixture = browserFixture();
  try {
    render(<Workbench {...props}/>);
    await fixture.open();
    await fixture.chooseB();
    await fixture.close();
    const failed = fixture.delayNext();
    const afterClosing = fixture.browserPanel.mock.calls.length;
    await fixture.open();
    await act(async () => failed.reject(new Error("Fixture tab list unavailable")));
    expect(screen.getByRole("alert").textContent).toContain("Fixture tab list unavailable");
    expect(screen.queryByText(fixture.b.title)).toBeNull();
    expect(fixture.placeSince(afterClosing)).toEqual([]);
    const resolve = fixture.delayNext();
    await act(async () => { fireEvent.click(screen.getByRole("button",{name:"重试 · 浏览器标签页"})); });
    expect(screen.getByRole("status").textContent).toBe("正在加载…");
    expect(fixture.placeSince(afterClosing)).toEqual([]);
    await act(async () => resolve([fixture.a,fixture.liveB]));
    const picker=screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"});
    expect(picker.value).toBe(fixture.b.id);
    expect(picker.title).toBe(fixture.liveB.title);
    expect(fixture.browserPanel.mock.calls.slice(afterClosing).map(([, , command])=>command.operation)).toEqual(["list","list","show"]);
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.b.id]);
  } finally { fixture.cleanupFixture(); }
});

it("drops a prior owner preference after switching away and back while the workbench is closed",async()=>{
  const fixture = browserFixture();
  try {
    const view=render(<Workbench {...props}/>);
    await fixture.open();
    await fixture.chooseB();
    await fixture.close();
    const afterClosing = fixture.browserPanel.mock.calls.length;
    view.rerender(<Workbench {...props} sessionId="second"/>);
    view.rerender(<Workbench {...props}/>);
    const resolve=fixture.delayNext();
    await fixture.open();
    expect(fixture.placeSince(afterClosing)).toEqual([]);
    await act(async () => resolve([fixture.a,fixture.liveB]));
    expect(screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"}).value).toBe(fixture.a.id);
    expect(fixture.placeSince(afterClosing)).toEqual([fixture.a.id]);
  } finally { fixture.cleanupFixture(); }
});
