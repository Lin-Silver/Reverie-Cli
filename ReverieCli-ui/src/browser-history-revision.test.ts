
import {expect,it,vi} from "vitest";
import {groupTranscriptMessages,refreshSessionWindow} from "./session-utils";
import type {SessionMessage,SessionState} from "./types";

const id="synthetic-p18";
const callId="synthetic-ordinary-download";
const approvalId="synthetic-choice";
const provisional={success:false,output:"",error:"Awaiting human approval.",status:"pending_approval",
  data:{delivery:"not_started",approval_id:approvalId,approval_event:"synthetic-run:tool:0:0"}};
const delivering={...provisional,error:null,status:"approval_delivering",data:{...provisional.data,delivery:"unknown"}};
const interrupted={success:false,output:"",error:"Human approval expired when the run was interrupted.",status:"cancelled",
  data:{delivery:"not_started",approval_id:approvalId}};
const call:SessionMessage={role:"assistant",content:"",tool_calls:[{
  id:callId,type:"function",function:{name:"browser",arguments:JSON.stringify({action:"download",path:"reports/fixture.txt"})},
}]};
const row=(value:object):SessionMessage=>({role:"tool",name:"browser",tool_call_id:callId,content:JSON.stringify(value)});
const first:SessionMessage[]=[{role:"user",content:"Prepare a local report."},call];
const tail:SessionMessage[]=[{role:"assistant",content:"Independent text in this turn."},{role:"assistant",content:"One more history row."}];
const snapshot=(messages:SessionMessage[],before:number|null,revision:SessionState["revision"],total=5):SessionState=>({
  id,name:"Synthetic P18 history",created_at:"",updated_at:"",metadata:{},before,revision,total,messages,
});
function wire(messages:SessionMessage[]) {
  const activity=groupTranscriptMessages(messages,id).flatMap(item=>item.kind==="activity"?item.events:[]);
  expect(activity).toHaveLength(1);
  const tool=activity.find(event=>event.tool_call_id===callId);
  return JSON.parse(String(tool?.output??"null"));
}

it("preserves a freshly read terminal result on cold read or when the new pages already cover the mutable row",async()=>{
  const callback=vi.fn();
  const known=snapshot([...first,row(provisional),...tail],null,10);
  const next=snapshot([...first,row(interrupted),...tail],null,11);
  expect(wire((await refreshSessionWindow(undefined,next,callback)).messages)).toEqual(interrupted);
  expect(wire((await refreshSessionWindow(known,next,callback)).messages)).toEqual(interrupted);
  expect(callback).not.toHaveBeenCalled();
});

it("keeps the expanded, same-revision prefix and scroll offsets without another lookup",async()=>{
  const callback=vi.fn();
  const oldRow=row(provisional);
  const prior=snapshot([...first,oldRow,...tail],null,10);
  const result=await refreshSessionWindow(prior,snapshot(tail,3,10),callback);
  expect(result.before).toBeNull();
  expect(result.messages[2]).toBe(oldRow);
  expect(wire(result.messages)).toEqual(provisional);
  expect(callback).not.toHaveBeenCalled();
});

it.each([
  [provisional,10,11],
  [delivering,10,11],
  [provisional,undefined,undefined],
] as const)("holds an unverified older browser row without implicitly loading it or claiming complete history (%j)",async(state,priorRevision,currentRevision)=>{
  const previous=snapshot([...first,row(state),...tail],null,priorRevision);
  const fresh=snapshot(tail,3,currentRevision);
  const existingEarlierRead=vi.fn(async()=>snapshot([...first,row(interrupted)],null,currentRevision));
  const held=await refreshSessionWindow(previous,fresh,existingEarlierRead);
  expect(held).toBe(fresh);
  expect(held.before).toBe(3);
  expect(held.messages).toBe(tail);
  expect(held.messages.some(message=>message.role==="tool")).toBe(false);
  expect(existingEarlierRead).not.toHaveBeenCalled();
});

it("keeps the explicit older-history read possible after holding the stale prefix",async()=>{
  const previous=snapshot([...first,row(provisional),...tail],null,10);
  const fresh=snapshot(tail,3,11);
  const held=await refreshSessionWindow(previous,fresh);
  expect(held.before).toBe(3);
  // The UI's existing manual load-earlier path joins confirmed contiguous
  // history. There is no reading or operation callback from the hold itself.
  const earlier=snapshot([...first,row(interrupted)],null,11);
  expect(earlier.id).toBe(held.id);
  expect(earlier.revision).toBe(held.revision);
  expect(wire([...earlier.messages,...held.messages])).toEqual(interrupted);
});

it("holds rather than borrowing pages automatically across a gap with an outdated provisional prefix",async()=>{
  const prior=snapshot([...first,row(provisional),...tail],null,10);
  const after=snapshot([{role:"assistant",content:"New tail."}],6,11,7);
  const automatic=vi.fn(async()=>{throw new Error("No additional history request is allowed while holding");});
  expect(await refreshSessionWindow(prior,after,automatic)).toBe(after);
  expect(automatic).not.toHaveBeenCalled();
});

it("never mixes data from a different session",async()=>{
  const other={...snapshot(tail,3,11),id:"another-synthetic-session"};
  const read=vi.fn();
  expect(await refreshSessionWindow(snapshot([...first,row(provisional),...tail],null,10),other,read)).toBe(other);
  expect(read).not.toHaveBeenCalled();
});

it.each([
  {revision:10},
  {id:"another-synthetic-session"},
  {before:6},
])("keeps the existing revision, owner and monotone cursor gates for already-required gaps (%j)",async(patch)=>{
  const previous=snapshot([{role:"user",content:"Stable history"}],null,10,1);
  const incoming=snapshot([{role:"assistant",content:"Tail"}],6,11,7);
  const existingRead=vi.fn(async()=>({...snapshot([{role:"assistant",content:"Older chunk"}],5,11,7),...patch}));
  await expect(refreshSessionWindow(previous,incoming,existingRead)).rejects.toThrow(/Conversation changed/);
  expect(existingRead).toHaveBeenCalledExactlyOnceWith(6);
});

