import assert from "node:assert/strict";
import { it } from "vitest";
import { groupTranscriptMessages, resolveToolResultNames, toolCallRecords } from "./session-utils";
import type { SessionMessage } from "./types";

const saved = (tool_calls: unknown, content = "Saved answer"): SessionMessage =>
  ({ role: "assistant", content, tool_calls }) as SessionMessage;
const confirmed = { id: "fixture-call", function: { name: "read_file", arguments: { mode: "synthetic" } } };

it("retains an ordinary answer when the legacy call slot is not a list", () => {
  for (const malformed of [false, 7, "legacy", JSON.parse('{"length":1,"toString":null}')]) {
    const input = saved(malformed);
    assert.deepEqual(toolCallRecords(input), []);
    assert.equal(resolveToolResultNames([input])[0], input);
    const rows = groupTranscriptMessages([input]);
    assert.equal(rows.length, 1);
    assert.equal(rows[0].kind === "message" && rows[0].message.content, "Saved answer");
    assert.equal(input.tool_calls, malformed);
  }
});

it("drops unreadable entries without losing a valid call or its output", () => {
  const calls = [null, 5, [], { function: [] }, { id: "uncertain", function: { name: 7 } }, confirmed];
  const input = saved(calls);
  const result: SessionMessage = { role: "tool", content: "Exact synthetic output", tool_call_id: confirmed.id };
  const named = resolveToolResultNames([input, result]);
  assert.equal(named[1].name, confirmed.function.name);
  const rows = groupTranscriptMessages(named);
  assert.equal(rows.length, 2);
  assert.deepEqual(rows[1].kind === "activity" && rows[1].events.map(x => ({name:x.tool_name, result:x.output})),
    [{name:"read_file",result:"Exact synthetic output"}]);
  assert.equal(input.tool_calls, calls);
});

it("does not coerce unrepresented call identities or invent display actions", () => {
  const input = saved([{ id: JSON.parse('{"toString":null}'), function: { name:"other" } },
    { id:1, function: { name:"other" } }, { id:"fixture", function: { name:{toString:null} } }]);
  assert.equal(resolveToolResultNames([input])[0], input);
  assert.deepEqual(toolCallRecords(input), []);
  assert.deepEqual(groupTranscriptMessages([input]).map(row=>row.kind), ["message"]);
});

it("never turns an unrelated genuine error into success after a malformed call", () => {
  const input = saved([{ id:"bad", function:{name:7} }]);
  const result: SessionMessage = { role:"tool", tool_call_id:"bad", name:"read_file", content:"Error: synthetic failure" };
  const rows=groupTranscriptMessages(resolveToolResultNames([input,result]));
  assert.equal(rows.length,2);
  assert.deepEqual(rows[1].kind === "activity" && rows[1].events.map(x=>[x.status,x.success,x.output]),
    [["error",false,"Error: synthetic failure"]]);
});

it("does not infer a pure-thinking turn from a partially unreadable list", () => {
  const input=saved([null,{id:"think",function:{name:"deep_think",arguments:"{}"}}],"Keep the established answer");
  const rows=groupTranscriptMessages([input]);
  assert.equal(rows[0].kind === "message" && rows[0].message.content,"Keep the established answer");
});

it("still keeps recognized pure-thinking text separate from the final answer", () => {
  const input={...saved([{id:"think",function:{name:"deep_think",arguments:"{}"}}],"Provisional text"),
    reasoning_content:"Synthetic saved reasoning"};
  const [row]=groupTranscriptMessages([input]);
  assert.equal(row.kind === "message" && row.message.content,null);
  assert.equal(row.kind === "message" && row.message.reasoning_content,"Synthetic saved reasoning");
});

it("keeps valid decoded arguments without changing the input", () => {
  const input=saved([confirmed]);
  assert.deepEqual(toolCallRecords(input),[{name:"read_file",arguments:'{\n  "mode": "synthetic"\n}'}]);
  assert.deepEqual(input.tool_calls,[confirmed]);
});

it("does not create a tool event for an ordinary text-only turn", () => {
  const input:SessionMessage={role:"assistant",content:"Plain text",tool_calls:[]};
  const rows=groupTranscriptMessages([input]);
  assert.deepEqual(rows,[{kind:"message",index:0,message:input}]);
  assert.equal(rows[0].kind==="message" && rows[0].message,input);
});
