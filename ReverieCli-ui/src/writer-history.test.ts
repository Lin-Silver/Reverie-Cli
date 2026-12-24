import { expect, it } from "vitest";
import { groupTranscriptMessages } from "./session-utils";
import { formatWriterReportedResult } from "./writer-reported-result";
import type { SessionMessage } from "./types";

const errorContent = JSON.stringify({
  success: false, output: "", error: "Synthetic Writer error", data: {}, status: "error",
});
const successContent = JSON.stringify({
  success: true, output: "Original plain result", error: null, data: {}, status: "success",
});

function call(name = "serial_novel", id = "fixture-call"): SessionMessage {
  return {
    role: "assistant",
    content: null,
    tool_calls: [{ id, function: { name, arguments: "{}" } }],
  };
}

function result(content = errorContent, name = "serial_novel", id = "fixture-call"): SessionMessage {
  return { role: "tool", name, tool_call_id: id, content };
}

function status(messages: SessionMessage[]) {
  return groupTranscriptMessages(messages)
    .flatMap((row) => row.kind === "activity" ? row.events : [])
    .reverse()
    .find((event) => event.event === "tool_result");
}

it("requires one matching Writer call before reporting a saved delivery", () => {
  const start = (action = "complete"): SessionMessage => ({...call(), tool_calls: [
    {id: "fixture-call", function: {name: "serial_novel", arguments: JSON.stringify({action, novel_id: "one"})}},
  ]});
  const payload = (extra = {}) => JSON.stringify({ ...JSON.parse(successContent), data: {novel_id: "one",
    writer_receipt: {version: 1, action: "complete", chapter_commit: "unknown", draft: "unknown", delivery: "complete"}, ...extra} });
  const done = result(payload());
  const label = (...rows: SessionMessage[]) => formatWriterReportedResult(status(rows), "en-US");
  expect(label(start(), done)).toBe("Manuscript delivery verified");
  expect(label(done)).toBeNull();
  expect(label(start("audit"), done)).toBeNull();
  expect(label(start(), {role: "user", content: "new turn"}, done)).toBeNull();
  expect(label(start(), result(payload(), "other_tool"))).toBeNull();
  expect(label(start(), done, done)).toBeNull();
  for (const extra of [{novel_id: "two"}, {status: "writing"}, {completion_ready: false}, {blocking_issues: ["incomplete"]}]) {
    expect(label(start(), result(payload(extra)))).toBeNull();
  }
});

it("keeps an owned canonical Writer error failed without changing its stored content", () => {
  expect(status([call(), result()])).toMatchObject({
    success: false, status: "error", output: errorContent,
  });
});

it("leaves Writer successes and unverified shapes on the existing path", () => {
  expect(status([call(), result(successContent)])).toMatchObject({
    success: true, status: "success", output: successContent,
  });
  const user: SessionMessage = { role: "user", content: "New user turn" };
  const cases = [
    [call("other_tool"), result(errorContent, "other_tool")],
    [call("other_tool"), result()],
    [call(), result(errorContent, "other_tool")],
    [call(), result(errorContent, "serial_novel", "wrong-id")],
    [call(), user, result()],
    [result()],
    [call(), result('{"success":false,"status":"error"}')],
    [call(), result(JSON.stringify({
      success: false, output: "", error: "Synthetic", data: {}, status: "pending_approval",
    }))],
    [call(), { role: "tool", name: "serial_novel", content: errorContent } as SessionMessage],
  ];
  for (const messages of cases) expect(status(messages)?.success).toBe(true);
});

it("keeps a verified Writer error and preserves a later same-call record separately", () => {
  const later = JSON.stringify({ success: true, output: "Ambiguous later result", error: null, data: {}, status: "success" });
  const history = [
    call(),
    result(),
    result(later, "different_tool"),
    { role: "user", content: "Next turn" } as SessionMessage,
    call(),
    result(successContent),
  ];
  const results = groupTranscriptMessages(history)
    .flatMap((row) => row.kind === "activity" ? row.events : [])
    .filter((event) => event.event === "tool_result");
  expect(results).toHaveLength(3);
  expect(results[0]).toMatchObject({ success: false, status: "error", output: errorContent });
  expect(results[1]).toMatchObject({ status: "warning", output: later });
  expect(results[1].success).toBeUndefined();
  expect(results[1].tool_call_id).toBeUndefined();
  expect(results[2]).toMatchObject({ success: true, status: "success", output: successContent });
});
