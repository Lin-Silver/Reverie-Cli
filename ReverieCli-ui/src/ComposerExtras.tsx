import { createContext, useContext, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ArrowDown, ArrowUp, Copy, RefreshCw, X } from "lucide-react";
import type { ComposerAttachment } from "../electron/attachments";
import type { QueuedMessage } from "./execution-state";
import { useI18n } from "./i18n";
import { formatComposerAttachmentSize } from "./attachment-size";
import { attachmentOriginLabel, attachmentOriginHint } from "./attachment-origin";
import type { Goal } from "../electron/session-workspace";
import type { Preview } from "../electron/workbench";
import type { CommandRecord, SkillsState } from "./types";

type QueueEdit = Pick<QueuedMessage, "id" | "text" | "attachments">;

export interface InputControls {
  mode?: string;
  setMode?: (mode: string) => void;
  commands?: CommandRecord[];
  skills?: SkillsState;
  pinSkill?: (name: string) => Promise<boolean>;
  mentionError?: string;
  projectRoot: string;
  sessionId: string;
  assistantId?: 'aio';
  behavior: "queue" | "steer";
  setBehavior: (value: "queue" | "steer") => void;
  streaming: boolean;
  streamReady: boolean;
  streamSettingBusy: boolean;
  streamRequired: boolean;
  toggleStreaming: () => void;
  paste: () => void;
  moveAttachment: (index: number, direction: number) => void;
  retryAttachment: (item: ComposerAttachment, copy?: boolean) => void;
  closeMentions: () => void;
  error: string;
  status: string;
  retainTurnOnStop?: boolean;
  resumeVerification?: "checking" | "unverified";
  wstyle?: { output: string; busy: boolean; close: () => void };
  queue: QueuedMessage[];
  queuePaused: boolean;
  activeQueueId?: string;
  queueEdit?: QueueEdit;
  onQueueEdit?: (edit: QueueEdit | null) => void;
  editQueue: (index: number, text: string, attachments: ComposerAttachment[]) => boolean;
  moveQueue: (index: number, direction: number) => void;
  deleteQueue: (index: number) => void;
  resumeQueue: () => void;
  forceStop: () => void;
  vision: boolean | undefined;
  running: boolean;
  approval: boolean;
  sessionStates: Record<string, string>;
  steer: () => void;
}
export const InputContext = createContext<InputControls | null>(null);
export const useInputControls = () => useContext(InputContext);

export function GoalSummary() {
  const controls=useInputControls();const {t}=useI18n();const [goal,setGoal]=useState<Goal|null>(null);const [error,setError]=useState("");
  useEffect(()=>{
    let active=true,generation=0;
    setGoal(null);setError("");
    const refresh=()=>{
      if(!controls?.sessionId || !window.reverie.workbench)return;
      // Same-owner refreshes may resolve in a different order from their events.
      const read=++generation;
      void window.reverie.workbench("goal",{projectRoot:controls.projectRoot,sessionId:controls.sessionId}).then(value=>{
        if(active&&read===generation){setGoal((value as {goal:Goal|null}).goal);setError("");}
      }).catch(e=>{if(active&&read===generation)setError(String(e));});
    };
    refresh();
    window.addEventListener("reverie:goal-changed",refresh);
    return()=>{active=false;window.removeEventListener("reverie:goal-changed",refresh);};
  },[controls?.projectRoot,controls?.sessionId]);
  if(!goal && !error)return null;
  return <div className="goal-summary">{error?<span role="alert">{error}</span>:<><strong>{goal!.title}</strong>{goal!.steps.length>0 && <span>{goal!.steps.filter(step=>step.state==="verified").length}/{goal!.steps.length} {t("验证通过")}</span>}<small>{goal!.steps.find(step=>step.state!=="verified")?.text}</small></>}<button type="button" onClick={()=>window.dispatchEvent(new CustomEvent("reverie:workbench",{detail:{tab:"session",sessionTab:"goal"}}))}>{t("目标与计划")}</button></div>;
}

export function QueueStrip() {
  const controls = useInputControls();
  const { t } = useI18n();
  const [editing, showEditing] = useState<QueueEdit | null>(() => controls?.queueEdit ?? null);
  const editingId = editing?.id;
  const setEditing = (edit: QueueEdit | null) => {
    controls?.onQueueEdit?.(edit);
    showEditing(edit);
  };
  if (!controls?.queue.length) return null;
  const { queue, activeQueueId, queuePaused } = controls;
  const save = () => {
    if (!editing) return;
    const index = queue.findIndex(item => item.id === editing.id);
    if (index >= 0 && controls.editQueue(index, editing.text, editing.attachments)) setEditing(null);
  };
  return <section className="queue-strip" aria-label={t("下一轮消息")}>
    <header>
      <strong>{t("下一轮消息")} · {queue.length}</strong>
      <span>{queuePaused ? t("队列已暂停") : editingId === queue[0].id ? t("保存或取消编辑后继续") : t("当前轮结束后执行")}</span>
      {queuePaused && <button type="button" onClick={controls.resumeQueue}>{t("继续队列")}</button>}
    </header>
    {queue.map((item, index) => {
      const active = item.id === activeQueueId;
      return <div className="queue-row" key={item.id}>
        <button type="button" className="queue-summary" disabled={active || !!editing} onClick={() => setEditing({ id: item.id, text: item.text, attachments: item.attachments })} title={`${item.projectRoot}\n${item.sessionId}`}>{item.text || t("纯附件消息")}<small>{item.attachments.map(a => a.name).join(" · ")}</small></button>
        <button type="button" aria-label={t("上移排队消息")} disabled={active || !index || queue[index - 1].id === activeQueueId} onClick={() => controls.moveQueue(index, -1)}><ArrowUp size={14} /></button>
        <button type="button" aria-label={t("下移排队消息")} disabled={active || index === queue.length - 1} onClick={() => controls.moveQueue(index, 1)}><ArrowDown size={14} /></button>
        <button type="button" aria-label={t("删除排队消息")} disabled={active || item.id === editingId} onClick={() => controls.deleteQueue(index)}><X size={14} /></button>
      </div>;
    })}
    {editing && <div className="queue-editor">
      <textarea autoFocus aria-label={t("编辑排队消息")} value={editing.text} onChange={event => setEditing({ ...editing, text: event.target.value })} onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); setEditing(null); } }} />
      {editing.attachments.map((item, index) => <button type="button" key={item.id || item.relativePath} onClick={() => setEditing({ ...editing, attachments: editing.attachments.filter((_, i) => i !== index) })}>{item.name} ×</button>)}
      <button type="button" disabled={!editing.text.trim() && !editing.attachments.length} onClick={save}>{t("保存")}</button>
      <button type="button" onClick={() => setEditing(null)}>{t("取消")}</button>
    </div>}
  </section>;
}

type AttachmentCardsProps = { items: ComposerAttachment[]; remove: (item: ComposerAttachment) => void };

export function AttachmentCards(props: AttachmentCardsProps) {
  const controls = useInputControls();
  // Preview state and its pending reads belong to the conversation that opened it.
  const owner = JSON.stringify([controls?.projectRoot, controls?.sessionId, controls?.assistantId]);
  return <OwnedAttachmentCards key={owner} {...props} controls={controls} />;
}

function OwnedAttachmentCards({ items, remove, controls }: AttachmentCardsProps & { controls: InputControls | null }) {
  const { t } = useI18n();
  const [previewSelection, setPreview] = useState<ComposerAttachment | null>(null);
  // A same-session draft can also replace or remove attachments while a read is
  // pending. Keep only a preview of its original, still-present attachment.
  const currentPreviewItem = previewSelection && items.find(item =>
    (item.id || undefined) === (previewSelection.id || undefined) &&
    item.relativePath === previewSelection.relativePath && item.sourcePath === previewSelection.sourcePath &&
    item.kind === previewSelection.kind && item.version === previewSelection.version
  );
  // Keep the original preview/read lifetime, but describe the current receipt.
  const preview = currentPreviewItem ? previewSelection : null;
  useEffect(() => { if (previewSelection && !preview) setPreview(null); }, [previewSelection, preview]);
  const [previewImage, setPreviewImage] = useState<Preview | null>(null);
  const [previewError, setPreviewError] = useState("");
  const [previewLoading, setPreviewLoading] = useState(false);
  const dialog = useRef<HTMLElement>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const [dragIndex, setDragIndex] = useState(-1);
  const previewOpen = Boolean(preview);
  useEffect(() => {
    if (!previewOpen) return;
    const surface = dialog.current;
    surface?.querySelector<HTMLButtonElement>("button")?.focus();
    return () => {
      const active = surface?.ownerDocument.activeElement;
      if (opener.current?.isConnected && (!active || active === surface?.ownerDocument.body || surface?.contains(active))) opener.current.focus();
    };
  }, [previewOpen]);
  useEffect(() => {
    let active = true;
    setPreviewImage(null); setPreviewError(""); setPreviewLoading(false);
    if (!preview?.thumbnail || !controls?.projectRoot || !window.reverie.workbench) return;
    setPreviewLoading(true);
    void window.reverie.workbench("preview", { projectRoot: controls.projectRoot, file: preview.relativePath }).then(value => {
      if (!active) return;
      if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(t("图片无法显示"));
      const image = value as Preview;
      if (preview.kind === "copy" && preview.version && image.version !== preview.version) throw new Error(t("保留导入版本") + ": " + t("请重新导入附件"));
      // Do not pair a retained thumbnail with a new non-image/empty readback.
      // Only the ordinary image metadata and URI form returned by the preview
      // reader are accepted; this is not a byte-decoding or digest check.
      if (image.kind !== "image" || typeof image.version !== "string" || !image.version.trim() ||
          typeof image.url !== "string" || !/^data:image\/(?:png|jpeg|webp|gif|bmp);base64,[A-Za-z0-9+/]/.test(image.url)) throw new Error(t("图片无法显示"));
      setPreviewImage(image); setPreviewLoading(false);
    }).catch(error => { if (active) { setPreviewError(String(error)); setPreviewLoading(false); } });
    return () => { active = false; };
  }, [preview, controls?.projectRoot, t]);
  if (!items.length) return null;
  return <>
    <div className="attachment-strip" aria-label={t("待发送附件")}>
      {items.map((item, index) => <div className={`attachment-card ${item.status === "failed" || item.status === "cancelled" ? "failed" : ""}`} key={item.id || item.relativePath} draggable onDragStart={(event) => { event.stopPropagation(); setDragIndex(index); }} onDragOver={event => event.preventDefault()} onDrop={event => { event.preventDefault(); event.stopPropagation(); if (dragIndex >= 0 && dragIndex !== index) controls?.moveAttachment(dragIndex, index - dragIndex); setDragIndex(-1); }}>
        <button className="attachment-preview" type="button" onClick={event => { opener.current = event.currentTarget; setPreview(item); }} title={item.relativePath || item.sourcePath}>
          {item.thumbnail && <img src={item.thumbnail} alt={item.name} />}
          <span><strong>{item.name}</strong><small>{t(attachmentOriginLabel(item))} · {formatComposerAttachmentSize(item) ?? t("未知")}{item.width ? ` · ${item.width}×${item.height}` : ""}</small><small className="attachment-path">{item.relativePath || item.sourcePath}</small>
            {(item.status === "failed" || item.status === "cancelled") && <small>{t(item.status === "failed" ? "失败" : "已取消")}</small>}
          </span>
        </button>
        {item.status === "pending" && <span role="status">{t("正在导入")}</span>}
        {item.error && <div role="alert" className="persistent-error">{item.error}</div>}
        <div className="attachment-actions">
          <button type="button" aria-label={t("上移附件")} disabled={!index} onClick={() => controls?.moveAttachment(index, -1)}><ArrowUp size={12} /></button>
          <button type="button" aria-label={t("下移附件")} disabled={index === items.length - 1} onClick={() => controls?.moveAttachment(index, 1)}><ArrowDown size={12} /></button>
          {item.kind === "reference" && <button type="button" aria-label={t("固定为附件副本")} onClick={() => controls?.retryAttachment(item, true)}><Copy size={12} /></button>}
          {item.status === "failed" || item.status === "cancelled" ? <button type="button" aria-label={t("重试附件")} onClick={() => controls?.retryAttachment(item)}><RefreshCw size={12} /></button> : null}
          <button type="button" aria-label={t("attachment.remove", { name: item.name })} onClick={() => remove(item)}><X size={12} /></button>
        </div>
      </div>)}
    </div>
    {preview && createPortal(<div className="modal-backdrop" onClick={() => setPreview(null)}><section ref={dialog} className="modal attachment-dialog" role="dialog" aria-modal="true" aria-label={t("附件预览")} onClick={event => event.stopPropagation()} onKeyDown={event => {
      if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setPreview(null); }
      if (event.key === "Tab") {
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
        const target = event.shiftKey ? buttons[buttons.length - 1] : buttons[0];
        if (document.activeElement === (event.shiftKey ? buttons[0] : buttons[buttons.length - 1])) { event.preventDefault(); target?.focus(); }
      }
    }}>
      <header><strong>{preview.name}</strong><button autoFocus type="button" className="icon-button" aria-label={t("关闭")} onClick={() => setPreview(null)}><X size={16} /></button></header>
      {previewLoading && <p role="status">{t("正在加载")}</p>}
      {previewError && <p className="persistent-error" role="alert">{previewError}</p>}
      {preview.thumbnail && !previewError && <img src={previewImage?.url || preview.thumbnail} alt={preview.name} />}
      <p>{preview.relativePath || preview.sourcePath}</p><p>{t(attachmentOriginHint(currentPreviewItem, !!previewError))}</p>
      {(previewImage?.version || preview.version) && <code>SHA256 {previewImage?.version || preview.version}</code>}
      <button type="button" className="secondary-button" onClick={() => { window.dispatchEvent(new CustomEvent("reverie:file-open", { detail: { path: preview.relativePath, line: preview.line } })); setPreview(null); }}>{t("打开文件预览")}</button>
    </section></div>, document.body)}
  </>;
}
