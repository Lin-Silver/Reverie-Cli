// @vitest-environment jsdom
import {act, cleanup, fireEvent, render, screen, waitFor} from "@testing-library/react";
import {afterEach, expect, it, vi} from "vitest";
import type {UiLanguage} from "./i18n";
import {RecoveryLedgerNotice} from "./RecoveryLedgerNotice";
import {useRecovery, type RecoveryOwner} from "./recovery-state";

afterEach(cleanup);
const alice:RecoveryOwner={projectRoot:"C:/synthetic-a",sessionId:"synthetic-recovery-a"};
const beth:RecoveryOwner={projectRoot:"C:/synthetic-b",sessionId:"synthetic-recovery-b",assistantId:"aio"};
const messages={
  "zh-CN":"有恢复操作尚未结束。此页面不会自动重试。",
  "en-US":"A recovery is unfinished. This page won’t retry it automatically.",
} as const;
const committedJournal={id:"fixture-committed",checkpoint_id:"fixture-checkpoint",status:"committed",paths:["synthetic-file.txt"],error_count:0};
const unfinishedJournal={id:"fixture-pending",checkpoint_id:"fixture-checkpoint",status:"recovery_required",paths:["synthetic-file.txt"],error_count:1};
const fixture=(owner:RecoveryOwner, count:unknown=undefined, available=true, journals=[unfinishedJournal])=>({
  type:"recovery",
  recovery:{available,session_id:owner.sessionId,revision:9,summary:count===undefined?{}:{pending_journals:count},checkpoints:[],operations:[],journals},
});
function install(handler:(_action:string, _owner:RecoveryOwner)=>Promise<unknown>) {
  const request=vi.fn(async(action:string, target:RecoveryOwner)=>{
    expect(action).toBe("getRecovery");
    return handler(action,target);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{request,onEvent:()=>()=>{}}});
  return request;
}
function Harness({owner,language}:{owner:RecoveryOwner;language:UiLanguage}) {
  const controller=useRecovery(true,owner,true,()=>{});
  return <>
    <button onClick={()=>void controller.refresh()}>Refresh fixture</button>
    <output data-testid="state">{controller.loading?"loading":controller.error||String(controller.inspected)}</output>
    <output data-testid="review-availability">{String(controller.canRestore)}</output>
    <RecoveryLedgerNotice controller={controller} language={language}/>
  </>;
}

it.each(["zh-CN","en-US"] as const)("announces a persisted unfinished journal on a fresh owner inspection in %s",async language=>{
  const request=install(async()=>fixture(alice,2,true,[committedJournal,unfinishedJournal]));
  render(<Harness owner={alice} language={language}/>);
  expect((await screen.findByText(messages[language])).getAttribute("role")).toBe("status");
  expect(screen.getByTestId("review-availability").textContent).toBe("true");
  expect(screen.queryByText("synthetic-file.txt")).toBeNull();
  expect(request.mock.calls).toEqual([["getRecovery",alice]]);
});

it.each([
  {label:"missing old count",count:undefined,available:true,journals:[unfinishedJournal]},
  {label:"zero, committed",count:0,available:true,journals:[committedJournal]},
  {label:"zero, ordinary terminal conflict",count:0,available:true,journals:[{...committedJournal,status:"conflict"}]},
  {label:"negative",count:-1,available:true,journals:[unfinishedJournal]},
  {label:"fractional",count:1.5,available:true,journals:[unfinishedJournal]},
  {label:"numeric string",count:"1",available:true,journals:[unfinishedJournal]},
  {label:"overflow",count:Number.MAX_SAFE_INTEGER+1,available:true,journals:[unfinishedJournal]},
  {label:"source unavailable",count:2,available:false,journals:[unfinishedJournal]},
  {label:"summary absent",count:undefined,available:true,journals:[unfinishedJournal]},
])("does not infer unfinished or completed status from $label",async ({label,count,available,journals})=>{
  const wire=fixture(alice,count,available,journals);
  const request=install(async()=>label==="summary absent"?{...wire,recovery:{...wire.recovery,summary:undefined}}:wire);
  render(<Harness owner={alice} language="en-US"/>);
  await waitFor(()=>expect(screen.getByTestId("state").textContent).toBe("true"));
  expect(screen.queryByText(messages["en-US"])).toBeNull();
  expect(screen.queryByText("synthetic-file.txt")).toBeNull();
  expect(request.mock.calls).toEqual([["getRecovery",alice]]);
});

it("does not keep an old notice as current during a refresh or after read error",async()=>{
  let reject!: (reason: Error)=>void;
  let calls=0;
  const request=install(async()=>++calls===1?fixture(alice,1):new Promise((_,fail)=>{reject=fail;}));
  render(<Harness owner={alice} language="en-US"/>);
  await screen.findByText(messages["en-US"]);
  fireEvent.click(screen.getByRole("button",{name:"Refresh fixture"}));
  await waitFor(()=>expect(screen.getByTestId("state").textContent).toBe("loading"));
  expect(screen.queryByText(messages["en-US"])).toBeNull();
  await act(async()=>reject(Error("Synthetic read unavailable")));
  await waitFor(()=>expect(screen.getByTestId("state").textContent).toBe("Synthetic read unavailable"));
  expect(screen.queryByText(messages["en-US"])).toBeNull();
  expect(request.mock.calls).toEqual([["getRecovery",alice],["getRecovery",alice]]);
});

it("does not show a positive result arriving late for a different owner",async()=>{
  let completeAlice!: (reply:unknown)=>void;
  const request=install(async(_action,target)=>target.sessionId===alice.sessionId?
    new Promise(resolve=>{completeAlice=resolve;}):fixture(beth,0,true,[committedJournal]));
  const {rerender}=render(<Harness owner={alice} language="en-US"/>);
  await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
  rerender(<Harness owner={beth} language="en-US"/>);
  await waitFor(()=>expect(screen.getByTestId("state").textContent).toBe("true"));
  await act(async()=>completeAlice(fixture(alice,1)));
  expect(screen.queryByText(messages["en-US"])).toBeNull();
  expect(request.mock.calls).toEqual([["getRecovery",alice],["getRecovery",beth]]);
});
