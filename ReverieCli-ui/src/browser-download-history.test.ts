
import {expect,it} from "vitest";
import {groupTranscriptMessages} from "./session-utils";
import {browserDeliveryLabel,parseBrowserActivityFailure,parseBrowserDownloadReceipt} from "./browser-result";
import {emptyLiveTurnBatch,mergeLiveTurnBatch} from "./live-stream";
import type {LiveTurn,SessionMessage} from "./types";

const path = "reports/synthetic-report.txt";
const id = "ordinary-download";
const collision = {success:false,output:"",error:"Browser download destination already exists.",data:{},status:"error"};
const call = (callId: string = id, action = "download"): SessionMessage => ({
  role:"assistant",content:"",
  tool_calls:[{id:callId,type:"function",function:{name:"browser",arguments:JSON.stringify({action,path})}}],
});
const result = (payload: object, callId: string = id, name = "browser"): SessionMessage =>
  ({role:"tool",name,tool_call_id:callId,content:JSON.stringify(payload)});
function activity(messages: SessionMessage[]) {
  return groupTranscriptMessages(messages,"offline").flatMap(row => row.kind === "activity" ? row.events : []);
}
function completed(callId: string = id) {
  const data={request_id:callId,observation_id:null,delivery:"completed",result:{type:"changed"},
    file:{path,bytes:17,sha256:"ab".repeat(32)}};
  return {success:true,output:JSON.stringify(data),error:null,data,status:"success"};
}

it("keeps an existing destination a failure with untouched raw details and no inferred delivery",()=>{
  const raw=result(collision);
  const [event]=activity([call(),raw]);
  expect(event).toMatchObject({success:false,status:"error",output:raw.content});
  expect(event.error).toBe(collision.error);
  // Only the host fixed message is promoted; other raw errors remain in details.
  const rawOther=result({...collision,error:"Browser download destination already exists. Fixture detail."});
  const [other]=activity([call(),rawOther]);
  expect(other).toMatchObject({success:false,status:"error",output:rawOther.content});
  expect(other).not.toHaveProperty("error");
  expect(parseBrowserActivityFailure("browser",event)).toBeNull();
  expect(parseBrowserDownloadReceipt("browser",event)).toBeNull();
});

it("shows the original successful receipt, not a second receipt for the same destination",()=>{
  const first="first-ordinary-download", second="second-ordinary-download";
  const events=activity([call(first),result(completed(first),first),call(second),result(collision,second)]);
  expect(events.map(e=>({id:e.tool_call_id,status:e.status}))).toEqual([
    {id:first,status:"success"},{id:second,status:"error"},
  ]);
  expect(events.map(e=>parseBrowserDownloadReceipt("browser",e))).toEqual([{path,bytes:17},null]);
});

it("preserves ordinary completed success and an explicit unknown-delivery warning",()=>{
  const [ok]=activity([call(),result(completed())]);
  expect(parseBrowserDownloadReceipt("browser",ok)).toEqual({path,bytes:17});
  const unknown={...collision,error:"Browser delivery is unknown.",data:{code:"adapter_rejected",delivery:"unknown"}};
  const [warning]=activity([call(),result(unknown)]);
  expect(parseBrowserActivityFailure("browser",warning)?.data.delivery).toBe("unknown");
});

it("does not claim a new state without the matching ordinary browser call and exact native envelope",()=>{
  const variants=[
    [result(collision)],
    [call(),result(collision,id,"file_ops")],
    [call(id,"download_post"),result(collision)],
    [call(),result({...collision,extra:true})],
    [call(),result({...collision,data:{unexpected:true}})],
    [call(),result({...collision,output:"unrelated"})],
    [call(),result({...collision,error:"X".repeat(1025)})],
    [call(),result({...collision,error:" "})],
  ];
  for(const messages of variants){
    const [event]=activity(messages);
    expect(event).toMatchObject({status:"success",output:messages.at(-1)?.content});
    expect(event).not.toHaveProperty("error");
    expect(parseBrowserDownloadReceipt("browser",event)).toBeNull();
  }
});



const liveStart = (id: string, action = "download", toolName = "browser") => ({
  event:"tool_start",type:"tool_start",tool_name:toolName,tool_call_id:id,arguments:{action,path},
});
const liveResult = (id: string,payload: object,toolName = "browser") => ({
  event:"tool_result",type:"tool_result",tool_name:toolName,tool_call_id:id,...payload,
});
const waitingCancelled = {
  success:false,output:"",error:"Run cancelled while waiting for approval.",status:"cancelled",
  data:{delivery:"not_started"},
};
const liveTurn: LiveTurn = {
  userText:"Read the report.",assistantText:"",reasoningText:"",events:[],segments:[],error:"",
};
function live(events: Array<Record<string, unknown>>, previous = liveTurn) {
  return mergeLiveTurnBatch(previous,{...emptyLiveTurnBatch(),events});
}

it("surfaces the same not-sent status live as in history when an ordinary download is cancelled before dispatch",()=>{
  const attempt = "cancelled-report";
  const recorded = activity([call(attempt),result(waitingCancelled,attempt)])[0];
  expect(parseBrowserActivityFailure("browser",recorded)?.data.delivery).toBe("not_started");
  const opening = live([liveStart(attempt)]);
  const ended = live([liveResult(attempt,waitingCancelled)],opening);
  const withLateProgress = live([{event:"tool_progress",tool_call_id:attempt,text:"Previous UI progress"}],ended);
  expect(withLateProgress.events).toEqual(ended.events);
  expect(withLateProgress.segments).toEqual(ended.segments);
  const segment = withLateProgress.segments?.find(item => item.kind === "activity");
  if (!segment) throw new Error("Missing live card");
  const [card] = segment.events;
  expect(card).toMatchObject({status:"cancelled",success:false,error:waitingCancelled.error,arguments:{action:"download"}});
  expect(parseBrowserDownloadReceipt("browser",card)).toBeNull();
  const shown = parseBrowserActivityFailure("browser",card);
  expect(shown).toEqual(parseBrowserActivityFailure("browser",recorded));
  expect(shown && browserDeliveryLabel(shown.data.delivery)).toBe("\u672a\u53d1\u9001\u64cd\u4f5c");
});

it("keeps pending and unclear download activity out of the not-sent label",()=>{
  const attempt = "transient-report";
  const variants = [
    live([liveResult(attempt,waitingCancelled)]).events[0],
    live([liveStart(attempt,"upload"),liveResult(attempt,waitingCancelled)]).events[0],
    live([liveStart(attempt,"download","file_ops"),liveResult(attempt,waitingCancelled,"file_ops")]).events[0],
    ...[
      {...waitingCancelled,status:"pending_approval"},
      {...waitingCancelled,data:{delivery:"unknown"}},
      {...waitingCancelled,data:{delivery:"started"}},
      {...waitingCancelled,data:{}},
      {...waitingCancelled,error:" "},
      {...waitingCancelled,status:"error"},
    ].map(payload => live([liveStart(attempt),liveResult(attempt,payload)]).events[0]),
  ];
  for (const event of variants) {
    expect(parseBrowserActivityFailure(String(event.tool_name),event)).toBeNull();
    expect(parseBrowserDownloadReceipt(String(event.tool_name),event)).toBeNull();
  }
});

it("retains a verified empty-file receipt separately from cancelled and inconclusive attempts",()=>{
  const empty = "empty-report", cancelled = "cancelled-report", uncertain = "uncertain-report";
  const original = completed(empty);
  const payload = {...original,data:{...original.data,file:{...original.data.file,bytes:0}}};
  const unknown = {...collision,error:"Browser delivery is unknown.",data:{code:"adapter_rejected",delivery:"unknown"}};
  const result = live([
    liveStart(empty),liveResult(empty,payload),
    liveStart(cancelled),liveResult(cancelled,waitingCancelled),
    liveStart(uncertain),liveResult(uncertain,unknown),
  ]);
  expect(result.events.map(event=>parseBrowserDownloadReceipt("browser",event)))
    .toEqual([{path,bytes:0},null,null]);
  expect(result.events.map(event=>parseBrowserActivityFailure("browser",event)?.data.delivery))
    .toEqual([undefined,"not_started","unknown"]);
});
