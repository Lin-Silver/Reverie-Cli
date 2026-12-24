import { useEffect, useRef, useState } from "react";
import { FileText, Layers, RefreshCw } from "lucide-react";
import { useI18n } from "./i18n";
import type { FileChange } from "./types";

type Coverage = "complete" | "partial" | "unknown";
const invalidReply = Symbol("unverified file changes reply");
type FileChangeRead = { scope: string; entries: FileChange[] | null; error: string | typeof invalidReply | null; coverage: Coverage };

function lineCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

export function readableEntries(value: unknown): value is FileChange[] {
  if (!Array.isArray(value)) return false;
  let additions = 0;
  let deletions = 0;
  for (const row of value) {
    if (!row || typeof row !== "object" || Array.isArray(row)) return false;
    const { path, operation, diff, additions: added, deletions: removed, unavailable, truncated } = row as Partial<FileChange>;
    if (typeof path !== "string" || !path
      || (operation !== "create" && operation !== "delete" && operation !== "modify")
      || typeof diff !== "string" || !lineCount(added) || !lineCount(removed)
      || typeof unavailable !== "boolean" || typeof truncated !== "boolean") return false;
    additions += added;
    deletions += removed;
  }
  return lineCount(additions) && lineCount(deletions);
}

type LineKind = "exact" | "preview" | "unknown";
type LineValues = Pick<FileChange, "additions" | "deletions" | "unavailable" | "truncated">;

function fileLineKind(change: LineValues): LineKind {
  return change.unavailable ? "unknown" : change.truncated ? "preview" : "exact";
}

export function previewLineTotals(changes: LineValues[]) {
  let additions = 0, deletions = 0, readable = 0, limited = false;
  for (const change of changes) {
    const kind = fileLineKind(change);
    if (kind !== "exact") limited = true;
    if (kind === "unknown") continue;
    readable++;
    additions += change.additions;
    deletions += change.deletions;
  }
  const kind: LineKind = changes.length > 0 && readable === 0 ? "unknown" : limited ? "preview" : "exact";
  return { additions, deletions, kind };
}

function PreviewLineCounts({ additions, deletions, kind, language, summary = false }: {
  additions: number; deletions: number; kind: LineKind; language: string; summary?: boolean;
}) {
  const prefix = kind === "preview" ? (language === "en-US" ? "Preview lines: " : "预览行数：") : "";
  const unknown = language === "en-US" ? "Line counts unavailable" : "行数未知";
  const label = kind === "unknown" ? unknown : prefix + "+" + additions + " −" + deletions;
  const content = kind === "unknown" ? unknown : <>{prefix}<b>+{additions}</b> <i>−{deletions}</i></>;
  return summary ? <span className="file-change-total diff-stat-badge compact" aria-label={label}><Layers className="diff-stat-icon" size={12} aria-hidden="true" />{content}</span> : <code>{content}</code>;
}

export function FileChanges({ sessionId, projectRoot, assistantId, running, revision }: { sessionId: string; projectRoot: string; assistantId?: "aio"; running: boolean; revision: unknown }) {
  const { t, language } = useI18n();
  const scope = JSON.stringify([projectRoot, assistantId, sessionId]);
  const [read, setRead] = useState<FileChangeRead | null>(null);
  const [refresh, setRefresh] = useState(0);
  const [loading, setLoading] = useState(false);
  const pending = useRef(false);
  useEffect(() => { setRead(null); }, [scope]);
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    async function load() {
      if (!sessionId) {
        pending.current = false;
        setLoading(false);
        return;
      }
      pending.current = true;
      setLoading(true);
      try {
        const response = await window.reverie.request("getFileChanges", { sessionId, projectRoot, ...(assistantId ? { assistantId } : {}) });
        if (!cancelled) {
          // The request owner guards late reads. The required session echo also
          // guards a malformed or mismatched reply from the active request.
          if (!response || response.session_id !== sessionId || !readableEntries(response.changes)) {
            throw invalidReply;
          }
          const coverage = response.partial === false ? "complete" : response.partial === true ? "partial" : "unknown";
          setRead({ scope, entries: response.changes, error: null, coverage });
        }
      } catch (cause) {
        if (!cancelled) {
          const error: FileChangeRead["error"] = cause === invalidReply ? invalidReply : cause instanceof Error ? cause.message : String(cause);
          setRead(previous => previous?.scope === scope ? { ...previous, error } : { scope, entries: null, error, coverage: "unknown" });
        }
      } finally {
        if (!cancelled) {
          pending.current = false;
          setLoading(false);
          if (running) timer = setTimeout(() => {
            if (!pending.current) void load();
          }, 1000);
        }
      }
    }
    void load();
    return () => { cancelled = true; clearTimeout(timer); };
  }, [scope, sessionId, projectRoot, assistantId, running, revision, refresh]);
  function requestRefresh() {
    // Reserve the read before rendering so successive activations cannot queue it twice.
    if (!sessionId || pending.current) return;
    pending.current = true;
    setRefresh((value) => value + 1);
  }
  const result = read?.scope === scope ? read : null;
  const entries = result?.entries ?? null;
  const changes = entries ?? [];
  const error = result?.error === invalidReply
    ? (language === "en-US" ? "Could not verify the file changes for this session. Refresh to try again." : "无法确认本次会话的文件改动，请刷新重试。")
    : result?.error ?? null;
  const coverage = result?.coverage ?? "unknown";
  const confirmedEmpty = error === null && entries !== null && changes.length === 0 && coverage === "complete";
  const showCount = entries !== null && (changes.length > 0 || confirmedEmpty);
  const coverageNote = error !== null || entries === null || coverage === "complete" ? null
    : coverage === "partial"
      ? changes.length > 0
        ? (language === "en-US" ? "Showing changes on checked paths only. Older paths may be missing." : "仅显示已检查路径的改动，可能遗漏更早路径。")
        : (language === "en-US" ? "No net changes on checked paths. Older paths were not checked." : "已检查的路径没有净改动；更早的路径未检查。")
      : changes.length > 0
        ? (language === "en-US" ? "Showing returned changes. The coverage is unconfirmed." : "已显示返回的改动；检查范围未确认。")
        : (language === "en-US" ? "No changes returned. The coverage is unconfirmed." : "本次未返回文件改动，检查范围未确认。");
  const status = !sessionId ? t("尚未加载") : (entries === null && error === null) || (loading && error !== null) ? t("正在加载…") : null;
  const totals = previewLineTotals(changes);
  return (
    <div className="inspector-content file-changes">
      <div className="inspector-heading">
        <span>{t("AI 文件改动")} · {showCount ? changes.length : "—"}</span>
        {showCount && <PreviewLineCounts {...totals} language={language} summary />}
        <button type="button" aria-label={t("刷新改动")} aria-disabled={loading || !sessionId} onClick={requestRefresh}><RefreshCw size={13} /></button>
      </div>
      <p className="changes-note">{t("显示当前会话通过受支持的文件编辑工具记录的改动，不包括外部编辑。")}</p>
      {status && <p role="status" className="changes-note">{status}</p>}
      {error !== null && <div role="alert" className="changes-error">{error || t("无法加载")}</div>}
      {error !== null && entries !== null && <p className="changes-note">{language === "en-US"
        ? "Showing the last successful read. The current changes are unconfirmed."
        : "显示上次读取成功的结果；当前改动尚未确认。"}</p>}
      {coverageNote && <p className="changes-note">{coverageNote}</p>}
      {confirmedEmpty && <div className="empty-panel compact"><FileText size={22} /><strong>{t("暂无文件改动")}</strong><span>{t("AI 编辑文件后，差异会自动显示在这里。")}</span></div>}
      {changes.map((change) => (
        <details className="file-change" key={change.path} open>
          <summary><FileText size={14} /><span title={change.path}>{change.path.replaceAll("\\", "/").split("/").pop()}<small>{change.path}</small></span><em>{t(change.operation === "create" ? "新增" : change.operation === "delete" ? "删除" : "修改")}</em><PreviewLineCounts additions={change.additions} deletions={change.deletions} kind={fileLineKind(change)} language={language} /></summary>
          {change.unavailable ? <p className="changes-note">{t("二进制、大文件或缺少快照，无法显示文本差异。")}</p> : <pre className="change-diff" aria-label={change.path}>{change.diff.split("\n").map((line, index) => <span key={index} className={line.startsWith("@@") ? "hunk" : line.startsWith("+") ? "added" : line.startsWith("-") ? "removed" : ""}>{line || " "}{"\n"}</span>)}</pre>}
          {!change.unavailable && change.truncated && <p className="changes-note">{t("差异过长，已截断预览；行数仅统计预览部分。")}</p>}
        </details>
      ))}
    </div>
  );
}
