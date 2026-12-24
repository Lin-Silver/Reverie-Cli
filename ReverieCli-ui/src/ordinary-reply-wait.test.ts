import { describe, expect, it } from "vitest";
import { newComposerWaitReceipt, showComposerReplyWait } from "./ordinary-reply-wait";
import type { LiveTurn } from "./types";

const turn = (add: Partial<LiveTurn> = {}): LiveTurn => ({
  ...newComposerWaitReceipt("X", "S"), userText:"question", assistantText:"", reasoningText:"",
  error:"", events:[], segments:[], ...add,
});
const runtime = (live: LiveTurn | null) => ({running:true, operation:"prompt", live, approval:null});
describe("passive display while a local ordinary text request is pending", () => {
  it("accepts only the same live receipt and exact project/session", () => {
    const shown=turn(), rt=runtime({...shown});
    expect(showComposerReplyWait(rt,shown,"X","S")).toBe(true);
    expect(showComposerReplyWait(rt,turn(),"X","S")).toBe(false);
    expect(showComposerReplyWait(rt,shown,"x","S")).toBe(false);
    expect(showComposerReplyWait(rt,shown,"X","T")).toBe(false);
    expect(showComposerReplyWait(rt,JSON.parse(JSON.stringify(shown)),"X","S")).toBe(false);
  });
  it("retains waiting across model-request activity and until the first visible delta, without altering text", () => {
    const event={event:"model_request"};
    const shown=turn({events:[event],segments:[{kind:"activity",events:[event]}]});
    const rt=runtime({...shown,assistantText:"first"});
    expect(showComposerReplyWait(rt,shown,"X","S")).toBe(true);
    expect(showComposerReplyWait(rt,{...shown,assistantText:"first"},"X","S")).toBe(false);
    expect(showComposerReplyWait(rt,{...shown,reasoningText:"first"},"X","S")).toBe(false);
  });
  it("never treats stored rows, completion/hydration, stop, compaction, host work, approval, or questions as waiting", () => {
    const shown=turn(), rt=runtime(shown);
    const states=[undefined, runtime(null), {...rt,running:false}, {...rt,stopRequested:true},
      {...rt,hostOwned:true}, {...rt,operation:"compaction"}, {...rt,approval:{}}, {...rt,question:{}},
      {...rt,live:{...shown,stopped:true}}, {...rt,live:{...shown,error:"failed"}}];
    for (const state of states) expect(showComposerReplyWait(state,shown,"X","S")).toBe(false);
  });
  it("excludes non-text, structured, resumed, failed and stopped display snapshots", () => {
    const shown=turn(), rt=runtime(shown);
    const patches: Partial<LiveTurn>[]=[{resumed:true},{stopped:true},{error:"failed"},{userText:""},
      {attachments:[{name:"fixture",relativePath:"fixture",size:1}]},{events:[{event:"model_response"}]},
      {events:[{event:"tool_start"}]}, {segments:[{kind:"reasoning",text:""}]}];
    for(const patch of patches) expect(showComposerReplyWait(rt,{...shown,...patch},"X","S")).toBe(false);
  });
});
