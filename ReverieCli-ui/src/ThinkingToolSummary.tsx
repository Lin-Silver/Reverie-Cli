import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { AlertCircle, Brain, Check, ChevronDown, Copy, RefreshCw } from "lucide-react";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { useI18n } from "./i18n";
import { thinkToolResult, thinkToolText } from "./thinking-tool";

export type ThinkingOutputStyle = "full" | "compact" | "hidden";

/** A public summary has its own lifecycle; it is never a native reasoning delta. */
export const ThinkingToolSummary = memo(function ThinkingToolSummary({ event, style, running }: {
  event: Record<string, unknown>;
  style: ThinkingOutputStyle;
  running: boolean;
}) {
  const { t } = useI18n();
  const result = thinkToolResult(event.output);
  const failed = event.success === false || result?.success === false || event.status === "error";
  const finished = event.event === "tool_result" || event.type === "tool_result";
  const active = running && !finished && !failed;
  const text = thinkToolText(event.arguments ?? result?.arguments);
  const error = failed ? String(event.error || result?.error || t("摘要工具执行失败，请查看工具结果。")) : "";
  const defaultExpanded = failed || style === "full";
  const [expanded, setExpanded] = useState(defaultExpanded);
  const [copyStatus, setCopyStatus] = useState<"copied" | "failed" | null>(null);
  const copyAttempt = useRef(0);
  const copied = copyStatus === "copied";
  useEffect(() => setExpanded(defaultExpanded), [defaultExpanded]);
  useLayoutEffect(() => {
    setCopyStatus(null);
    // Changing the summary or unmounting invalidates any pending clipboard receipt.
    return () => { copyAttempt.current += 1; };
  }, [text]);
  if (!failed && (style === "hidden" || !text)) return null;
  const copy = async () => {
    const attempt = ++copyAttempt.current;
    setCopyStatus(null);
    try {
      if (!navigator.clipboard) throw new Error("Clipboard unavailable");
      await navigator.clipboard.writeText(text);
      if (copyAttempt.current === attempt) setCopyStatus("copied");
    } catch {
      if (copyAttempt.current === attempt) setCopyStatus("failed");
    }
  };
  return <details className={`thinking-tool-summary ${failed ? "error" : active ? "working" : finished ? "success" : "interrupted"}`} open={expanded} onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary>
      <Brain size={16} />
      <strong>{t("分析与计划摘要")}</strong>
      <small>{active ? <><RefreshCw size={12} className="spin" />{t("正在处理")}</> : failed ? <><AlertCircle size={12} />{t("失败")}</> : !finished ? t("未完成") : null}</small>
      <ChevronDown size={13} />
    </summary>
    {expanded && <div className="thinking-tool-content">
      {text && <AnswerMarkdown>{text}</AnswerMarkdown>}
      {error && <p role="alert" className="thinking-tool-error">{error}</p>}
      {text && <button type="button" className="thinking-tool-copy" aria-label={t("复制摘要")} onClick={() => void copy()}>{copied ? <Check size={13} /> : <Copy size={13} />}{t(copied ? "已复制" : "复制摘要")}</button>}
      <span role="status" aria-live="polite" aria-atomic="true" className={copyStatus === "failed" ? "thinking-tool-error thinking-tool-copy-error" : "thinking-tool-copy-status-sr"}>
        {copyStatus === "failed" ? t("无法复制摘要，请选择正文后复制。") : copied ? t("已复制") : ""}
      </span>
    </div>}
  </details>;
});
