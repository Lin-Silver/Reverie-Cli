// @vitest-environment jsdom
import { useRef } from "react";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { usePaneMotion } from "./usePaneMotion";

const cancel=vi.fn(),animate=vi.fn();
const reducedListeners=new Set<(event:MediaQueryListEvent)=>void>();
const resizeCallbacks=new Set<()=>void>();
const media={
  matches:false,
  addEventListener:(_type:string,listener:(event:MediaQueryListEvent)=>void)=>reducedListeners.add(listener),
  removeEventListener:(_type:string,listener:(event:MediaQueryListEvent)=>void)=>reducedListeners.delete(listener),
};
const originalAnimate=Object.getOwnPropertyDescriptor(HTMLElement.prototype,"animate");
beforeEach(()=>{
  cancel.mockClear();animate.mockReset();animate.mockImplementation(()=>({playState:"running",cancel}));
  Object.defineProperty(HTMLElement.prototype,"animate",{configurable:true,value:animate});
  vi.spyOn(HTMLElement.prototype,"offsetLeft","get").mockImplementation(function(this:HTMLElement){return Number(this.dataset.left||0);});
  vi.stubGlobal("matchMedia",()=>media);
  media.matches=false;reducedListeners.clear();resizeCallbacks.clear();
  vi.stubGlobal("ResizeObserver",class {
    constructor(private callback:()=>void){resizeCallbacks.add(callback);}
    observe(){}
    disconnect(){resizeCallbacks.delete(this.callback);}
  });
  delete document.documentElement.dataset.motionInput;
});
afterEach(()=>{
  cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();
  if(originalAnimate)Object.defineProperty(HTMLElement.prototype,"animate",originalAnimate);
  else Reflect.deleteProperty(HTMLElement.prototype,"animate");
});

function Scene({left,collapsed,ready=true,visible=true}:{left:number;collapsed:boolean;ready?:boolean;visible?:boolean}) {
  const shell=useRef<HTMLDivElement>(null);
  usePaneMotion(shell,collapsed,ready,"classic",false);
  if(!visible)return <p>Loading</p>;
  return <div ref={shell}><main className="main-area" data-left={left} style={{transform:"none"}}>Conversation</main></div>;
}
function collapseFrame(distance:number) {
  expect(animate.mock.calls.at(-1)?.[0]).toEqual([{transform:`translateX(${distance}px)`},{transform:"translateX(0)"}]);
}

it("uses the actual most recent reflow position rather than a stale width when the sidebar folds",()=>{
  const view=render(<Scene left={200} collapsed={false}/>);
  view.rerender(<Scene left={340} collapsed={false}/>);
  for(const resize of resizeCallbacks)resize();
  expect(animate).not.toHaveBeenCalled();
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(animate).toHaveBeenCalledTimes(1);
  collapseFrame(340);
  // An unrelated committed render must not cancel an in-flight animation.
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(cancel).not.toHaveBeenCalled();
  expect(animate).toHaveBeenCalledTimes(1);
});

it("retires the old animation when the shell disappears and does not animate a newly mounted shell",()=>{
  const view=render(<Scene left={260} collapsed={false}/>);
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(animate).toHaveBeenCalledTimes(1);
  view.rerender(<Scene left={0} collapsed={true} visible={false} ready={false}/>);
  expect(cancel).toHaveBeenCalledTimes(1);
  view.rerender(<Scene left={300} collapsed={false}/>);
  expect(animate).toHaveBeenCalledTimes(1);
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(animate).toHaveBeenCalledTimes(2);
  collapseFrame(300);
});

it("cancels in-flight motion as soon as the system requests reduced motion",()=>{
  const view=render(<Scene left={260} collapsed={false}/>);
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(animate).toHaveBeenCalledTimes(1);
  media.matches=true;
  for(const listener of reducedListeners)listener({matches:true} as MediaQueryListEvent);
  expect(cancel).toHaveBeenCalledTimes(1);
  view.rerender(<Scene left={260} collapsed={false}/>);
  expect(animate).toHaveBeenCalledTimes(1);
});

it("continues to suppress sidebar animation for keyboard navigation",()=>{
  const view=render(<Scene left={260} collapsed={false}/>);
  fireEvent.keyDown(document,{key:"Tab"});
  view.rerender(<Scene left={0} collapsed={true}/>);
  expect(animate).not.toHaveBeenCalled();
});
