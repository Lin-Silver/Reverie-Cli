/**
 * Shared vocabulary for the experimental Thinking Tool.
 *
 * Recognizes public analysis/plan summaries separately from native provider
 * reasoning. Display tolerance here does not relax executor validation.
 */

/** Every accepted spelling of the tool, lowercased. */
export const THINK_TOOL_NAMES = new Set(["deep_think", "think", "think_tool", "deep_thinking"]);

/** Whether a tool name refers to a public analysis/plan summary. */
export function isThinkTool(name: unknown): boolean {
  return THINK_TOOL_NAMES.has(String(name ?? "").trim().toLowerCase());
}

export interface ThinkingToolResult {
  success: boolean;
  error: string;
  arguments?: { thought: string; topic: string; next_step: string };
}

/** Read the native ToolResult envelope without interpreting its acknowledgement as summary text. */
export function thinkToolResult(value: unknown): ThinkingToolResult | null {
  let parsed = value;
  if (typeof parsed === "string") {
    try { parsed = JSON.parse(parsed); } catch { return null; }
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
  const result = parsed as Record<string, unknown>;
  if (typeof result.success !== "boolean") return null;
  const summary: ThinkingToolResult = { success: result.success, error: typeof result.error === "string" ? result.error : "" };
  const data = result.data as Record<string, unknown> | null;
  if (data && data.tag === "think_tool" && typeof data.thought === "string"
    && (data.topic === undefined || typeof data.topic === "string")
    && (data.next_step === undefined || typeof data.next_step === "string")) {
    summary.arguments = { thought: data.thought, topic: data.topic ?? "", next_step: data.next_step ?? "" };
  }
  return summary;
}

function clean(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (Array.isArray(value)) {
    return value
      .map((item) => clean(item))
      .filter(Boolean)
      .join("\n")
      .trim();
  }
  if (typeof value === "object") return JSON.stringify(value);
  return String(value).trim();
}

/**
 * Renderable thinking text from a `deep_think` call's arguments.
 *
 * Accepts the raw JSON string the model streamed as well as a parsed object, so
 * a half-finished call still shows something instead of collapsing to nothing.
 */
export function thinkToolText(args: unknown): string {
  let payload: unknown = args;
  if (typeof payload === "string") {
    const trimmed = payload.trim();
    if (!trimmed) return "";
    try {
      payload = JSON.parse(trimmed);
    } catch {
      // Arguments still streaming in, or not JSON at all -- show them verbatim.
      return trimmed;
    }
  }
  if (!payload || typeof payload !== "object" || Array.isArray(payload)) return "";
  const record = payload as Record<string, unknown>;
  const topic = clean(record.topic);
  const thought = clean(record.thought);
  const nextStep = clean(record.next_step);
  const sections: string[] = [];
  if (topic) sections.push(`**${topic}**`);
  if (thought) sections.push(thought);
  if (nextStep) sections.push(`Next: ${nextStep}`);
  return sections.join("\n\n").trim();
}
