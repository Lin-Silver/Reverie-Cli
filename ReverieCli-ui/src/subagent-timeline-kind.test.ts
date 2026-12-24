import { describe, expect, it } from "vitest";
import { subagentTimelineRowKind } from "./subagent-timeline-kind";

const selected = Object.freeze({ run_id: "run-a", task_id: "task-a", subagent_id: "agent-a" });
const header = { ...selected };
const outer = { type: "ui.event", run_id: "run-a", task_id: "task-a", agent_id: "agent-a" };
const result = (success: unknown, status: unknown) => ({
  ...outer, event: { type: "tool_result", event: "tool_result", success, status },
});

describe("passive subagent timeline receipt types", () => {
  it.each([
    [true, "success", "tool-result-reported-success"], [false, "error", "tool-result-reported-error"],
    [false, "cancelled", "tool-result-reported-cancelled"], [true, "error", "tool-result-unconfirmed"],
    [false, undefined, "tool-result-unconfirmed"], ["false", "error", "tool-result-unconfirmed"],
  ] as const)("requires a matching result tuple (%s, %s)", (success, status, expected) => {
    expect(subagentTimelineRowKind(result(success, status), selected, header)).toBe(expected);
  });

  it.each(["run_id", "task_id", "subagent_id"] as const)("checks the independent selection and log header: %s", key => {
    expect(subagentTimelineRowKind(result(true, "success"), selected, { ...header, [key]: "other" })).toBe("unconfirmed");
    expect(subagentTimelineRowKind(result(true, "success"), { ...selected, [key]: "other" }, header)).toBe("unconfirmed");
    const eventKey = key === "subagent_id" ? "agent_id" : key;
    expect(subagentTimelineRowKind({ ...result(true, "success"), [eventKey]: "other" }, selected, header)).toBe("unconfirmed");
  });

  it("keeps the legacy flat row and an owned non-tool event separate from malformed tool receipts", () => {
    expect(subagentTimelineRowKind({ category: "SubAgent", status: "completed", agent_id: selected.subagent_id }, selected, header)).toBeNull();
    expect(subagentTimelineRowKind({ ...outer, event: { event: "view_ready" } }, selected, header)).toBeNull();
    expect(subagentTimelineRowKind({ ...outer, event: { event: "tool_result", type: "view_ready" } }, selected, header)).toBe("unconfirmed");
  });

  it.each([null, [], 1, false, "", {}, { type: "run.invalid" }])("keeps malformed timeline rows away from the legacy renderer (%o)", value => {
    expect(subagentTimelineRowKind(value, selected, header)).toBe("unconfirmed");
  });

  it("retains a recognizable old lifecycle row only if every reported owner agrees", () => {
    const old = { category: "SubAgent", agent_id: selected.subagent_id, status: "success" };
    expect(subagentTimelineRowKind(old, selected, header)).toBeNull();
    expect(subagentTimelineRowKind({ ...old, run_id: "foreign" }, selected, header)).toBe("unconfirmed");
    expect(subagentTimelineRowKind(old, selected, { ...header, task_id: "stale" })).toBe("unconfirmed");
  });

  it("does not send a contradictory or unowned typed flat event to the old renderer", () => {
    const typed = { ...outer, type: "run.started" };
    expect(subagentTimelineRowKind(typed, selected, header)).toBeNull();
    for (const field of ["event", "kind"]) {
      expect(subagentTimelineRowKind({ ...typed, [field]: "TOOL_RESULT" }, selected, header)).toBe("unconfirmed");
    }
    expect(subagentTimelineRowKind({ type: "run.started" }, selected, header)).toBe("unconfirmed");
    expect(subagentTimelineRowKind({ category: "SubAgent", status: "completed" }, selected, header)).toBe("unconfirmed");
  });

  it("never needs any field outside receipt metadata", () => {
    const event = {
      type: "tool_progress", event: "tool_progress",
      get arguments(): never { throw new Error("unexpected payload access"); },
      get output(): never { throw new Error("unexpected payload access"); },
    };
    expect(subagentTimelineRowKind({ ...outer, event }, selected, header)).toBe("tool-progress");
  });
});
