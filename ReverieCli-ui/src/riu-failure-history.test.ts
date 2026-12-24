import { expect, it } from "vitest";
import { groupTranscriptMessages } from "./session-utils";
import type { SessionMessage } from "./types";

const failure = JSON.stringify({ success: false, status: "error", output: "", error: "Synthetic view preparation failed.", data: {} });
const call = (name = "render_view", id = "view-call"): SessionMessage => ({
  role: "assistant", content: null, tool_calls: [{ id, function: { name, arguments: "{}" } }],
});
const receipt = (name = "render_view", id = "view-call", content = failure): SessionMessage => ({
  role: "tool", name, tool_call_id: id, content,
});
function summarize(messages: SessionMessage[]) {
  const rows = groupTranscriptMessages(messages, "fixture-session");
  return { views: rows.filter((row) => row.kind === "view"), results: rows.flatMap((row) => row.kind === "activity" ? row.events : []).filter((event) => event.event === "tool_result") };
}

it("preserves the live failure status of an owned native render_view result in saved history", () => {
  const { views, results } = summarize([call(), receipt()]);
  expect(views).toHaveLength(0);
  expect(results).toEqual([expect.objectContaining({ success: false, status: "error", output: failure })]);
});

it("leaves unmatched, non-native, and generic incomplete results on the existing path", () => {
  const user: SessionMessage = { role: "user", content: "New turn" };
  for (const history of [[receipt()], [call("unrelated"), receipt()], [call(), receipt("render_view", "wrong")], [call(), user, receipt()], [{ ...call(), role: "user" }, receipt()], [call(), receipt("render_view", "view-call", '{"success":false,"status":"error"}')]]) {
    const { views, results } = summarize(history);
    expect(views).toHaveLength(0);
    expect(results[0]?.success).toBe(true);
  }
});

it("keeps the first confirmed failure and preserves a duplicate result as neutral raw history", () => {
  const duplicate = "Synthetic second receipt";
  const { views, results } = summarize([call(), receipt(), receipt("unrelated", "view-call", duplicate)]);
  expect(views).toHaveLength(0);
  expect(results).toHaveLength(2);
  expect(results[0]).toMatchObject({ success: false, status: "error", output: failure });
  expect(results[1]).toMatchObject({ status: "warning", output: duplicate });
  expect(results[1].success).toBeUndefined();
  expect(results[1].tool_call_id).toBeUndefined();
});

const ready = (revision: number, id = "view-call") => receipt(
  "render_view", id,
  `Interactive view ready: "Test chart" (view_id=fixture-chart, revision=${revision}). It is shown to the user in the Reverie view panel. Summary: Synthetic only.`,
);

it("keeps the first decisive native success, preserves same-call conflicts, and still accepts a new call revision", () => {
  const first = ready(1);
  const conflictingReady = ready(2);
  const prior = summarize([call(), first, receipt(), conflictingReady]);
  expect(prior.views).toEqual([expect.objectContaining({ view: expect.objectContaining({ revision: 1 }) })]);
  expect(prior.results).toEqual([
    expect.objectContaining({ status: "warning", output: failure }),
    expect.objectContaining({ status: "warning", output: conflictingReady.content }),
  ]);
  expect(prior.results.every((event) => event.success === undefined)).toBe(true);
  const next = summarize([call(), first, receipt(), conflictingReady, call("render_view", "new-view-call"), ready(3, "new-view-call")]);
  expect(next.views).toEqual([expect.objectContaining({ view: expect.objectContaining({ revision: 3 }) })]);
});
