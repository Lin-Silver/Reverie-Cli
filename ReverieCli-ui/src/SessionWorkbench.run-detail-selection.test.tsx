// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from "@testing-library/react";
import {afterEach,expect,it,vi} from "vitest";
import type {RunRecord} from "../electron/session-workspace";
import {I18nProvider} from "./i18n";
import {SessionWorkbench} from "./SessionWorkbench";
import type {DesktopState} from "./types";

afterEach(()=>{cleanup();vi.unstubAllGlobals();});

function deferred<T>() {
  let resolve!:(value:T)=>void;
  let reject!:(reason:Error)=>void;
  const promise=new Promise<T>((yes,no)=>{resolve=yes;reject=no;});
  return {promise,resolve,reject};
}

const root="C:/synthetic-run-detail-selection";
const sessionId="synthetic-shared-session";
const base={projectRoot:root,sessionId,branch:"fixture-branch",createdAt:"2026-12-20T05:00:00.000Z",input:null};
const older:RunRecord={...base,id:"old-cancelled-run-detail",model:"older-cancelled-fixture",state:"cancelled",
  endedAt:"2026-12-20T05:00:01.000Z",result:{fixture:"Old cancelled transfer detail marker."}};
const newest:RunRecord={...base,id:"new-current-run-detail",model:"newer-current-fixture",state:"completed",
  endedAt:"2026-12-20T05:00:02.000Z",result:{fixture:"Current result detail marker."}};

it.each(["success","failure"] as const)("keeps the newest same-owner run detail when an older detail finishes with %s",async olderResult=>{
  const late=deferred<RunRecord>(), current=deferred<RunRecord>();
  let runsReads=0;
  const workbench=vi.fn(async(operation:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root||payload.sessionId!==sessionId||"assistantId" in payload)throw Error("Unexpected mock run owner");
    if(operation==="runs"){
      const b=++runsReads===1?newest:{...newest,model:"refreshed-current-fixture"};
      return {runs:[older,b]};
    }
    if(operation==="run-detail"&&payload.id===older.id)return late.promise;
    if(operation==="run-detail"&&payload.id===newest.id)return current.promise;
    if(operation==="terminals")return {terminals:[]};
    if(operation==="actions")return {actions:[]};
    if(operation==="goal")return {goal:null};
    if(operation==="notifications")return {notifications:[],muted:false,supported:false};
    throw Error("Unexpected non-read synthetic action: "+operation);
  });
  const request=vi.fn(()=>{throw Error("Unexpected direct core action");});
  const onDraft=vi.fn(),onNavigate=vi.fn();
  vi.stubGlobal("reverie",{workbench,request});
  render(<I18nProvider language="en-US"><SessionWorkbench root={root} sessionId={sessionId} running={false}
    state={{workspace:{mode:"reverie"}} as DesktopState} onDraft={onDraft} onNavigate={onNavigate}/></I18nProvider>);
  fireEvent.click(screen.getByRole("button",{name:"Run history"}));
  const oldRow=await screen.findByRole("button",{name:/older-cancelled-fixture/});
  const newRow=screen.getByRole("button",{name:/newer-current-fixture/});
  fireEvent.click(oldRow);
  fireEvent.click(newRow);
  await act(async()=>{ current.resolve(newest); });
  const shown=(await screen.findByText(newest.id,{exact:true})).closest("article")!;
  expect(within(shown).getByText(/Current result detail marker/)).toBeTruthy();

  await act(async()=>{
    if(olderResult==="success")late.resolve(older);
    else late.reject(new Error("Late obsolete detail read failure."));
  });
  expect(screen.getByText(newest.id,{exact:true})).toBeTruthy();
  expect(screen.queryByText(older.id,{exact:true})).toBeNull();
  expect(screen.queryByText(/Old cancelled transfer detail marker/)).toBeNull();
  expect(screen.queryByText("Late obsolete detail read failure.",{exact:true})).toBeNull();

  await act(async()=>{ fireEvent.click(screen.getByRole("button",{name:/^Refresh$/})); });
  await screen.findByRole("button",{name:/refreshed-current-fixture/});
  expect(screen.getByText(newest.id,{exact:true})).toBeTruthy();
  expect(screen.queryByText(older.id,{exact:true})).toBeNull();
  expect(workbench.mock.calls.filter(([op])=>op==="run-detail").map(([,p])=>p)).toEqual([
    {projectRoot:root,sessionId,id:older.id},
    {projectRoot:root,sessionId,id:newest.id},
  ]);
  expect(request).not.toHaveBeenCalled();
  expect(onDraft).not.toHaveBeenCalled();
  expect(onNavigate).not.toHaveBeenCalled();
});


it("retires prior run detail actions when a newly selected run is pending or fails",async()=>{
  const next=deferred<RunRecord>();
  const latestError="Current selected run detail read failure.";
  const workbench=vi.fn(async(operation:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root||payload.sessionId!==sessionId||"assistantId" in payload)throw Error("Unexpected mock run owner");
    if(operation==="runs")return {runs:[older,newest]};
    if(operation==="run-detail"&&payload.id===older.id)return older;
    if(operation==="run-detail"&&payload.id===newest.id)return next.promise;
    if(operation==="terminals")return {terminals:[]};
    if(operation==="actions")return {actions:[]};
    if(operation==="goal")return {goal:null};
    if(operation==="notifications")return {notifications:[],muted:false,supported:false};
    throw Error("Unexpected non-read synthetic action: "+operation);
  });
  const request=vi.fn(()=>{throw Error("Unexpected direct core action");});
  const onDraft=vi.fn(),onNavigate=vi.fn();
  vi.stubGlobal("reverie",{workbench,request});
  render(<I18nProvider language="en-US"><SessionWorkbench root={root} sessionId={sessionId} running={false}
    state={{workspace:{mode:"reverie"}} as DesktopState} onDraft={onDraft} onNavigate={onNavigate}/></I18nProvider>);
  fireEvent.click(screen.getByRole("button",{name:"Run history"}));
  fireEvent.click(await screen.findByRole("button",{name:/older-cancelled-fixture/}));
  const previous=(await screen.findByText(older.id,{exact:true})).closest("article")!;
  const previousActions=within(previous).getAllByRole("button");
  expect(previousActions).toHaveLength(2);
  const previousActionStillAvailable=()=>previousActions.some(button=>button.isConnected&&!(button as HTMLButtonElement).disabled);
  const nextRow=screen.getByRole("button",{name:/newer-current-fixture/});
  const callsBeforeNext=workbench.mock.calls.length;

  fireEvent.click(nextRow);
  const whilePending=previousActionStillAvailable();
  await act(async()=>{next.reject(new Error(latestError));});
  const afterFailure=previousActionStillAvailable();

  expect(screen.getByRole("alert").textContent).toContain(latestError);
  expect(screen.queryByText(newest.id,{exact:true})).toBeNull();
  expect(workbench.mock.calls.slice(callsBeforeNext)).toEqual([["run-detail",{projectRoot:root,sessionId,id:newest.id}]]);
  expect(request).not.toHaveBeenCalled();
  expect(onDraft).not.toHaveBeenCalled();
  expect(onNavigate).not.toHaveBeenCalled();
  expect({whilePending,afterFailure}).toEqual({whilePending:false,afterFailure:false});
});
