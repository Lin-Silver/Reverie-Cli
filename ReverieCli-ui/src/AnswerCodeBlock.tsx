import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Copy, Play } from "lucide-react";
import { useI18n } from "./i18n";
import { commandLanguage, MarkdownCommandNotStartedError, sameCommandOwner, showMarkdownTerminal, submitMarkdownCommand, type MarkdownCommandOwner } from "./markdown-command";

export function AnswerCodeBlock({ children, body, label, complete, streaming, owner, commands }: {
  children: ReactNode; body: string; label: string; complete: boolean; streaming: boolean; owner?: MarkdownCommandOwner; commands: boolean;
}) {
  const { t } = useI18n();
  const language = commandLanguage(label);
  const [pending, setPending] = useState("");
  const [uncertain, setUncertain] = useState(false);
  const [error, setError] = useState("");
  const [copyStatus, setCopyStatus] = useState<"copied" | "failed" | null>(null);
  const copyAttempt = useRef(0);
  const [submittedRequest, setSubmittedRequest] = useState("");
  const lock = useRef(false);
  const mounted = useRef(true);
  const currentOwner = useRef(owner);
  useLayoutEffect(() => { currentOwner.current = owner; }, [owner]);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const unavailable = !complete ? t("代码块尚未完成") : streaming ? t("请等回复结束再运行") : !body.trim() ? t("代码块为空")
    : !owner?.projectRoot || !owner.sessionId ? t("此回复的项目或会话不可用") : "";
  const copy = async () => {
    const attempt = ++copyAttempt.current;
    setCopyStatus(null);
    try {
      await navigator.clipboard.writeText(body);
      if (mounted.current && attempt === copyAttempt.current) setCopyStatus("copied");
    } catch {
      if (mounted.current && attempt === copyAttempt.current) setCopyStatus("failed");
    }
  };
  const run = async () => {
    if (lock.current || uncertain || unavailable || !owner || !language) return;
    lock.current = true; setError(""); setSubmittedRequest("");
    const captured = { ...owner };
    try {
      const requestId = crypto.randomUUID();
      setPending(requestId);
      showMarkdownTerminal(captured);
      const result = await submitMarkdownCommand({ ...captured, language, code: body, requestId });
      if (mounted.current && currentOwner.current && sameCommandOwner(captured, currentOwner.current)) { showMarkdownTerminal(captured, result.terminal); setSubmittedRequest(result.requestId); }
    } catch (failure) {
      if (mounted.current) {
        if (failure instanceof MarkdownCommandNotStartedError) setError(failure.message);
        else {
          setUncertain(true);
          setError(t("命令提交未确认，请核对终端；不会自动重试。") + " " + (failure instanceof Error ? t(failure.message) : String(failure)));
        }
      }
    } finally { lock.current = false; if (mounted.current) setPending(""); }
  };
  return <div className="answer-code-block">
    <div className="answer-code-toolbar" role="group" aria-label={t("代码块操作")}>
      <span className="answer-code-language">{label}</span>
      <button type="button" aria-label={t("复制代码")} title={t("复制代码")} onClick={() => void copy()}><Copy size={14}/>{t("复制")}</button>
      {commands && language && <button type="button" aria-label={t("运行命令")} title={unavailable || t(uncertain ? "请先核对终端中的提交结果" : "运行命令")}
        disabled={Boolean(unavailable || pending) || uncertain} aria-busy={Boolean(pending) || undefined} data-terminal-request={pending || submittedRequest || undefined} onClick={() => void run()}><Play size={14}/>{t(pending ? "正在提交…" : "运行")}</button>}
    </div>
    <pre>{children}</pre>
    {unavailable && commands && language && <p className="answer-code-status">{unavailable}</p>}
    {error && <p className="answer-code-error" role="alert">{error}</p>}
    {copyStatus === "failed" && <p className="answer-code-error" role="alert">{t("无法复制代码，请选择正文后复制。")}</p>}
    {copyStatus === "copied" && <p className="answer-code-status" role="status">{t("已复制")}</p>}
    {submittedRequest && <p className="answer-code-status" role="status">{t("已提交到用户终端")}</p>}
  </div>;
}
