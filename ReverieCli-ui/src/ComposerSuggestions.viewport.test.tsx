// @vitest-environment jsdom
import { useRef } from "react";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ComposerSuggestions } from "./ComposerSuggestions";

const choose=vi.fn(), select=vi.fn(), close=vi.fn();
const option={id:"fixture",kind:"file" as const,label:"Notes",description:"Synthetic display fixture",value:"notes.txt"};
type Bounds={top:number;bottom:number;left:number;width:number};
let bounds:Bounds;
let oldWidth=window.innerWidth,oldHeight=window.innerHeight;

function viewport(width:number,height:number,next:Bounds) {
  Object.defineProperty(window,"innerWidth",{configurable:true,value:width});
  Object.defineProperty(window,"innerHeight",{configurable:true,value:height});
  bounds=next;
}
function Preview() {
  const anchor=useRef<HTMLDivElement>(null);
  return <><div ref={anchor} data-testid="anchor"><textarea aria-label="Draft" /></div>
    <ComposerSuggestions anchor={anchor} id="fixture-options" title="Suggestions" hint="Fixture" options={[option]} selected={0} loading={false} choose={choose} select={select} close={close} />
  </>;
}
const panel=()=>screen.getByRole("listbox",{name:"Suggestions"}).parentElement!;
function assertContained(width:number,height:number) {
  const style=panel().style;
  const offset=Number.parseFloat(style.top||style.bottom);
  const panelHeight=Number.parseFloat(style.maxHeight);
  const left=Number.parseFloat(style.left),panelWidth=Number.parseFloat(style.width);
  expect(offset).toBeGreaterThanOrEqual(12);
  expect(offset+panelHeight).toBeLessThanOrEqual(height-12);
  expect(left).toBeGreaterThanOrEqual(12);
  expect(left+panelWidth).toBeLessThanOrEqual(width-12);
  expect(within(panel()).getByRole("option",{name:/Notes/})).toBeTruthy();
}

beforeEach(()=>{
  oldWidth=window.innerWidth;oldHeight=window.innerHeight;
  vi.spyOn(HTMLElement.prototype,"getBoundingClientRect").mockImplementation(function(this:HTMLElement){
    if(this.dataset.testid==="anchor")return new DOMRect(bounds.left,bounds.top,bounds.width,bounds.bottom-bounds.top);
    return new DOMRect();
  });
});
afterEach(()=>{
  cleanup();
  Object.defineProperty(window,"innerWidth",{configurable:true,value:oldWidth});
  Object.defineProperty(window,"innerHeight",{configurable:true,value:oldHeight});
  vi.restoreAllMocks();choose.mockClear();select.mockClear();close.mockClear();
});

it("still places the list above the bottom composer when space is available",()=>{
  viewport(1000,700,{top:500,bottom:620,left:400,width:300});
  render(<Preview/>);
  expect(panel().style.top).toBe("");
  expect(panel().style.bottom).toBe("208px");
  expect(panel().style.maxHeight).toBe("392px");
  assertContained(1000,700);
  expect(choose).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it("moves below a raised composer after resize when above is too short",()=>{
  viewport(1000,700,{top:500,bottom:620,left:400,width:300});
  render(<Preview/>);
  const input=screen.getByRole("textbox",{name:"Draft"});
  input.focus();
  viewport(1000,500,{top:40,bottom:120,left:400,width:300});
  fireEvent(window,new Event("resize"));
  expect(panel().style.top).toBe("128px");
  expect(panel().style.bottom).toBe("");
  assertContained(1000,500);
  expect(document.activeElement).toBe(input);
  expect(choose).not.toHaveBeenCalled();
  expect(select).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it("keeps a usable list within both edges when a tall draft fills a short narrow viewport",()=>{
  viewport(250,240,{top:40,bottom:210,left:120,width:500});
  render(<Preview/>);
  assertContained(250,240);
  expect(Number.parseFloat(panel().style.maxHeight)).toBeGreaterThanOrEqual(180);
  expect(panel().style.width).toBe("226px");
  expect(choose).not.toHaveBeenCalled();
});
