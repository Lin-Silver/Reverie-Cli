import type {UiLanguage} from "./i18n";
import type {useRecovery} from "./recovery-state";

type NoticeController = Pick<ReturnType<typeof useRecovery>, "owner" | "recovery" | "inspected" | "loading" | "pending">;

const notice: Record<UiLanguage, string> = {
  "zh-CN": "有恢复操作尚未结束。此页面不会自动重试。",
  "en-US": "A recovery is unfinished. This page won’t retry it automatically.",
};

export function RecoveryLedgerNotice({controller, language}: {controller: NoticeController; language: UiLanguage}) {
  const {owner, recovery, inspected, loading, pending} = controller;
  if (!inspected || loading || pending || recovery?.available !== true || recovery.session_id !== owner.sessionId) return null;
  // The owner-scoped summary includes journals outside the bounded detail list.
  const count = recovery.summary?.pending_journals;
  if (typeof count !== "number" || !Number.isSafeInteger(count) || count < 1) return null;
  return <p role="status">{notice[language]}</p>;
}
