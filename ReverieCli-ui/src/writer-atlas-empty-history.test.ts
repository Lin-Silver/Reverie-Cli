import { describe, expect, it } from "vitest";
import { groupTranscriptMessages, resolveToolResultNames } from "./session-utils";
import type { SessionMessage } from "./types";

const rootNames = ["serial_novel", "atlas_delivery_orchestrator"];
const id = "mock-local-history-result";
function start(name: string, idForCall = id, role = "assistant"): SessionMessage {
  return { role, content: null, tool_calls: [{ id: idForCall, function: { name, arguments: "{}" } }] };
}
function result(name: string | undefined, content: unknown, idForResult = id): SessionMessage {
  return { role: "tool", name, content, tool_call_id: idForResult };
}
function events(...messages: SessionMessage[]) {
  return groupTranscriptMessages(resolveToolResultNames(messages)).flatMap(row => row.kind === "activity" ? row.events : []);
}
const successEmpty = JSON.stringify({ success: true, output: "", error: null, data: {}, status: "success" });
const success = JSON.stringify({ success: true, output: "Test-only saved receipt", error: null, data: {}, status: "success" });
const failed = JSON.stringify({ success: false, output: "", error: "Test-only saved failure", data: {}, status: "error" });

describe.each(rootNames)("%s historical missing outcomes", name => {
  for (const [label, content] of [["missing", undefined], ["null", null], ["empty", ""], ["whitespace", " \n\t "], ["empty list", []]] as const) {
    it("keeps the no-receipt warning for an owned " + label + " payload", () => {
      expect(events(start(name), result(undefined, content))).toMatchObject([{
        event: "tool_start", tool_name: name, status: "warning", detail: "No saved result. This operation may have been interrupted.",
      }]);
    });
  }
  it("recognizes explicit successful JSON with an intentionally empty output", () => {
    expect(events(start(name), result(name, successEmpty))).toMatchObject([{
      event: "tool_result", success: true, status: "success", output: successEmpty,
    }]);
  });
  it("keeps the later confirmed result after an empty historical placeholder", () => {
    expect(events(start(name), result(name, null), result(name, success))).toMatchObject([{
      event: "tool_result", success: true, status: "success", output: success,
    }]);
  });
  it("does not overwrite a previous confirmed result with an empty historical placeholder", () => {
    expect(events(start(name), result(name, success), result(name, []))).toMatchObject([{
      event: "tool_result", success: true, status: "success", output: success,
    }]);
  });
});
it("keeps current behavior for unrelated tools or result ID/name mismatches", () => {
  expect(events(start("other_tool"), result("other_tool", null))).toMatchObject([{event: "tool_result", success: true}]);
  expect(events(start(rootNames[0]), result("other_tool", ""))).toMatchObject([{event: "tool_result", success: true}]);
  expect(events(start(rootNames[1]), result(rootNames[1], "", "unmatched"))).toMatchObject([
    {event: "tool_start", status: "warning"}, {event: "tool_result", success: true},
  ]);
  const user = {role: "user", content:"new turn"} satisfies SessionMessage;
  expect(events(start(rootNames[1]), user, result(rootNames[1], ""))).toMatchObject([
    {event: "tool_start", status: "warning"}, {event: "tool_result", success: true},
  ]);
  expect(events(start(rootNames[1], id, "user"), result(rootNames[1], ""))).toMatchObject([{event: "tool_result", success: true}]);
});
it("preserves a confirmed Writer error already protected by the history reducer", () => {
  const output = events(start("serial_novel"), result("serial_novel", failed), result("serial_novel", null));
  expect(output[0]).toMatchObject({event: "tool_result", success: false, status: "error", output:failed});
});

