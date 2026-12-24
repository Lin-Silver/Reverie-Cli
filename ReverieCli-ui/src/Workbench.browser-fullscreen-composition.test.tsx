// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { BrowserPanelCommand, PanelTab } from "../electron/desktop-browser";
import { InteractiveView } from "./InteractiveView";
import type { ViewSegment } from "./types";
import { ViewPresentationProvider } from "./ViewPresentation";
import { Workbench } from "./Workbench";

vi.mock("./FileBrowser",()=>({FileBrowser:()=>null}));

it.each([false,true])("keeps fullscreen return focus and browser selection separate (changed owner: %s)",async changedOwner=>{
  const priorMove=Object.getOwnPropertyDescriptor(Element.prototype,"moveBefore");
  Element.prototype.moveBefore=function(node,child){ this.insertBefore(node,child); };
  vi.stubGlobal("IntersectionObserver",undefined);
  vi.stubGlobal("ResizeObserver",class { observe() {} disconnect() {} });
  const bounding=vi.spyOn(HTMLElement.prototype,"getBoundingClientRect").mockReturnValue({
    x:0,y:0,top:0,left:0,bottom:100,right:100,width:100,height:100,toJSON:()=>({}),
  });
  const root="C:/combined-isolated-browser", original="original-fixture";
  const current=changedOwner?"second-fixture":original;
  const first:PanelTab={id:"a",title:"Fixture first tab",url:"about:blank",busy:false,canGoBack:false,canGoForward:false};
  const second:PanelTab={...first,id:"b",title:"Fixture old second title",canGoBack:true};
  const newSecond={...second,title:"Fixture fresh second title"};
  let resolveList!:(items:PanelTab[])=>void;
  const laterList=new Promise<PanelTab[]>(done=>{ resolveList=done; });
  let reads=0;
  const browserPanel=vi.fn((_root:string,_session:string,command:BrowserPanelCommand)=>{
    if(command.operation==="list") return ++reads===1 ? Promise.resolve([first,second]) : laterList;
    if(command.operation==="show" || command.operation==="hide")return Promise.resolve([]);
    throw new Error("Unexpected browser operation in a read-and-render fixture.");
  });
  const request=vi.fn((operation:string,_args:unknown)=>{
    if(operation!=="getView")throw new Error("Unexpected view operation in a read-and-render fixture.");
    return new Promise(()=>{});
  });
  const workbench=vi.fn(async(operation:string)=>{
    if(operation==="reviews")return {reviews:[]};
    if(operation==="runs")return {runs:[]};
    if(operation==="snapshot")return {root,version:"fixture",indexVersion:"index",head:"head",branch:"main",scope:"working",base:"",conflicts:[],files:[]};
    throw new Error("Unexpected Workbench operation in a read-and-render fixture.");
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{browserPanel,request,workbench,onEvent:()=>()=>{}}});
  const segment:ViewSegment={title:"Own inert view",viewId:"fixture-view",sessionId:original,revision:1,summary:"No frame for this integration check.",status:"ready"};
  const props={root,running:false,onDraft:vi.fn(),onReview:vi.fn()};
  const view=(showView:boolean,sessionId:string)=><ViewPresentationProvider>
    {showView && <InteractiveView segment={segment}/>}
    <div className="composer"><textarea aria-label="Combined composer"/></div>
    <Workbench {...props} sessionId={sessionId}/>
  </ViewPresentationProvider>;
  try {
    const mounted=render(view(true,original));
    await act(async()=>{fireEvent.click(screen.getByRole("button",{name:"工作面板"}));});
    const browserButton=screen.getByRole("button",{name:"浏览器"});
    await act(async()=>{fireEvent.click(browserButton);});
    const picker=await screen.findByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"});
    await act(async()=>{fireEvent.change(picker,{target:{value:second.id}});});
    expect(picker.value).toBe(second.id);
    const fullscreen=await waitFor(()=>{
      const target=mounted.container.querySelector<HTMLElement>("[data-view-mode=fullscreen]");
      expect(target).toBeTruthy();
      return target!;
    });
    fullscreen.focus();
    await act(async()=>{fireEvent.click(fullscreen);});
    const exit=await waitFor(()=>{
      const target=mounted.container.querySelector<HTMLElement>(".workbench-view-slot [data-view-mode=inline]");
      expect(target).toBeTruthy();
      return target!;
    });
    expect(document.activeElement).toBe(exit);
    expect(screen.queryByRole("combobox",{name:"浏览器标签页"})).toBeNull();
    const atFullscreen=browserPanel.mock.calls.length;
    if(changedOwner)await act(async()=>{mounted.rerender(view(true,current));});
    await act(async()=>{mounted.rerender(view(false,current));});
    await waitFor(()=>expect(browserButton.getAttribute("aria-pressed")).toBe("true"));
    expect(exit.isConnected).toBe(false);
    if(!changedOwner)await waitFor(()=>expect(document.activeElement).toBe(browserButton));
    else {
      await act(async()=>{await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));});
      expect(document.activeElement).toBe(document.body);
    }
    expect(screen.getByRole("status").textContent).toBe("正在加载…");
    expect(screen.queryByText(second.title)).toBeNull();
    expect(browserPanel.mock.calls.slice(atFullscreen).map(([, , c])=>c.operation)).toEqual(["list"]);

    await act(async()=>{resolveList([first,newSecond]);});
    const restored=screen.getByRole<HTMLSelectElement>("combobox",{name:"浏览器标签页"});
    expect(restored.value).toBe(changedOwner?first.id:second.id);
    expect(restored.title).toBe(changedOwner?first.title:newSecond.title);
    if(!changedOwner)expect(document.activeElement).toBe(browserButton);
    else expect(document.activeElement).toBe(document.body);
    expect(browserPanel.mock.calls.slice(atFullscreen)).toEqual([
      [root,current,{operation:"list"}],
      [root,current,{operation:"show",tab:changedOwner?first.id:second.id,bounds:{x:0,y:0,width:100,height:100}}],
    ]);
    expect(request.mock.calls).toEqual([["getView",{sessionId:original,viewId:"fixture-view",revision:1}]]);
    expect(mounted.container.querySelector("iframe")).toBeNull();
  } finally {
    cleanup();
    bounding.mockRestore();
    vi.unstubAllGlobals();
    if(priorMove)Object.defineProperty(Element.prototype,"moveBefore",priorMove);
    else delete (Element.prototype as Partial<Element>).moveBefore;
    localStorage.clear();
  }
});