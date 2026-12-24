import { it } from "vitest";
import assert from "node:assert/strict";
import { classifySavedWriterResult, formatWriterReceiptToolResult, formatWriterReportedResult, savedWriterOutcome } from "./writer-reported-result";

const commit = {
  chapter: { chapter: 2, quality: { passed: true }, summary: "synthetic only" },
  project: { novel_id: "fixture", completed_chapters: 2, native_commit_pending: false },
};
const complete = {
  novel_id: "fixture", status: "complete", completion_ready: true, mismatches: [], blocking_issues: [],
  target_chars: 6000, disk_total_chars: 6200, state_total_chars: 6200, disk_chapter_count: 2,
};
const live = (action: string, data: unknown, args: Record<string,unknown> = {}) => ({
  event: "tool_result", tool_name: "serial_novel", tool_call_id: "fixture-call", success: true,
  status: "success", arguments: { action, ...args }, data,
});
const saved = (action: string, data: unknown) => ({
  event: "tool_result", tool_name: "serial_novel", tool_call_id: "fixture-call", success: true,
  status: "success", arguments: JSON.stringify({ action }),
  output: JSON.stringify({ success: true, output: "synthetic report", error: null, status: "success", data }),
});
const english = (v: unknown) => formatWriterReportedResult(v, "en-US");
const serializedToolResult = (data: unknown, extra: Record<string, unknown> = {}) => JSON.stringify({
  success: true, output: "legacy output retained", error: null, status: "success", data, ...extra,
});
const completeReceipt = { version: 1, action: "complete", draft: "unknown", chapter_commit: "unknown", delivery: "complete" };

it("accepts only a valid successful complete receipt from serial_novel history", () => {
  assert.equal(formatWriterReceiptToolResult("serial_novel", serializedToolResult({ ...complete, writer_receipt: completeReceipt }), "en-US"), "Manuscript delivery verified");
  assert.equal(formatWriterReceiptToolResult("serial_novel", serializedToolResult({ ...complete, writer_receipt: completeReceipt }), "zh-CN"), "全稿交付已核验");
  const chapterReceipt = { version: 1, action: "commit_chapter", chapter: 2, draft: "unknown", chapter_commit: "committed", delivery: "unknown" };
  assert.equal(formatWriterReceiptToolResult("serial_novel", serializedToolResult({ ...commit, writer_receipt: chapterReceipt }), "en-US"), null);
});

it("fails closed for unknown, malformed, contradictory, or non-serial_novel receipts", () => {
  const valid = { ...complete, writer_receipt: completeReceipt };
  for (const receipt of [
    undefined, null, [], { ...completeReceipt, version: 2 }, { ...completeReceipt, action: "audit" },
    { ...completeReceipt, delivery: "incomplete" }, { ...completeReceipt, chapter_commit: "committed" },
    { ...completeReceipt, draft: "preserved" }, { ...completeReceipt, reason: "invented" },
    { ...completeReceipt, extra: true }, { ...completeReceipt, chapter: 1 },
  ]) assert.equal(formatWriterReceiptToolResult("serial_novel", serializedToolResult({ ...complete, writer_receipt: receipt }), "en-US"), null);
  for (const [tool, extra] of [
    ["other_tool", {}], ["serial_novel", { success: false }], ["serial_novel", { status: "error" }],
    ["serial_novel", { error: "failure" }], ["serial_novel", { output: 17 }],
  ] as const) assert.equal(formatWriterReceiptToolResult(tool, serializedToolResult(valid, extra), "en-US"), null);
  assert.equal(formatWriterReceiptToolResult("serial_novel", "not-json", "en-US"), null);
  assert.equal(formatWriterReceiptToolResult("serial_novel", "x".repeat(65537), "en-US"), null);
});

it("matches live and saved Writer failures only for exact durable outcomes", () => {
  const pending = { version: 1, action: "commit_chapter", chapter: 2, draft: "preserved", chapter_commit: "pending", delivery: "incomplete" };
  const cases = [
    [{ ...pending, reason: "stale_input" }, "Sources changed. Draft preserved.", "写作依据已变更，草稿已保留"],
    [{ ...pending, reason: "quality_gate" }, "Chapter checks failed. Draft preserved.", "章节未通过检查，草稿已保留"],
    [{ ...pending, reason: "reader_export_failed", draft: "unknown" }, "Reader export failed. Chapter commit pending.", "阅读版导出失败，章节提交待恢复"],
    [{ ...completeReceipt, delivery: "incomplete", reason: "completion_blocked" }, "Manuscript checks failed. Review the audit.", "全稿未通过检查，请查看审计结果"],
  ] as const;
  for (const [receipt, en, zh] of cases) {
    const result = { success: false, status: "error", error: "Original diagnostic", output: "", data: { writer_receipt: receipt } };
    const event = { ...live(receipt.action, result.data), ...result };
    assert.equal(english(event), en);
    const serialized = JSON.stringify(result);
    const savedOutcome = classifySavedWriterResult(event.arguments, serialized);
    assert.equal(savedOutcome.failed, true);
    const historical = {...event, output: serialized, [savedWriterOutcome]: savedOutcome.outcome};
    assert.equal(formatWriterReportedResult(historical, "zh-CN"), zh);
    assert.equal(formatWriterReceiptToolResult("serial_novel", JSON.stringify(result), "en-US"), null);
    assert.equal(english({...historical, tool_name: "other"}), null);
    assert.equal(english({...historical, output: undefined}), null);
    assert.equal(english({...event, arguments: {action: "audit"}}), null);
    for (const extra of [{success:true}, {status:"cancelled"}, {error:null}, {output:"x"}, {data:{}},
      ...[{version:2}, {chapter:0}, {delivery:"complete"}, {reason:"other"}, {unexpected:true}, {chapter_commit:"committed"}]
        .map(fields => ({data:{writer_receipt:{...receipt,...fields}}}))]) {
      assert.equal(classifySavedWriterResult(event.arguments, JSON.stringify({...result,...extra})).outcome, null);
      assert.equal(english({...event,...extra}), null);
    }
  }
});

it("labels only the reported chapter, never claiming manuscript delivery from a chapter result", () => {
  const receipt = live("commit_chapter", commit, { chapter: 2, novel_id: "fixture" });
  const before = JSON.stringify(receipt);
  assert.equal(english(receipt), "Writer reports chapter 2 committed (not independently verified)");
  assert.equal(formatWriterReportedResult(receipt, "zh-CN"), "Writer 核心报告：第 2 章已提交（未独立核验）");
  assert.equal(JSON.stringify(receipt), before);
  assert.equal(english(saved("commit_chapter", commit)), null);
  assert.equal(english({ ...receipt, arguments: JSON.stringify(receipt.arguments) }), english(receipt));
});

it("labels a structurally consistent reported complete result, not a status or audit", () => {
  assert.equal(english(live("complete", complete)), "Writer reports manuscript complete (not independently verified)");
  assert.equal(english(saved("complete", complete)), null);
  for (const action of ["audit", "status", "prepare_chapter", "configure"]) {
    assert.equal(english(live(action, complete)), null);
  }
});

it("does not label mismatched, unowned, unresolved or contradictory chapter results", () => {
  const good = live("commit_chapter", commit);
  for (const item of [
    { ...good, arguments: { action: "commit_chapter", chapter: 1 } },
    { ...good, arguments: { action: "commit_chapter", novel_id: "elsewhere" } },
    { ...good, arguments: undefined }, { ...good, tool_call_id: "" }, { ...good, tool_name: "other_tool" },
    { ...good, status: "error" }, { ...good, success: false }, { ...good, error: "not reported" },
    live("commit_chapter", { ...commit, project: { ...commit.project, native_commit_pending: true } }),
    live("commit_chapter", { ...commit, chapter: { ...commit.chapter, quality: { passed: false } } }),
    live("commit_chapter", { ...commit, chapter: { ...commit.chapter, chapter: 0 } }),
    live("commit_chapter", {}),
  ]) assert.equal(english(item), null);
});

it("does not report complete from incomplete or malformed fields", () => {
  for (const modified of [
    { ...complete, status: "writing" }, { ...complete, completion_ready: false },
    { ...complete, mismatches: ["synthetic"] }, { ...complete, blocking_issues: ["synthetic"] },
    { ...complete, disk_total_chars: 5999 }, { ...complete, state_total_chars: 1 },
    { ...complete, disk_chapter_count: 0 }, { ...complete, target_chars: undefined },
  ]) assert.equal(english(live("complete", modified)), null);
});

it("keeps all saved text envelopes and explicit invalid data on generic display", () => {
  const good = saved("complete", complete);
  for (const item of [
    { ...good, output: JSON.stringify({ success: false, output: "", error: "failure", status: "error", data: complete }) },
    { ...good, output: JSON.stringify({ success: true, status: "success", data: complete }) },
    { ...good, data: null }, { ...good, arguments: "{" }, { ...good, arguments: " ".repeat(262145) },
    { ...good, output: " ".repeat(1048577) },
  ]) assert.equal(english(item), null);
});

const list = (projects: unknown) => live("list_projects", { projects });
it("reports returned Writer project count and explicit pending flags without revealing entries", () => {
  const input = list([{novel_id:"private-one",native_commit_pending:true,title:"private title",project_dir:"private path"},
    {novel_id:"private-two",native_commit_pending:false},{novel_id:"private-three"}]);
  const expected = "Writer reports 3 project entries: 1 pending commit, 1 pending-state unknown (not independently verified)";
  const before=JSON.stringify(input);
  assert.equal(english(input), expected);
  assert.equal(formatWriterReportedResult(input,"zh-CN"), "Writer 核心报告：3 个项目条目，待提交 1 个，提交状态未知 1 个（未独立核验）");
  assert.equal(JSON.stringify(input),before);
  assert.ok(!expected.includes("private"));
});
it("distinguishes an explicitly empty list from missing pending-state fields", () => {
  assert.equal(english(list([])), "Writer reports 0 project entries: 0 pending commit, 0 pending-state unknown (not independently verified)");
  assert.equal(english(list([{novel_id:"fixture",native_commit_pending:null}])), "Writer reports 1 project entry: 0 pending commit, 1 pending-state unknown (not independently verified)");
  assert.equal(english(list([{novel_id:"fixture",native_commit_pending:"false"}])), "Writer reports 1 project entry: 0 pending commit, 1 pending-state unknown (not independently verified)");
});
it("does not interpret malformed project lists or historical and unsuccessful results", () => {
  for(const value of [undefined,null,{},[null],[{}],[{novel_id:" "}],[{novel_id:"fixture"},{novel_id:"fixture"}]])assert.equal(english(list(value)),null);
  const good=list([{novel_id:"fixture",native_commit_pending:true}]);
  for(const event of [{...good,arguments:{action:"status"}},{...good,success:false},{...good,error:"error"},{...good,status:"error"},{...good,tool_name:"other_tool"},{...good,tool_call_id:""},saved("list_projects",good.data)])assert.equal(english(event),null);
});

const statusReport = {
  novel_id: "fixture", status: "writing", completed_chapters: 2, total_chars: 4700,
  target_chars: 6000, remaining_chars: 1300, native_commit_pending: false, active_chapter: 3,
};
it("shows ordinary status progress without exposing the novel, title, prose or paths", () => {
  const event = live("status", { ...statusReport, title: "PRIVATE-TITLE", project_dir: "PRIVATE-PATH" }, { novel_id: "fixture" });
  const before = JSON.stringify(event);
  assert.equal(english(event), "Writer reports 2 recorded chapters, 4700/6000 non-whitespace characters; chapter commit awaiting recovery: no (not independently verified)");
  assert.equal(formatWriterReportedResult(event, "zh-CN"), "Writer 核心报告：已记录 2 章，4700/6000 个非空白字符；待恢复的章节提交：无（未独立核验）");
  assert.equal(JSON.stringify(event), before);
});
it("does not mistake zero, missing or excess for a verified delivery", () => {
  const zero = { ...statusReport, status: "planning", completed_chapters: 0, total_chars: 0, remaining_chars: 6000 };
  assert.equal(english(live("status", zero)), "Writer reports 0 recorded chapters, 0/6000 non-whitespace characters; chapter commit awaiting recovery: no (not independently verified)");
  const one = { ...statusReport, status: "complete", completed_chapters: 1, total_chars: 7000, remaining_chars: 0, native_commit_pending: true };
  assert.equal(english(live("status", one)), "Writer reports 1 recorded chapter, 7000/6000 non-whitespace characters; chapter commit awaiting recovery: yes (not independently verified)");
  for (const flag of [undefined, null, "false", 0]) {
    assert.match(english(live("status", { ...statusReport, native_commit_pending: flag }))!, /chapter commit awaiting recovery: unknown/);
  }
  assert.match(formatWriterReportedResult(live("status", { ...statusReport, native_commit_pending: true }), "zh-CN")!, /章节提交：有/);
});
it("keeps inconsistent totals, mixed/list responses, historical text and other identities generic", () => {
  const good = live("status", statusReport);
  for (const delta of [
    { remaining_chars: 1400 }, { target_chars: 0 }, { total_chars: Number.MAX_SAFE_INTEGER + 1 },
    { completed_chapters: -1 }, { completed_chapters: 0 }, { total_chars: 0, remaining_chars: 6000 },
    { total_chars: "4700" }, { status: "other" }, { novel_id: " fixture " }, { projects: [] },
  ]) assert.equal(english(live("status", { ...statusReport, ...delta })), null);
  for (const event of [
    live("status", statusReport, { novel_id: "different" }), live("status", { projects: [] }),
    saved("status", statusReport), { ...good, success: false }, { ...good, tool_name: "other" },
    { ...good, arguments: "{" }, { ...good, status: "error" }, { ...good, error: "fixture error" },
    { ...good, tool_call_id: "" }, live("audit", statusReport), live("complete", statusReport),
  ]) assert.equal(english(event), null);
});

const blockedAudit = {
  novel_id: "fixture", status: "writing", completion_ready: false,
  target_chars: 6000, disk_total_chars: 6200, state_total_chars: 6200, disk_chapter_count: 2,
  mismatches: ["PRIVATE-MANUSCRIPT-DETAIL"], blocking_issues: ["PRIVATE-MANUSCRIPT-DETAIL", "PRIVATE-DRAFT-NAME"],
};

it("reports an audit that ran successfully but found issues preventing manuscript completion", () => {
  const v = live("audit", { ...blockedAudit, title: "PRIVATE-TITLE", project_dir: "PRIVATE-DIR" }, { novel_id: "fixture" });
  const before = JSON.stringify(v);
  assert.equal(english(v), "Writer audit reports 2 issues blocking completion, including 1 file or record mismatch (not independently verified)");
  assert.equal(formatWriterReportedResult(v, "zh-CN"), "Writer 核心审计报告：有 2 项问题阻止完稿，其中 1 项是文件或记录不一致（未独立核验）");
  assert.equal(JSON.stringify(v), before);
});

it("shows remaining blockers even on a previously complete project without claiming a literary review", () => {
  const savedState = { ...blockedAudit, status: "complete", mismatches: [], blocking_issues: ["PRIVATE-DRAFT"] };
  assert.equal(english(live("audit", savedState)), "Writer audit reports 1 issue blocking completion; no file or record mismatches reported (not independently verified)");
  assert.equal(formatWriterReportedResult(live("audit", savedState), "zh-CN"), "Writer 核心审计报告：有 1 项问题阻止完稿，未报告文件或记录不一致（未独立核验）");
});

it("keeps unbound, malformed, clean or historical audits generic and never borrows another action's data", () => {
  const v = live("audit", blockedAudit);
  for (const change of [
    { completion_ready: true }, { completion_ready: "false" }, { mismatches: undefined }, { blocking_issues: [] },
    { disk_chapter_count: -1 }, { disk_total_chars: undefined }, { target_chars: 0 }, { mismatches: ["different"] }, { blocking_issues: [null] }, { mismatches: [], blocking_issues: [""] },
    { mismatches: [], blocking_issues: new Array(2) }, { status: "legacy" }, { novel_id: " fixture " },
    { mismatches: [], blocking_issues: new Array(4097).fill("synthetic") },
  ]) assert.equal(english(live("audit", { ...blockedAudit, ...change })), null);
  for (const entry of [
    live("audit", blockedAudit, { novel_id: "other" }), saved("audit", blockedAudit), live("complete", blockedAudit),
    live("status", blockedAudit), { ...v, success: false }, { ...v, tool_call_id: "" }, { ...v, error: "fixture" },
    live("audit", { ...blockedAudit, completion_ready: true, blocking_issues: [], mismatches: [] }),
  ]) assert.equal(english(entry), null);
});
