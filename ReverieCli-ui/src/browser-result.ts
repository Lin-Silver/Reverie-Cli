import type { BrowserFailure, FailureCode } from "./generated/core-types";

const MAX_SAVED_RESULT_LENGTH = 4096;
const MAX_ERROR_LENGTH = 1024;
const failureCodes: ReadonlySet<string> = new Set([
  "invalid_request", "not_trusted", "host_unavailable", "wrong_host", "scope_mismatch",
  "unknown_request", "busy", "unknown_tab", "stale_observation", "invalid_result",
  "cancelled", "timeout", "adapter_unavailable", "adapter_rejected", "closed", "state_unavailable",
] satisfies FailureCode[]);

type FailedDelivery = Exclude<BrowserFailure["delivery"], "completed">;
type BrowserResultFailure = { error: string; data: { code: FailureCode; delivery: FailedDelivery } };

function record(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

function browserFailure(value: unknown): BrowserResultFailure | null {
  const result = record(value);
  if (!result || result.success !== false || result.status !== "error" || typeof result.output !== "string" || result.output.length > MAX_SAVED_RESULT_LENGTH
    || typeof result.error !== "string" || result.error.length > MAX_ERROR_LENGTH || !result.error.trim()) return null;
  const data = record(result.data);
  if (!data || Object.keys(data).length !== 2 || typeof data.code !== "string" || !failureCodes.has(data.code)
    || (data.delivery !== "not_started" && data.delivery !== "unknown")) return null;
  return { error: result.error, data: { code: data.code as FailureCode, delivery: data.delivery } };
}

/** Recognize the current Rust ToolResult envelope, not arbitrary historical JSON. */
export function parseSavedBrowserFailure(toolName: unknown, content: unknown, matchedArguments?: unknown): BrowserResultFailure | null {
  if (toolName !== "browser" || typeof content !== "string" || content.length > MAX_SAVED_RESULT_LENGTH) return null;
  try {
    const envelope = record(JSON.parse(content));
    if (!envelope || envelope.output !== "" || Object.keys(envelope).length !== 5) return null;
    const adapterFailure = browserFailure(envelope);
    if (adapterFailure) return adapterFailure;

    // The run may stop while approval is still pending, before the browser receives a request.
    // The host stores a ToolResult cancellation without the adapter's failure code.
    const data = record(envelope.data);
    if (envelope.success !== false || (envelope.status !== "cancelled" && envelope.status !== "canceled")
      || !data || data.delivery !== "not_started"
      || typeof envelope.error !== "string" || envelope.error.length > MAX_ERROR_LENGTH || !envelope.error.trim()) return null;
    const keys = Object.keys(data).length;
    if (keys !== 1) {
      // Session recovery retains an opaque approval ID for this host cancellation.
      // Only classify it with a matched ordinary download; never expose the ID in the UI result.
      const args = record(matchedArguments) ?? boundedJsonRecord(matchedArguments);
      if (keys !== 2 || envelope.status !== "cancelled" || !Object.hasOwn(data,"approval_id")
        || typeof data.approval_id !== "string" || !/^[A-Za-z0-9_-]{1,128}$/.test(data.approval_id)
        || !args || !Object.hasOwn(args,"action") || args.action !== "download") return null;
    }
    return { error: envelope.error, data: { code: "cancelled", delivery: "not_started" } };
  } catch {
    return null;
  }
}

/** Live tool activity includes event metadata alongside the native failure fields. */
export function parseBrowserActivityFailure(toolName: string, event: unknown): BrowserResultFailure | null {
  if (toolName !== "browser") return null;
  const failure = browserFailure(event);
  if (failure) return failure;

  // The host emits this before dispatch. The live reducer retains the original
  // ordinary download's arguments; a pending approval is not a final result.
  const item = record(event);
  if (!item || item.event !== "tool_result" || item.tool_name !== "browser"
    || typeof item.tool_call_id !== "string" || !item.tool_call_id.trim()
    || record(item.arguments)?.action !== "download"
    || item.success !== false || item.status !== "cancelled" || item.output !== ""
    || typeof item.error !== "string" || item.error.length > MAX_ERROR_LENGTH || !item.error.trim()) return null;
  const data = record(item.data);
  if (!data || Object.keys(data).length !== 1 || data.delivery !== "not_started") return null;
  return { error: item.error, data: { code: "cancelled", delivery: "not_started" } };
}

export function browserDeliveryLabel(delivery: FailedDelivery): "未发送操作" | "操作结果不确定" {
  return delivery === "not_started" ? "未发送操作" : "操作结果不确定";
}


type BrowserDownloadReceipt = { path: string; bytes: number };

function boundedJsonRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== "string" || value.length > MAX_SAVED_RESULT_LENGTH) return null;
  try { return record(JSON.parse(value)); }
  catch { return null; }
}

/** Read only the action from the ordinary download's existing arguments. */
export function isOrdinaryBrowserDownloadArguments(args: unknown): boolean {
  return (record(args) ?? boundedJsonRecord(args))?.action === "download";
}

/** A native host error without a delivery phase, for a matched ordinary download only. */
export const BROWSER_DOWNLOAD_DESTINATION_EXISTS = "Browser download destination already exists.";
export function classifySavedOrdinaryBrowserDownloadFailure(toolName: unknown, args: unknown, content: unknown): "destination_exists" | "other" | null {
  if (toolName !== "browser" || !isOrdinaryBrowserDownloadArguments(args)) return null;
  const stored = boundedJsonRecord(content);
  if (!stored || Object.keys(stored).length !== 5 || stored.success !== false || stored.status !== "error"
    || stored.output !== "" || typeof stored.error !== "string"
    || stored.error.length > MAX_ERROR_LENGTH || !stored.error.trim()) return null;
  const data = record(stored.data);
  return data !== null && Object.keys(data).length === 0 ? stored.error === BROWSER_DOWNLOAD_DESTINATION_EXISTS ? "destination_exists" : "other" : null;
}

/** A display-only receipt; this never checks or opens a file on the user's machine. */
export function parseBrowserDownloadReceipt(toolName: string, event: unknown): BrowserDownloadReceipt | null {
  if (toolName !== "browser") return null;
  const item = record(event);
  if (!item || item.success !== true || item.status !== "success" || item.error != null) return null;
  const args = record(item.arguments) ?? boundedJsonRecord(item.arguments);
  if (args?.action !== "download" || typeof args.path !== "string" || !args.path || args.path.length > 512
    || /[:\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(args.path)
    || args.path.split(/[/\\]/).some(part => !part || part === "." || part === "..")) return null;

  let data = record(item.data);
  if (!data && item.data === undefined) {
    const saved = boundedJsonRecord(item.output);
    if (saved?.success !== true || saved.status !== "success" || saved.error !== null
      || typeof saved.output !== "string" || Object.keys(saved).length !== 5) return null;
    data = record(saved.data);
  }
  if (!data || data.delivery !== "completed" || data.observation_id !== null
    || typeof data.request_id !== "string" || !data.request_id || data.request_id.length > 256
    || record(data.result)?.type !== "changed") return null;
  const file = record(data.file);
  if (!file || Object.keys(file).length !== 3 || file.path !== args.path
    || typeof file.bytes !== "number" || !Number.isSafeInteger(file.bytes) || file.bytes < 0
    || typeof file.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(file.sha256)) return null;
  return { path: args.path, bytes: file.bytes };
}

