// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { GoalSummary, InputContext, type InputControls } from "./ComposerExtras";
import type { Goal } from "../electron/session-workspace";

const controls:InputControls={projectRoot:"C:/synthetic",sessionId:"fixture-session",behavior:"queue",setBehavior:vi.fn(),streaming:true,streamReady:true,streamSettingBusy:false,streamRequired:false,toggleStreaming:vi.fn(),paste:vi.fn(),moveAttachment:vi.fn(),retryAttachment:vi.fn(),closeMentions:vi.fn(),error:"",status:"",queue:[],queuePaused:false,editQueue:vi.fn(),moveQueue:vi.fn(),deleteQueue:vi.fn(),resumeQueue:vi.fn(),forceStop:vi.fn(),vision:true,running:false,approval:false,sessionStates:{},steer:vi.fn()};
const goal=(title:string,verified:number):Goal=>({title,conditions:"Fixture",validationCommands:"",revisions:[],steps:Array.from({length:2},(_,i)=>({id:String(i),text:`Fixture ${i+1}`,state:i<verified?"verified":"pending",source:"fixture"}))});
function deferred() {
  let complete!:(value:{goal:Goal|null})=>void,reject!:(reason:unknown)=>void;
  const promise=new Promise<{goal:Goal|null}>((ok,fail)=>{complete=ok;reject=fail;});
  return {promise,complete,reject};
}
const refresh=()=>fireEvent(window,new Event("reverie:goal-changed"));
async function setup() {
  const older=deferred(), newer=deferred();
  const workbench=vi.fn().mockResolvedValueOnce({goal:goal("Initial",0)}).mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise);
  vi.stubGlobal("reverie",{workbench});
  render(<InputContext.Provider value={controls}><GoalSummary/></InputContext.Provider>);
  await screen.findByText("Initial");
  refresh();refresh();
  expect(workbench).toHaveBeenCalledTimes(3);
  expect(workbench.mock.calls).toEqual(Array.from({length:3},()=>["goal",{projectRoot:controls.projectRoot,sessionId:controls.sessionId}]));
  return {older,newer,workbench};
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it("does not reverse a newer verified count or title when an earlier same-session read arrives last",async()=>{
  const {older,newer,workbench}=await setup();
  await act(async()=>newer.complete({goal:goal("Latest",2)}));
  expect(screen.getByText("Latest")).toBeTruthy();
  expect(screen.getByText("2/2 验证通过")).toBeTruthy();
  await act(async()=>older.complete({goal:goal("Old",1)}));
  expect(screen.getByText("Latest")).toBeTruthy();
  expect(screen.getByText("2/2 验证通过")).toBeTruthy();
  expect(screen.queryByText("Old")).toBeNull();
  expect(workbench).toHaveBeenCalledTimes(3);
});

it("does not let an obsolete read error replace a newer successful current summary",async()=>{
  const {older,newer}=await setup();
  await act(async()=>newer.complete({goal:goal("Latest",2)}));
  await act(async()=>older.reject(Error("Obsolete fixture error")));
  expect(screen.getByText("Latest")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("keeps the current read error until the next explicit refresh succeeds",async()=>{
  const {older,newer,workbench}=await setup();
  await act(async()=>newer.reject(Error("Latest fixture error")));
  expect(screen.getByRole("alert").textContent).toContain("Latest fixture error");
  await act(async()=>older.complete({goal:goal("Obsolete",1)}));
  expect(screen.getByRole("alert").textContent).toContain("Latest fixture error");
  expect(screen.queryByText("Obsolete")).toBeNull();
  workbench.mockResolvedValueOnce({goal:goal("Recovered",1)});
  refresh();
  await screen.findByText("Recovered");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(workbench).toHaveBeenCalledTimes(4);
});

it("does not resurrect a removed goal from an older successful response",async()=>{
  const {older,newer}=await setup();
  await act(async()=>newer.complete({goal:null}));
  expect(screen.queryByText("Initial")).toBeNull();
  await act(async()=>older.complete({goal:goal("Removed goal",1)}));
  expect(screen.queryByText("Removed goal")).toBeNull();
  expect(screen.queryByRole("button",{name:"目标与计划"})).toBeNull();
});
