// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AttachmentCards, InputContext, type InputControls } from "./ComposerExtras";
import type { ComposerAttachment } from "../electron/attachments";

const attachment=(id:string):ComposerAttachment=>({id,name:`${id}.png`,relativePath:`${id}.png`,size:40,kind:"reference",status:"ready",version:"fixture-v1",thumbnail:"data:image/png;base64,AAA="});
const a=attachment("first"), b=attachment("second");
const controls:InputControls={projectRoot:"C:/synthetic",sessionId:"owned-fixture",behavior:"queue",setBehavior:vi.fn(),streaming:true,streamReady:true,streamSettingBusy:false,streamRequired:false,toggleStreaming:vi.fn(),paste:vi.fn(),moveAttachment:vi.fn(),retryAttachment:vi.fn(),closeMentions:vi.fn(),error:"",status:"",queue:[],queuePaused:false,editQueue:vi.fn(),moveQueue:vi.fn(),deleteQueue:vi.fn(),resumeQueue:vi.fn(),forceStop:vi.fn(),vision:true,running:false,approval:false,sessionStates:{},steer:vi.fn()};
const tree=(items:ComposerAttachment[])=><InputContext.Provider value={controls}><button>New destination</button><AttachmentCards items={items} remove={vi.fn()}/></InputContext.Provider>;
function pendingPreview(items:ComposerAttachment[]) {
  let finish!:(value:unknown)=>void;
  const request=vi.fn(()=>new Promise<unknown>(resolve=>{finish=resolve;}));
  vi.stubGlobal("reverie",{workbench:request});
  const rendered=render(tree(items));
  fireEvent.click(screen.getByRole("button",{name:/^first.png/}));
  expect(screen.getByRole("dialog")).toBeTruthy();
  return {rendered,request,finish:()=>act(async()=>finish({kind:"image",version:"fixture-v1",url:"data:image/png;base64,AAA="}))};
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it("closes a pending preview when just that attachment is removed while another remains",async()=>{
  const {rendered,request,finish}=pendingPreview([a,b]);
  rendered.rerender(tree([b]));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button",{name:/^second.png/})).toBeTruthy();
  await finish();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
});

it("does not resurrect a retired preview when new attachments arrive after the list clears",async()=>{
  const {rendered,request,finish}=pendingPreview([a]);
  rendered.rerender(tree([]));
  expect(screen.queryByRole("dialog")).toBeNull();
  await finish();
  rendered.rerender(tree([b]));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button",{name:/^second.png/})).toBeTruthy();
  expect(request).toHaveBeenCalledTimes(1);
});

it("does not treat a changed attachment binding with the same ID as the old preview or steal newer focus",async()=>{
  const {rendered,request,finish}=pendingPreview([a]);
  const destination=screen.getByRole("button",{name:"New destination"});
  destination.focus();
  const replacement={...a,relativePath:"replacement.png",version:"fixture-v2"};
  rendered.rerender(tree([replacement]));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(destination);
  await finish();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
});

it("preserves an unchanged binding through reorder and cloned metadata without requesting it again",async()=>{
  const {rendered,request,finish}=pendingPreview([a,b]);
  rendered.rerender(tree([{...b},{...a}]));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await finish();
  expect(within(screen.getByRole("dialog")).getByRole("img").getAttribute("src")).toBe("data:image/png;base64,AAA=");
  expect(request).toHaveBeenCalledTimes(1);
});
