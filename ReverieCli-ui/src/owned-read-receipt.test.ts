import {expect,it} from "vitest";
import {groupTranscriptMessages} from "./session-utils";
import type {SessionMessage} from "./types";

const cancelled=JSON.stringify({success:false,status:"cancelled",output:"",error:"Synthetic operation was not started.",data:{delivery:"not_started"}});
const success=JSON.stringify({success:true,status:"success",output:"Synthetic saved text",error:null,data:{}});
const call=(operation="read",role:"assistant"|"user"="assistant",name="file_ops"):SessionMessage=>({
  role,content:null,tool_calls:[{id:"synthetic-owned-id",function:{name,arguments:JSON.stringify({operation,path:"synthetic.txt"})}}],
});
const result=(content=cancelled,name="file_ops",id="synthetic-owned-id"):SessionMessage=>({role:"tool",name,tool_call_id:id,content});
function activity(messages:SessionMessage[]){
  return groupTranscriptMessages(messages).flatMap(row=>row.kind==="activity"?row.events:[]).filter(event=>event.event==="tool_result").at(-1);
}
it.each(["read","list","exists","info"])("preserves the non-executed status of an owned ordinary read operation %s",operation=>{
  expect(activity([call(operation),result()])).toMatchObject({success:false,status:"cancelled",output:cancelled,tool_call_id:"synthetic-owned-id"});
});
it("does not reclassify unowned, mutating, malformed, replaced, or pending results",()=>{
  const user:SessionMessage={role:"user",content:"New synthetic turn"};
  const pending=cancelled.replace('"cancelled"','"pending_approval"');
  for(const history of [[result()],[call(),user,result()],[call("read","user"),result()],[call("mkdir"),result()],[call("read","assistant","other"),result()],[call(),result(cancelled,"other")],[call(),result(cancelled,"file_ops","wrong")],[call(),result(pending)],[call(),result(cancelled.replace('"not_started"','"unknown"'))],[call(),result(cancelled.replace('"output":""','"output":"arbitrary"'))]]){
    expect(activity(history)?.success).toBe(true);
  }
  expect(activity([call(),result(success)])).toMatchObject({success:true,status:"success",output:success});
  expect(activity([call(),result(),result(success)])).toMatchObject({success:true,status:"success",output:success});
});
