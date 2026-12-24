import { expect, it } from "vitest";
import { groupTranscriptMessages, resolveToolResultNames } from "./session-utils";
import type { SessionMessage } from "./types";

const atlas = "atlas_delivery_orchestrator";
const id = "mock-atlas-history-error";
const failed = JSON.stringify({ success:false, output:"", error:"Synthetic Atlas failure", data:{}, status:"error" });
const success = JSON.stringify({ success:true, output:"", error:null, data:{}, status:"success" });
const start = (name=atlas, role="assistant"):SessionMessage => ({role,content:null,tool_calls:[{id,function:{name,arguments:"{}"}}]});
const result = (content:unknown, name:string|undefined=atlas, resultId=id):SessionMessage => ({role:"tool",name,content,tool_call_id:resultId});
const events = (...messages:SessionMessage[]) => groupTranscriptMessages(resolveToolResultNames(messages)).flatMap(row=>row.kind==="activity"?row.events:[]);

it("keeps an owned canonical Atlas error failed after resolving the stored tool name",()=>{
  expect(events(start(),{...result(failed),name:undefined})).toMatchObject([{event:"tool_result",tool_name:atlas,success:false,status:"error",output:failed}]);
});
it("preserves the confirmed failure and keeps a subsequent nonempty result only as a warning",()=>{
  const rows=events(start(),result(failed),result(success));
  expect(rows).toHaveLength(2);
  expect(rows[0]).toMatchObject({event:"tool_result",tool_name:atlas,success:false,status:"error",output:failed});
  expect(rows[1]).toMatchObject({event:"tool_result",tool_name:atlas,status:"warning",output:success});
  expect(rows[1].success).toBeUndefined();
  expect(rows[1].tool_call_id).toBeUndefined();
});
it("does not overwrite the error with a same-call blank placeholder",()=>{
  expect(events(start(),result(failed),result(null))).toMatchObject([{event:"tool_result",tool_name:atlas,success:false,status:"error",output:failed}]);
});
it("preserves explicit successful empty output and legacy text flow",()=>{
  expect(events(start(),result(success))).toMatchObject([{success:true,status:"success",output:success}]);
  expect(events(start(),result("Legacy historical response"))).toMatchObject([{success:true,status:"success",output:"Legacy historical response"}]);
});
it("does not apply the canonical error guard to unrelated or unbound result records",()=>{
  const last=(...messages:SessionMessage[])=>events(...messages).at(-1);
  expect(last(start("other_tool"),result(failed,"other_tool"))).toMatchObject({success:true});
  expect(last(start(),result(failed,"other_tool"))).toMatchObject({success:true});
  expect(last(start(),result(failed,atlas,"unmatched"))).toMatchObject({success:true});
  expect(last(start(atlas,"user"),result(failed))).toMatchObject({success:true});
  expect(last(start(),{role:"user",content:"next turn"},result(failed))).toMatchObject({success:true});
  expect(last(start(),result('{"success":false,"status":"error"}'))).toMatchObject({success:true});
});
it("allows a new turn to settle the same call ID with explicit success",()=>{
  const rows=events(start(),result(failed),{role:"user",content:"next turn"},start(),result(success));
  expect(rows).toMatchObject([{success:false,status:"error",output:failed},{success:true,status:"success",output:success}]);
});
