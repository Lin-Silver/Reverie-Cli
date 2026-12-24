import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useI18n } from "./i18n";
import type { UserQuestion } from "./generated/core-types";
import "./user-question.css";

export type UserInputRequest = UserQuestion & {
  project_root: string;
  session_id: string;
  run_id: string;
  assistant_id?: "aio";
};
type QuestionSubmissionState = { phase: "ready" | "settled"; error: string }
  | { phase: "pending"; error: string; intent?: { owner: string; kind: "answer" | "cancel" } };

function createQuestionSubmission() {
  let state: QuestionSubmissionState = { phase: "ready", error: "" };
  const listeners = new Set<() => void>();
  return {
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    set(next: QuestionSubmissionState) {
      state = next;
      for (const listener of listeners) listener();
    },
  };
}

export type UserQuestionDraft = {
  selected: number[];
  custom: boolean;
  text: string;
  submission?: ReturnType<typeof createQuestionSubmission>;
};

export function UserQuestionPanel({ question, resolve, drafts, onKeyboardCancel }: {
  question: UserInputRequest;
  resolve: (answer: string | undefined, cancelled: boolean, selectedOptionId?: string) => Promise<void>;
  drafts?: Map<string, UserQuestionDraft>;
  onKeyboardCancel?: (button: HTMLButtonElement, result: Promise<boolean>) => void;
}) {
  const { t } = useI18n();
  const saved = drafts?.get(question.question_id);
  const [selected, setSelected] = useState<number[]>(question.option_ids ? [] : saved?.selected ?? []);
  const [custom, setCustom] = useState(saved?.custom ?? question.options.length === 0);
  const [text, setText] = useState(saved?.text ?? "");
  // The panel unmounts when switching conversations, but its IPC request does not.
  const [submission] = useState(() => saved?.submission ?? createQuestionSubmission());
  const submissionState = useSyncExternalStore(submission.subscribe, submission.getSnapshot);
  const { phase, error } = submissionState;
  const owner = JSON.stringify([question.project_root, question.session_id, question.run_id, question.assistant_id, question.question_id]);
  const pendingKind = submissionState.phase === "pending" && submissionState.intent?.owner === owner
    ? submissionState.intent.kind : undefined;
  const locked = phase !== "ready";
  const [keepCancelFocus, setKeepCancelFocus] = useState(false);
  const keyboardCancel = useRef(false);
  const submitButton = useRef<HTMLButtonElement>(null);
  const [keepSubmitFocus, setKeepSubmitFocus] = useState(false);
  const focusedSubmitPending = !question.option_ids && phase === "pending" && keepSubmitFocus;
  useEffect(() => {
    if (submission.getSnapshot().phase !== "settled") {
      drafts?.set(question.question_id, { selected, custom, text, submission });
    }
  }, [drafts, question.question_id, selected, custom, text, submission]);
  const answer = custom ? text : selected.map(index => question.options[index]).join("\n");
  const submit = async (cancelled = false) => {
    if (submission.getSnapshot().phase !== "ready" || !cancelled && !answer.trim()) return false;
    submission.set({ phase: "pending", error: "", intent: { owner, kind: cancelled ? "cancel" : "answer" } });
    const optionId = !cancelled && !custom && !question.multiple && selected.length === 1
      ? question.option_ids?.[selected[0]] : undefined;
    try {
      await (optionId ? resolve(answer, false, optionId) : resolve(cancelled ? undefined : answer, cancelled));
      if (drafts?.get(question.question_id)?.submission === submission) drafts?.delete(question.question_id);
      submission.set({ phase: "settled", error: "" });
      return true;
    } catch (error) {
      submission.set({ phase: "ready", error: error instanceof Error ? error.message : String(error) });
      return false;
    }
  };
  return <form className="approval-panel user-question-panel" aria-label={t("Reverie 需要回答")} onSubmit={event => {
    event.preventDefault();
    // A focused ordinary Submit stays the retry target while its single reply is pending.
    const keepFocus = !question.option_ids && submission.getSnapshot().phase === "ready"
      && !!answer.trim() && document.activeElement === submitButton.current;
    if (keepFocus) setKeepSubmitFocus(true);
    const result = submit();
    if (keepFocus) void result.finally(() => setKeepSubmitFocus(false));
  }}>
    <h3>{question.question}</h3>
    {question.reason&&<details className="user-question-details" open={Boolean(question.option_ids)}><summary>{t("确认详情")}</summary><pre>{question.reason}</pre></details>}
    <div className="user-question-options" role={question.multiple ? "group" : "radiogroup"} aria-label={question.question}>
      {question.options.map((option, index) => <label key={index}>
        <input type={question.multiple ? "checkbox" : "radio"} name={`question-${question.question_id}`} checked={!custom && selected.includes(index)} disabled={locked} onChange={() => {
          setCustom(false);
          setSelected(current => question.multiple ? current.includes(index) ? current.filter(item => item !== index) : [...current, index].sort((a,b) => a-b) : [index]);
        }} />
        <span>{index + 1}. {option}</span>
      </label>)}
      <label>
        <input type="radio" name={`question-${question.question_id}`} checked={custom} disabled={locked} onChange={() => { setCustom(true); setSelected([]); }} />
        <span>{question.options.length + 1}. {t("自定义回答")}</span>
      </label>
    </div>
    {custom && <textarea aria-label={t("自定义回答")} rows={3} value={text} disabled={locked} onChange={event => setText(event.target.value)} autoFocus={!locked} />}
    {phase === "pending" && pendingKind !== "answer" && <div className="composer-status" role="status">
      {t(pendingKind === "cancel" ? "正在取消询问…" : "正在处理询问…")}
    </div>}
    {error && <div className="composer-error" role="alert">{error}</div>}
    <div className="approval-actions">
      <button
        type="button"
        className="secondary-button"
        disabled={locked && !keepCancelFocus}
        aria-disabled={locked || undefined}
        aria-busy={phase === "pending" && keepCancelFocus || undefined}
        onClick={event => {
          if (submission.getSnapshot().phase !== "ready") return;
          // Disabling the focused native button would drop Chromium focus to
          // the document while the user's explicit cancellation is pending.
          const focused = document.activeElement === event.currentTarget;
          const fromKeyboard = keyboardCancel.current && event.detail === 0 && focused;
          keyboardCancel.current = false;
          setKeepCancelFocus(focused);
          const result = submit(true);
          if (fromKeyboard) onKeyboardCancel?.(event.currentTarget, result);
          void result.finally(() => setKeepCancelFocus(false));
        }}
        onPointerDown={() => { keyboardCancel.current = false; }}
        onBlur={() => { keyboardCancel.current = false; setKeepCancelFocus(false); }}
        onKeyDown={event => {
          const activationKey = event.key === "Enter" || event.key === " ";
          keyboardCancel.current = activationKey && !locked && !event.nativeEvent.isComposing && event.keyCode !== 229;
          if (activationKey && !keyboardCancel.current) event.preventDefault();
        }}
      >{t("取消询问")}</button>
      <button type="submit" ref={submitButton} className="primary-button"
        disabled={(locked && !focusedSubmitPending) || !answer.trim()}
        aria-disabled={focusedSubmitPending || undefined} aria-busy={focusedSubmitPending || undefined}
        onBlur={() => setKeepSubmitFocus(false)}
      >{t(pendingKind === "answer" ? "正在提交回答…" : "提交回答")}</button>
    </div>
  </form>;
}
