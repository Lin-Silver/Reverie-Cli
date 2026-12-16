import type { LiveTurn, SessionMessage, SessionState, ViewSegment } from "./types";
import { isThinkTool, thinkToolResult } from "./thinking-tool";
import { parseRenderViewResult, parseViewEvent, toViewSegment } from "./view-events";

export interface ToolCallRecord {
  name: string;
  arguments: string;
}

function textFragments(value: unknown): string {
  if (typeof value === "string") return value;
  if (Array.isArray(value)) return value.map(textFragments).filter(Boolean).join("\n");
  if (!value || typeof value !== "object") return "";
  const record = value as Record<string, unknown>;
  return textFragments(record.text ?? record.content ?? record.value);
}

export function messageReasoningText(message: SessionMessage): string {
  return [
    message.reasoning_content,
    message.thinking,
    message.reasoning,
    message.analysis,
  ].map(textFragments).find((value) => value.trim()) ?? "";
}

export function visibleSessionMessages(messages: SessionMessage[]): SessionMessage[] {
  return messages.filter((message) => message.role !== "system");
}

export function reuseSessionMessages(previous: SessionMessage[], incoming: SessionMessage[]): SessionMessage[] {
  // A prompt may insert or replace hidden workspace-memory messages. Align
  // visible history independently so that this does not invalidate every
  // memoized row. Incoming system messages and any changed fields stay fresh.
  const visible = visibleSessionMessages(previous);
  let index = 0;
  return incoming.map(message => {
    if (message.role === "system") return message;
    const saved = visible[index++];
    return saved && JSON.stringify(saved) === JSON.stringify(message) ? saved : message;
  });
}

export async function refreshSessionWindow(previous: SessionState | undefined, incoming: SessionState, readEarlier?: (before: number) => Promise<SessionState>): Promise<SessionState> {
  // Refresh the tail without collapsing the history the user already opened.
  // Long turns can span several pages; fetch those new rows before merging.
  if (!previous || previous.id !== incoming.id) return incoming;
  if (previous.total === undefined || incoming.total === undefined || incoming.total < previous.total) {
    return {...incoming,messages:reuseSessionMessages(previous.messages,incoming.messages)};
  }
  let start = incoming.before ?? 0;
  let messages = incoming.messages;
  while (start > previous.total) {
    if (!readEarlier) throw new Error('New history requires an earlier page.');
    const page = await readEarlier(start);
    const next = page.before ?? 0;
    if (page.id !== incoming.id || page.revision !== incoming.revision || next >= start) throw new Error('Conversation changed while refreshing history; reload it.');
    messages = [...page.messages,...messages];
    start = next;
  }
  const oldStart = previous.before ?? 0;
  const prefix = previous.messages.slice(0,Math.max(0,start-oldStart));
  const overlap = previous.messages.slice(Math.max(0,start-oldStart));
  return {...incoming,before:Math.min(start,oldStart) || null,messages:[...prefix,...reuseSessionMessages(overlap,messages)]};
}

export function inlineStaticTurnMessages(turn: LiveTurn | null): SessionMessage[] | null {
  if (!turn || turn.error || turn.stopped || turn.resumed || turn.attachments?.length || !turn.userText) return null;
  const modelActivity = (event: Record<string, unknown>) =>
    ["model_request", "model_response"].includes(String(event.event ?? event.type)) && !event.tool_name;
  if (!turn.events.every(modelActivity)) return null;
  let answers = 0, reasonings = 0;
  for (const segment of turn.segments ?? []) {
    if (segment.kind === "view") return null;
    if (segment.kind === "activity" && (answers || reasonings || !segment.events.every(modelActivity))) return null;
    if (segment.kind === "reasoning" && (answers || ++reasonings > 1)) return null;
    if (segment.kind === "assistant" && ++answers > 1) return null;
    if (segment.kind === "assistant" && segment.text !== turn.assistantText) return null;
    if (segment.kind === "reasoning" && segment.text !== turn.reasoningText) return null;
  }
  // A simple text/reasoning turn can use its eventual history slots from the
  // first delta. Tools, views, errors and interleaved turns retain LiveMessage.
  return [
    { role: "user", content: turn.userText },
    { role: "assistant", content: turn.assistantText, reasoning_content: turn.reasoningText },
  ];
}

export type TranscriptRow =
  | { kind: "message"; index: number; message: SessionMessage }
  | { kind: "activity"; index: number; events: Array<Record<string, unknown>> }
  | { kind: "view"; index: number; view: ViewSegment };

// render_view and its aliases (see tools/render_view.py) announce an interactive
// view rather than an ordinary tool result.
const RENDER_VIEW_NAMES = new Set(["render_view", "show_view", "interactive_view"]);
const isRenderViewName = (name: string | undefined): boolean => RENDER_VIEW_NAMES.has((name ?? "").trim());

export function groupTranscriptMessages(messages: SessionMessage[], sessionId = ""): TranscriptRow[] {
  const rows: TranscriptRow[] = [];
  const calls = new Map<string, Record<string, unknown>>();
  const renderViewCalls = new Set<string>();
  const viewRowByViewId = new Map<string, number>();
  const appendEvent = (event: Record<string, unknown>, index: number) => {
    const last = rows.at(-1);
    if (last?.kind === "activity") last.events.push(event);
    else rows.push({ kind: "activity", index, events: [event] });
  };
  // A view handle survives a reload only as the render_view result text; dedupe by
  // viewId so the follow-up revisions (which reuse the id) collapse to one row at
  // the highest revision, matching the live stream's in-place replacement.
  const placeView = (index: number, view: ViewSegment) => {
    const existing = viewRowByViewId.get(view.viewId);
    if (existing !== undefined) {
      const current = rows[existing];
      if (current.kind === "view" && view.revision >= current.view.revision) {
        rows[existing] = { kind: "view", index: current.index, view };
      }
      return;
    }
    viewRowByViewId.set(view.viewId, rows.length);
    rows.push({ kind: "view", index, view });
  };
  for (const [index, message] of messages.entries()) {
    if (message.role === "user") calls.clear();
    if (message.role === "tool") {
      const callId = message.tool_call_id ?? "";
      const mcpResult = String(calls.get(callId)?.tool_name ?? message.name ?? "").startsWith("mcp_");
      if (mcpResult && typeof message.content === "string") {
        try {
          const result = JSON.parse(message.content);
          const view = result?.success === true && result.data?.view;
          const parsed = view && parseViewEvent({ ...view, event: "view_ready" });
          if (parsed?.kind === "view_ready" && parsed.sessionId === sessionId) {
            placeView(index, toViewSegment(parsed));
            continue;
          }
        } catch { /* Legacy MCP results are plain text. */ }
      }
      const mcpViewResult = mcpResult && parseRenderViewResult(message.content);
      if (renderViewCalls.has(callId) || mcpViewResult) {
        const parsed = parseRenderViewResult(message.content);
        if (parsed) {
          placeView(index, {
            sessionId,
            viewId: parsed.viewId,
            revision: parsed.revision,
            title: parsed.title ?? "",
            summary: parsed.summary ?? "",
            status: "ready",
          });
          continue;
        }
        // render_view FAILED (no handle in the text): fall through so the failure
        // stays a visible activity row and nothing fabricates a view.
      }
      const event: Record<string, unknown> = calls.get(callId) ?? {
        tool_name: message.name || (renderViewCalls.has(callId) ? "render_view" : "tool"), tool_call_id: message.tool_call_id,
      };
      if (!calls.has(callId)) {
        appendEvent(event, index);
        if (callId) calls.set(callId, event);
      }
      const native = thinkToolResult(message.content);
      const thinking = isThinkTool(event.tool_name) || !message.name && event.tool_name === "tool" && !!native?.arguments;
      if (thinking && native?.arguments) {
        if (!isThinkTool(event.tool_name)) event.tool_name = "deep_think";
        if (event.arguments === undefined) event.arguments = native.arguments;
      }
      const success = thinking && native ? native.success : !/^\s*(error|\[error|failed|exception)/i.test(textFragments(message.content));
      Object.assign(event, { event: "tool_result", output: message.content, success, status: success ? "success" : "error", detail: "", ...(thinking && native ? { error: native.error } : {}) });
      continue;
    }
    const pureThinkingCall = message.role === "assistant" && !!message.tool_calls?.length
      && message.tool_calls.every((call) => isThinkTool(call.function?.name));
    if (pureThinkingCall && messageReasoningText(message)) {
      rows.push({ kind: "message", index, message: { ...message, content: null, tool_calls: [] } });
    } else if (!pureThinkingCall && (message.role !== "assistant" || textFragments(message.content) || messageReasoningText(message))) {
      rows.push({ kind: "message", index, message: message.tool_calls?.length ? { ...message, tool_calls: [] } : message });
    }
    for (const call of message.tool_calls ?? []) {
      const name = call.function?.name ?? "tool";
      // A view call renders as its own `view` row at result time, never as a
      // generic tool_start activity card.
      if (call.id && isRenderViewName(name)) {
        renderViewCalls.add(call.id);
        continue;
      }
      if (call.id && isThinkTool(name) && isThinkTool(calls.get(call.id)?.tool_name)) continue;
      const event = {
        event: "tool_start", tool_name: name, message: name,
        tool_call_id: call.id, status: "warning", detail: "No saved result. This operation may have been interrupted.",
        arguments: name.toLowerCase().startsWith("rats_") ? undefined : call.function?.arguments,
      };
      if (call.id) calls.set(call.id, event);
      appendEvent(event, index);
    }
  }
  return rows;
}

export function resolveToolResultNames(messages: SessionMessage[]): SessionMessage[] {
  const toolNames = new Map<string, string>();
  return messages.map((message) => {
    for (const call of message.tool_calls ?? []) {
      const id = String(call.id ?? "").trim();
      const name = String(call.function?.name ?? "").trim();
      if (id && name) toolNames.set(id, name);
    }
    if (message.role !== "tool" || message.name || !message.tool_call_id) return message;
    const name = toolNames.get(message.tool_call_id);
    return name ? { ...message, name } : message;
  });
}

export function sessionIsEmpty(session: SessionState | null): boolean {
  return !session || visibleSessionMessages(session.messages ?? []).length === 0;
}

export function previousTurnBoundary(messages: SessionMessage[]): number | null {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    if (messages[index]?.role === "user") return index;
  }
  return null;
}

export function toolCallNames(message: SessionMessage): string[] {
  return toolCallRecords(message).map((call) => call.name);
}

export function toolCallRecords(message: SessionMessage): ToolCallRecord[] {
  return (message.tool_calls ?? []).flatMap((call) => {
    const name = call.function?.name?.trim() ?? "";
    if (!name) return [];
    const isRatsTool = name.toLowerCase().startsWith("rats_");
    const rawArguments = call.function?.arguments;
    let argumentsText = "";
    if (!isRatsTool) {
      argumentsText = typeof rawArguments === "string"
        ? rawArguments
        : rawArguments
          ? JSON.stringify(rawArguments, null, 2)
          : "";
    }
    return [{ name, arguments: argumentsText }];
  });
}
