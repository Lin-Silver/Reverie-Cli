type JsonRecord = Record<string, unknown>;
type ReportedWriterResult = { kind: "chapter"; chapter: number } | { kind: "manuscript" }
  | { kind: "projects"; count: number; pending: number; unknown: number }
  | { kind: "audit-blocked"; blockers: number; mismatches: number }
  | { kind: "progress"; chapters: number; chars: number; target: number; pending: boolean | null };

const MAX_ARGUMENT_LENGTH = 262144;
const MAX_AUDIT_ISSUES = 4096;
const MAX_RECEIPT_RESULT_LENGTH = 65536;

function record(value: unknown): JsonRecord | null {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value as JsonRecord : null;
}

function boundedRecord(value: unknown, limit: number): JsonRecord | null {
  if (typeof value !== "string" || value.length > limit) return null;
  try { return record(JSON.parse(value)); }
  catch { return null; }
}

function nonnegative(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function positive(value: unknown): value is number {
  return nonnegative(value) && value > 0;
}

// The reducer keeps the label separate from raw tool parameters and output.
export const savedWriterOutcome = Symbol("saved Writer outcome");
const receiptLabels = {
  complete: ["Manuscript delivery verified", "全稿交付已核验"],
  completion_blocked: ["Manuscript checks failed. Review the audit.", "全稿未通过检查，请查看审计结果"],
  reader_export_failed: ["Reader export failed. Chapter commit pending.", "阅读版导出失败，章节提交待恢复"],
  stale_input: ["Sources changed. Draft preserved.", "写作依据已变更，草稿已保留"],
  quality_gate: ["Chapter checks failed. Draft preserved.", "章节未通过检查，草稿已保留"],
} as const;
type Outcome = keyof typeof receiptLabels;
function label(outcome: Outcome | null, language: string): string | null {
  return outcome ? receiptLabels[outcome][language === "en-US" ? 0 : 1] : null;
}
function nativeReceipt(result: JsonRecord): JsonRecord | null {
  const receipt = record(record(result.data)?.writer_receipt);
  if (!receipt || receipt.version !== 1 || Object.keys(receipt).some(key =>
    !["version", "action", "chapter", "draft", "chapter_commit", "delivery", "reason"].includes(key))) return null;
  return receipt;
}

// A failed tool can still have preserved prose. Only native v1 combinations
// can identify that state, never the wording of an error or the tool arguments.
function receiptOutcome(result: JsonRecord | null): Outcome | null {
  if (!result || typeof result.output !== "string") return null;
  const receipt = nativeReceipt(result);
  if (!receipt) return null;
  if (receipt.action === "complete" && !Object.hasOwn(receipt, "chapter")
    && receipt.draft === "unknown" && receipt.chapter_commit === "unknown"
    && result.success === true && result.status === "success" && result.error == null
    && receipt.delivery === "complete" && !Object.hasOwn(receipt, "reason")) {
    const data = record(result.data)!;
    if ((Object.hasOwn(data, "status") && data.status !== "complete")
      || (Object.hasOwn(data, "completion_ready") && data.completion_ready !== true)
      || ["blocking_issues", "mismatches"].some(key => Object.hasOwn(data, key) && (!Array.isArray(data[key]) || data[key].length))) return null;
    return "complete";
  }
  if (result.success !== false || result.status !== "error" || result.output !== ""
    || typeof result.error !== "string" || !result.error.trim() || receipt.delivery !== "incomplete") return null;
  if (receipt.action === "complete" && receipt.reason === "completion_blocked" && !Object.hasOwn(receipt, "chapter")
    && receipt.draft === "unknown" && receipt.chapter_commit === "unknown") return "completion_blocked";
  if (receipt.action !== "commit_chapter" || !positive(receipt.chapter) || receipt.chapter_commit !== "pending") return null;
  if (receipt.reason === "reader_export_failed" && receipt.draft === "unknown") return "reader_export_failed";
  if (receipt.draft === "preserved" && (receipt.reason === "stale_input" || receipt.reason === "quality_gate")) return receipt.reason;
  return null;
}

export function classifySavedWriterResult(call: unknown, serialized: unknown) {
  const result = boundedRecord(serialized, MAX_RECEIPT_RESULT_LENGTH);
  const failed = result?.success === false && result.status === "error" && typeof result.output === "string"
    && typeof result.error === "string" && Object.hasOwn(result, "data");
  const outcome = receiptOutcome(result);
  if (!outcome || !result) return { failed, outcome: null };
  const args = record(call) ?? boundedRecord(call, MAX_ARGUMENT_LENGTH);
  const data = record(result.data)!;
  const receipt = record(data.writer_receipt)!;
  if (!args || args.action !== receipt.action || (Object.hasOwn(args, "chapter") && args.chapter !== receipt.chapter)
    || (Object.hasOwn(data, "novel_id") && !matchesReportedNovel(args, data))) return { failed, outcome: null };
  return { failed, outcome };
}

/** The success-only formatter never promotes a chapter to manuscript delivery. */
export function formatWriterReceiptToolResult(
  toolName: unknown, serializedToolResult: unknown, language: string,
): string | null {
  if (toolName !== "serial_novel") return null;
  const outcome = receiptOutcome(boundedRecord(serializedToolResult, MAX_RECEIPT_RESULT_LENGTH));
  return outcome === "complete" ? label(outcome, language) : null;
}

function matchesReportedNovel(args: JsonRecord, reported: JsonRecord): boolean {
  return typeof reported.novel_id === "string" && !!reported.novel_id.trim()
    && (!Object.hasOwn(args, "novel_id") || args.novel_id === reported.novel_id);
}

/** Interpret only already-returned ordinary Writer data. These labels are not
 * a delivery receipt, an independent audit, or permission to act. */
function reportedWriterResult(event: unknown): ReportedWriterResult | null {
  const item = record(event);
  if (!item || item.event !== "tool_result" || item.tool_name !== "serial_novel"
    || typeof item.tool_call_id !== "string" || !item.tool_call_id.trim()
    || item.success !== true || item.status !== "success" || item.error != null) return null;
  const args = record(item.arguments) ?? boundedRecord(item.arguments, MAX_ARGUMENT_LENGTH);
  if (!args || (args.action !== "commit_chapter" && args.action !== "complete" && args.action !== "list_projects" && args.action !== "status" && args.action !== "audit")) return null;

  // Only structured returned data. Saved text is not an ownership witness;
  // the generic history reducer may carry arguments forward from another result.
  const data = record(item.data);
  if (!data) return null;
  if (args.action === "audit") {
    // The audit call can succeed while the manuscript still has blockers. Never
    // print issue text: the native entries can contain draft filenames or paths.
    const { blocking_issues: blockers, mismatches } = data;
    if (!matchesReportedNovel(args, data) || typeof data.novel_id !== "string" || data.novel_id !== data.novel_id.trim()
      || (data.status !== "planning" && data.status !== "writing" && data.status !== "complete")
      || !nonnegative(data.disk_chapter_count) || !nonnegative(data.disk_total_chars) || !nonnegative(data.state_total_chars)
      || !positive(data.target_chars) || data.completion_ready !== false || !Array.isArray(blockers) || !Array.isArray(mismatches)
      || blockers.length === 0 || blockers.length > MAX_AUDIT_ISSUES || mismatches.length > blockers.length) return null;
    // The native audit starts its blocking list with the mismatches. Count them
    // as a subset, not twice, and keep older/inconsistent replies generic.
    for (let i = 0; i < blockers.length; i++) {
      if (typeof blockers[i] !== "string" || !blockers[i].length || (i < mismatches.length && mismatches[i] !== blockers[i])) return null;
    }
    return { kind: "audit-blocked", blockers: blockers.length, mismatches: mismatches.length };
  }
  if (args.action === "status") {
    // An unbound status can return a project list instead of the single-project
    // public summary. A state snapshot (even "complete") is not a disk audit.
    const { completed_chapters: chapters, total_chars: chars, target_chars: target } = data;
    if (Object.hasOwn(data, "projects") || !matchesReportedNovel(args, data)
      || typeof data.novel_id !== "string" || data.novel_id !== data.novel_id.trim()
      || (data.status !== "planning" && data.status !== "writing" && data.status !== "complete")
      || !nonnegative(chapters) || !nonnegative(chars) || !positive(target)
      || (chapters === 0) !== (chars === 0) || data.remaining_chars !== Math.max(0, target - chars)) return null;
    return { kind: "progress", chapters, chars, target,
      pending: typeof data.native_commit_pending === "boolean" ? data.native_commit_pending : null };
  }
  if (args.action === "list_projects") {
    if (!Array.isArray(data.projects)) return null;
    let pending = 0, unknown = 0;
    const identities = new Set<string>();
    for (const value of data.projects) {
      const project = record(value);
      const id = project?.novel_id;
      if (!project || typeof id !== "string" || !id.trim() || id !== id.trim() || identities.has(id)) return null;
      identities.add(id);
      if (project.native_commit_pending === true) pending++;
      else if (project.native_commit_pending !== false) unknown++;
    }
    return { kind: "projects", count: data.projects.length, pending, unknown };
  }
  if (args.action === "commit_chapter") {
    const chapter = record(data.chapter), project = record(data.project);
    if (!chapter || !project || !positive(chapter.chapter)
      || (Object.hasOwn(args, "chapter") && args.chapter !== chapter.chapter)
      || !matchesReportedNovel(args, project)
      || record(chapter.quality)?.passed !== true || project.native_commit_pending !== false
      || !positive(project.completed_chapters) || project.completed_chapters < chapter.chapter) return null;
    return { kind: "chapter", chapter: chapter.chapter };
  }
  if (!matchesReportedNovel(args, data) || data.status !== "complete" || data.completion_ready !== true
    || !Array.isArray(data.blocking_issues) || data.blocking_issues.length !== 0
    || !Array.isArray(data.mismatches) || data.mismatches.length !== 0
    || !positive(data.target_chars) || !nonnegative(data.disk_total_chars)
    || data.disk_total_chars < data.target_chars || data.state_total_chars !== data.disk_total_chars
    || !positive(data.disk_chapter_count)) return null;
  return { kind: "manuscript" };
}

export function formatWriterReportedResult(event: unknown, language: string): string | null {
  const item = record(event);
  if (item?.event === "tool_result" && item.tool_name === "serial_novel"
    && typeof item.tool_call_id === "string" && item.tool_call_id.trim()) {
    if (savedWriterOutcome in item && typeof item.output === "string") {
      return label(item[savedWriterOutcome] as Outcome, language);
    }
    if (item.success === false) {
      const args = record(item.arguments) ?? boundedRecord(item.arguments, MAX_ARGUMENT_LENGTH);
      const receipt = nativeReceipt(item);
      if (!receipt || !args || args.action !== receipt.action || (Object.hasOwn(args, "chapter") && args.chapter !== receipt.chapter)) return null;
      return label(receiptOutcome(item), language);
    }
  }
  const report = reportedWriterResult(event);
  if (!report) return null;
  if (report.kind === "audit-blocked") {
    if (language === "en-US") {
      const issues = report.blockers === 1 ? "issue" : "issues";
      const detail = report.mismatches === 0 ? "; no file or record mismatches reported"
        : ", including " + report.mismatches + " file or record " + (report.mismatches === 1 ? "mismatch" : "mismatches");
      return "Writer audit reports " + report.blockers + " " + issues + " blocking completion" + detail + " (not independently verified)";
    }
    const detail = report.mismatches === 0 ? "，未报告文件或记录不一致" : "，其中 " + report.mismatches + " 项是文件或记录不一致";
    return "Writer 核心审计报告：有 " + report.blockers + " 项问题阻止完稿" + detail + "（未独立核验）";
  }
  if (report.kind === "progress") {
    if (language === "en-US") {
      const chapters = report.chapters === 1 ? "recorded chapter" : "recorded chapters";
      const pending = report.pending === null ? "unknown" : report.pending ? "yes" : "no";
      return "Writer reports " + report.chapters + " " + chapters + ", " + report.chars + "/" + report.target
        + " non-whitespace characters; chapter commit awaiting recovery: " + pending + " (not independently verified)";
    }
    const pending = report.pending === null ? "未知" : report.pending ? "有" : "无";
    return "Writer 核心报告：已记录 " + report.chapters + " 章，" + report.chars + "/" + report.target
      + " 个非空白字符；待恢复的章节提交：" + pending + "（未独立核验）";
  }
  if (report.kind === "projects") {
    if (language === "en-US") {
      const entries = report.count === 1 ? "project entry" : "project entries";
      return "Writer reports " + report.count + " " + entries + ": " + report.pending
        + " pending commit, " + report.unknown + " pending-state unknown (not independently verified)";
    }
    return "Writer 核心报告：" + report.count + " 个项目条目，待提交 " + report.pending + " 个，提交状态未知 "
      + report.unknown + " 个（未独立核验）";
  }
  if (language === "en-US") {
    return report.kind === "chapter"
      ? "Writer reports chapter " + report.chapter + " committed (not independently verified)"
      : "Writer reports manuscript complete (not independently verified)";
  }
  return report.kind === "chapter"
    ? "Writer 核心报告：第 " + report.chapter + " 章已提交（未独立核验）"
    : "Writer 核心报告：全稿已完成（未独立核验）";
}
