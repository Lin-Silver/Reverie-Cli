import type { LiveTurn, SessionMessage, SessionState, ViewSegment } from "./types";
import { isThinkTool, thinkToolResult } from "./thinking-tool";
import { classifySavedWriterResult, savedWriterOutcome } from "./writer-reported-result";
import { BROWSER_DOWNLOAD_DESTINATION_EXISTS, classifySavedOrdinaryBrowserDownloadFailure, parseSavedBrowserFailure } from "./browser-result";
import { parseSavedWindowObservationRejection } from "./window-history-result";
import { parseRenderViewResult, parseViewEvent, toViewSegment } from "./view-events";

export interface ToolCallRecord {
  name: string;
  arguments: string;
}

type DisplayToolCall = { id?: string | null; function?: { name?: string | null; arguments?: unknown } | null };

/** Stored JSON can predate the current message DTO. Do not coerce unidentified
 * values into a tool identity or let one unreadable entry hide the transcript. */
function displayToolCalls(value: unknown): DisplayToolCall[] {
  if (!Array.isArray(value)) return [];
  return value.filter((item): item is DisplayToolCall => {
    if (!item || typeof item !== "object" || Array.isArray(item)) return false;
    const { id, function: details } = item as Record<string, unknown>;
    if (id != null && typeof id !== "string") return false;
    if (details == null) return true;
    if (typeof details !== "object" || Array.isArray(details)) return false;
    const { name } = details as Record<string, unknown>;
    return name == null || typeof name === "string";
  });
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

function hasMutableBrowserApproval(message: SessionMessage): boolean {
  if (message.role !== "tool" || message.name !== "browser" || !message.tool_call_id
    || typeof message.content !== "string" || message.content.length > 4096) return false;
  try {
    const result = JSON.parse(message.content);
    const data = result?.data;
    return result?.success === false && result.output === ""
      && typeof data?.approval_id === "string" && data.approval_id.length > 0
      && typeof data.approval_event === "string" && data.approval_event.length > 0
      && ((result.status === "pending_approval" && data.delivery === "not_started")
        || (result.status === "approval_delivering" && data.delivery === "unknown"));
  } catch {
    return false;
  }
}

export async function refreshSessionWindow(previous: SessionState | undefined, incoming: SessionState, readEarlier?: (before: number) => Promise<SessionState>): Promise<SessionState> {
  // Refresh the tail without collapsing the history the user already opened.
  // Long turns can span several pages; fetch those new rows before merging.
  if (!previous || previous.id !== incoming.id) return incoming;
  if (previous.total === undefined || incoming.total === undefined || incoming.total < previous.total) {
    return {...incoming,messages:reuseSessionMessages(previous.messages,incoming.messages)};
  }
  let start = incoming.before ?? 0;
  const oldStart = previous.before ?? 0;
  const revision = incoming.revision;
  const sameRevision = revision === previous.revision
    && (typeof revision === "string" ? revision.trim().length > 0
      : typeof revision === "number" && Number.isSafeInteger(revision) && revision >= 0);
  // The host may finalize a provisional result without changing its message position.
  // Use the exact new tail (including its before cursor) until older history is explicitly read.
  // The existing gap callback below is not an idle guarantee, so holding must not call it.
  if (!sameRevision && previous.messages.slice(0,Math.max(0,start-oldStart)).some(hasMutableBrowserApproval)) {
    return incoming;
  }
  let messages = incoming.messages;
  while (start > previous.total) {
    if (!readEarlier) throw new Error('New history requires an earlier page.');
    const page = await readEarlier(start);
    const next = page.before ?? 0;
    // Raw replies cover [next, start), including messages the renderer later hides.
    // An older reply may omit total, but its cursor and rows must still agree.
    if (page.id !== incoming.id || page.revision !== incoming.revision
      || (page.total != null && page.total !== incoming.total)
      || !Number.isSafeInteger(next) || next < 0 || next >= start
      || !Array.isArray(page.messages) || page.messages.length !== start - next) {
      throw new Error('Conversation changed while refreshing history; reload it.');
    }
    messages = [...page.messages,...messages];
    start = next;
  }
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

function isSavedToolError(content: unknown): boolean {
  if (typeof content !== "string" || content.length > 8192) return false;
  try {
    const value: unknown = JSON.parse(content);
    if (!value || typeof value !== "object" || Array.isArray(value)) return false;
    const result = value as Record<string, unknown>;
    return result.success === false && result.status === "error" && result.output === ""
      && typeof result.error === "string" && Object.hasOwn(result, "data");
  } catch {
    return false;
  }
}

function savedJsonObject(content: unknown, limit: number): Record<string, unknown> | null {
  if (typeof content !== "string" || content.length > limit) return null;
  try {
    const value: unknown = JSON.parse(content);
    return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
  } catch {
    return null;
  }
}

function isSavedReadCancellation(content: unknown): boolean {
  const result = savedJsonObject(content, 8192);
  const data = result?.data;
  return result?.success === false && result.status === "cancelled" && result.output === ""
    && typeof result.error === "string" && data !== null && typeof data === "object" && !Array.isArray(data)
    && (data as Record<string, unknown>).delivery === "not_started";
}

export function groupTranscriptMessages(messages: SessionMessage[], sessionId = ""): TranscriptRow[] {
  const rows: TranscriptRow[] = [];
  const calls = new Map<string, Record<string, unknown>>();
  const modeFailureEvents = new WeakSet<Record<string, unknown>>();
  const ownedWriterAtlasCalls = new WeakSet<Record<string, unknown>>();
  const ownedReadCalls = new WeakSet<Record<string, unknown>>();
  const renderViewCalls = new Set<string>();
  const ownedNativeRenderCalls = new Set<string>();
  const settledNativeRenderCalls = new Set<string>();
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
    if (message.role === "user") {
      calls.clear();
      ownedNativeRenderCalls.clear();
      settledNativeRenderCalls.clear();
    }
    if (message.role === "tool") {
      const callId = message.tool_call_id ?? "";
      const isOwnedNativeRender = message.name === "render_view" && ownedNativeRenderCalls.has(callId);
      if (settledNativeRenderCalls.has(callId)) {
        appendEvent({
          event: "tool_result", tool_name: "render_view", status: "warning",
          activity_id: `render-view-extra-result-${index}`, output: message.content,
        }, index);
        continue;
      }
      if (isOwnedNativeRender && isSavedToolError(message.content)) {
        settledNativeRenderCalls.add(callId);
        appendEvent({
          event: "tool_result", tool_name: "render_view", tool_call_id: callId,
          success: false, status: "error", output: message.content,
        }, index);
        continue;
      }
      const matchedCall = calls.get(callId);
      if (matchedCall && ownedWriterAtlasCalls.has(matchedCall) && matchedCall.tool_name === message.name
        && (message.content == null || (typeof message.content === "string" && !message.content.trim())
          || (Array.isArray(message.content) && message.content.length === 0))) {
        // A retained placeholder neither settles an unanswered call nor replaces an earlier receipt.
        continue;
      }
      if (matchedCall && modeFailureEvents.has(matchedCall)) {
        // Keep the authoritative row, but retain the additional raw record in
        // the same activity group without claiming it settled the mode tool call.
        appendEvent({
          event: "tool_result", tool_name: matchedCall.tool_name, status: "warning",
          activity_id: `${matchedCall.tool_name === "serial_novel" ? "writer" : "atlas"}-extra-result-${index}`,
          output: message.content,
        }, index);
        continue;
      }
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
          if (isOwnedNativeRender) settledNativeRenderCalls.add(callId);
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
      const ownedWriter = typeof callId === "string" && !!callId.trim() && message.name === "serial_novel" && matchedCall?.tool_name === message.name
        && matchedCall.event === "tool_start" && ownedWriterAtlasCalls.has(matchedCall);
      const writer = ownedWriter ? classifySavedWriterResult(matchedCall.arguments, message.content) : null;
      const modeError = writer?.failed || (!!callId && !!matchedCall && matchedCall.tool_name === message.name
        && message.name === "atlas_delivery_orchestrator" && ownedWriterAtlasCalls.has(matchedCall)
        && matchedCall.event === "tool_start" && isSavedToolError(message.content));
      const event: Record<string, unknown> = matchedCall ?? {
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
      const browser = parseSavedBrowserFailure(event.tool_name, message.content,
        message.name === "browser" ? event.arguments : undefined);
      const windowRejection = parseSavedWindowObservationRejection(event.tool_name, message.content);
      const failedDownload = !browser && message.name === "browser"
        && classifySavedOrdinaryBrowserDownloadFailure(event.tool_name, event.arguments, message.content);
      // A second or mismatched result cannot inherit the first result's ownership.
      if (savedWriterOutcome in event) delete event[savedWriterOutcome];
      if (writer?.outcome) Object.assign(event, { [savedWriterOutcome]: writer.outcome });
      if (modeError) modeFailureEvents.add(event);
      const readCancelled = message.name === "file_ops" && matchedCall?.event === "tool_start"
        && ownedReadCalls.has(matchedCall) && isSavedReadCancellation(message.content);
      const success = browser || windowRejection || failedDownload || modeError || readCancelled ? false : thinking && native ? native.success : !/^\s*(error|\[error|failed|exception)/i.test(textFragments(message.content));
      Object.assign(event, {
        event: "tool_result", output: message.content, success, status: readCancelled ? "cancelled" : success ? "success" : "error", detail: "",
        ...(browser ? { error: browser.error, data: browser.data } : failedDownload === "destination_exists" && matchedCall?.event === "tool_start" ? { error: BROWSER_DOWNLOAD_DESTINATION_EXISTS } : windowRejection ? { error: windowRejection } : thinking && native ? { error: native.error } : {}),
      });
      continue;
    }
    const toolCalls = displayToolCalls(message.tool_calls);
    const pureThinkingCall = message.role === "assistant" && toolCalls.length > 0
      && toolCalls.length === message.tool_calls?.length
      && toolCalls.every((call) => isThinkTool(call.function?.name));
    if (pureThinkingCall && messageReasoningText(message)) {
      rows.push({ kind: "message", index, message: { ...message, content: null, tool_calls: [] } });
    } else if (!pureThinkingCall && (message.role !== "assistant" || textFragments(message.content) || messageReasoningText(message))) {
      rows.push({ kind: "message", index, message: message.tool_calls != null
        && (!Array.isArray(message.tool_calls) || message.tool_calls.length) ? { ...message, tool_calls: [] } : message });
    }
    for (const call of toolCalls) {
      const name = call.function?.name ?? "tool";
      // A view call renders as its own `view` row at result time, never as a
      // generic tool_start activity card.
      if (call.id) {
        settledNativeRenderCalls.delete(call.id);
        if (message.role === "assistant" && name === "render_view") ownedNativeRenderCalls.add(call.id);
        else ownedNativeRenderCalls.delete(call.id);
      }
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
      if (call.id && message.role === "assistant" && name === "file_ops") {
        const operation = savedJsonObject(call.function?.arguments, 8192)?.operation;
        if (operation === "read" || operation === "list" || operation === "exists" || operation === "info") ownedReadCalls.add(event);
      }
      if (call.id && message.role === "assistant" && (name === "serial_novel" || name === "atlas_delivery_orchestrator")) {
        ownedWriterAtlasCalls.add(event);
      }
      if (call.id) calls.set(call.id, event);
      appendEvent(event, index);
    }
  }
  return rows;
}

export function resolveToolResultNames(messages: SessionMessage[]): SessionMessage[] {
  const toolNames = new Map<string, string>();
  return messages.map((message) => {
    for (const call of displayToolCalls(message.tool_calls)) {
      const id = call.id?.trim() ?? "";
      const name = call.function?.name?.trim() ?? "";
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
  return displayToolCalls(message.tool_calls).flatMap((call) => {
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
