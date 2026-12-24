/**
 * Classify reported metadata from the selected subagent run's JSON log.
 * Return only fixed markers, never the envelope, body, identifiers, or the run's outcome.
 */
export type SubagentTimelineKind =
  | "unconfirmed" | "tool-start" | "tool-progress" | "tool-result-unconfirmed"
  | "tool-result-reported-success" | "tool-result-reported-error" | "tool-result-reported-cancelled";

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function checkedEnvelope(envelope: unknown, selectedRun: unknown): Record<string, unknown> | null {
  if (!record(envelope) || !record(selectedRun) || envelope.type !== "ui.event") return null;
  for (const [outerKey, runKey] of [["run_id", "run_id"], ["agent_id", "subagent_id"], ["task_id", "task_id"]] as const) {
    const id = selectedRun[runKey];
    if (typeof id !== "string" || !id.trim() || envelope[outerKey] !== id) return null;
  }

  const inner = envelope.event;
  return record(inner) ? inner : null;
}

function toolKind(inner: Record<string, unknown> | null): SubagentTimelineKind {
  if (!inner || inner.event !== inner.type || (inner.kind !== undefined && inner.kind !== inner.type)) return "unconfirmed";
  switch (inner.type) {
    case "tool_start": return "tool-start";
    case "tool_progress": return "tool-progress";
    case "tool_result":
      if (inner.success === true && inner.status === "success") return "tool-result-reported-success";
      if (inner.success === false && inner.status === "error") return "tool-result-reported-error";
      if (inner.success === false && inner.status === "cancelled") return "tool-result-reported-cancelled";
      return "tool-result-unconfirmed";
    default: return "unconfirmed";
  }
}

export function subagentTimelineKind(envelope: unknown, selectedRun: unknown): SubagentTimelineKind {
  return toolKind(checkedEnvelope(envelope, selectedRun));
}

// Recognized non-tool receipts continue through the existing renderer unchanged.
// No unknown discriminator is used as a translation key, row label, or new data.
const nonToolEvents = new Set<unknown>([
  "activity", "model_request", "model_response", "skills_loaded", "permission_review",
  "context_compaction", "context_handoff", "command_blocked", "view_ready",
]);

// Flat messages emitted by the existing host keep their old presentation, not a new tool label.
const flatTypes = new Set<unknown>([
  "run.started", "run.control", "run.finished", "assistant.delta", "reasoning.delta",
  "model.usage", "model.retry", "model.compatibility_retry", "token.statistics.warning",
  "context.request_usage", "context.retrieved", "context.usage", "context.compaction.started",
  "context.compaction.finished", "context.compaction.deferred", "mcp.status", "mcp.client_request",
  "mcp.sampling", "mcp.progress", "memory.context", "approval.request", "extension.progress",
  "plugin.startup_check", "recovery.progress", "aio.decision.started", "aio.decision.finished",
  "wstyle.started", "wstyle.finished",
]);
const legacyRunStatus = new Set<unknown>([
  "working", "queued", "running", "cancelling", "completed", "failed", "cancelled", "success", "error",
]);

export function subagentTimelineRowKind(envelope: unknown, selectedRun: unknown, returnedRun: unknown): SubagentTimelineKind | null {
  if (!record(envelope) || !record(selectedRun) || !record(returnedRun)) return "unconfirmed";
  const typed = Object.hasOwn(envelope, "type");
  const nested = typed && envelope.type === "ui.event";
  for (const [outerKey, key] of [["run_id", "run_id"], ["task_id", "task_id"], ["agent_id", "subagent_id"]] as const) {
    const selected = selectedRun[key];
    if (typeof selected !== "string" || !selected.trim() || returnedRun[key] !== selected) return "unconfirmed";
    // Native typed envelopes carry all three owners. The identified legacy lifecycle shape may omit run/task IDs.
    if ((typed || outerKey === "agent_id" || Object.hasOwn(envelope, outerKey)) && envelope[outerKey] !== selected) return "unconfirmed";
  }
  if (!nested) {
    if (flatTypes.has(envelope.type) && (!Object.hasOwn(envelope, "event") || envelope.event === envelope.type) &&
        (!Object.hasOwn(envelope, "kind") || envelope.kind === envelope.type)) return null;
    if (!typed && !Object.hasOwn(envelope, "event") && !Object.hasOwn(envelope, "kind") &&
        envelope.category === "SubAgent" && legacyRunStatus.has(envelope.status)) return null;
    return "unconfirmed";
  }
  const inner = envelope.event;
  if (!record(inner)) return "unconfirmed";
  if (nonToolEvents.has(inner.event) && (inner.type === undefined || inner.type === inner.event) &&
      (inner.kind === undefined || inner.kind === inner.event)) return null;
  return toolKind(inner);
}

export const subagentTimelineLabel: Record<SubagentTimelineKind, string> = {
  "unconfirmed": "事件状态未确认",
  "tool-start": "工具调用已开始",
  "tool-progress": "已收到工具进度更新",
  "tool-result-unconfirmed": "已收到工具结果，状态未确认",
  "tool-result-reported-success": "工具回执：成功",
  "tool-result-reported-error": "工具回执：失败",
  "tool-result-reported-cancelled": "工具回执：已取消",
};
