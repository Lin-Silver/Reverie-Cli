import { useEffect, useRef, useState } from "react";
import { useI18n } from "./i18n";

const FRAME = 240;
export function avatarCrop(width: number, height: number, zoom: number, x: number, y: number) {
  const scale = Math.max(FRAME / width, FRAME / height) * zoom;
  const limitX = Math.max(0, (width * scale - FRAME) / 2);
  const limitY = Math.max(0, (height * scale - FRAME) / 2);
  const offsetX = Math.max(-limitX, Math.min(limitX, x));
  const offsetY = Math.max(-limitY, Math.min(limitY, y));
  const size = FRAME / scale;
  return { scale, limitX, limitY, offsetX, offsetY, size,
    sx: (width - size) / 2 - offsetX / scale, sy: (height - size) / 2 - offsetY / scale };
}

const avatarNameSegments = new Intl.Segmenter(undefined, { granularity: "grapheme" });
export function UserAvatar({ name, url }: { name: string; url: string }) {
  return <div className="message-avatar user-avatar">{url ? <img src={url} alt="" /> : avatarNameSegments.segment(name).containing(0)?.segment}</div>;
}

export function AvatarEditor({ name, url, save }: { name: string; url: string; save: (url: string) => Promise<boolean> }) {
  const { t } = useI18n();
  const input = useRef<HTMLInputElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const drag = useRef<{ x: number; y: number; ox: number; oy: number } | null>(null);
  const sequence = useRef(0);
  const saving = useRef(false);
  // This lock changes before React commits the loading state or crop dialog.
  const selectionPhase = useRef<"decoding" | "crop" | null>(null);
  const [picture, setPicture] = useState<HTMLImageElement | null>(null);
  const [zoom, setZoom] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [pending, setPending] = useState<"crop" | "remove" | null>(null);
  const crop = picture ? avatarCrop(picture.width, picture.height, zoom, offset.x, offset.y) : null;

  useEffect(() => {
    if (picture) dialog.current?.showModal();
    return () => { if (picture) URL.revokeObjectURL(picture.src); };
  }, [picture]);
  useEffect(() => () => { sequence.current += 1; }, []);

  const select = async (file?: File) => {
    if (!file || saving.current || selectionPhase.current !== null) return;
    const request = ++sequence.current;
    setError("");
    if (!/^image\/(png|jpeg|webp|gif)$/.test(file.type) || file.size > 20 * 1024 * 1024) {
      setError(t("请选择不超过 20 MB 的 PNG、JPEG、WebP 或 GIF 图片"));
      return;
    }
    selectionPhase.current = "decoding";
    setLoading(true);
    let source: string | undefined;
    try {
      const imageSource = URL.createObjectURL(file);
      source = imageSource;
      const image = new Image();
      await new Promise<void>((resolve, reject) => {
        image.onload = () => resolve();
        image.onerror = () => reject(new Error(t("图片无法读取，请选择其他图片")));
        image.src = imageSource;
      });
      if (request !== sequence.current) { URL.revokeObjectURL(imageSource); return; }
      selectionPhase.current = "crop";
      setZoom(1); setOffset({ x: 0, y: 0 }); setPicture(image);
    } catch (cause) {
      if (source !== undefined) URL.revokeObjectURL(source);
      if (request === sequence.current) setError(String(cause instanceof Error ? cause.message : cause));
    } finally {
      if (request === sequence.current) {
        if (selectionPhase.current === "decoding") selectionPhase.current = null;
        setLoading(false);
      }
    }
  };

  const persist = async (nextUrl: string, action: "crop" | "remove") => {
    if (saving.current || selectionPhase.current !== (action === "crop" ? "crop" : null)) return false;
    saving.current = true;
    const request = sequence.current;
    setPending(action);
    setError("");
    try {
      if (!(await save(nextUrl))) throw new Error(t("设置未保存"));
      return request === sequence.current;
    } catch (cause) {
      if (request === sequence.current) setError(cause instanceof Error ? cause.message : String(cause));
      return false;
    } finally {
      saving.current = false;
      if (request === sequence.current) setPending(null);
    }
  };

  const discard = () => {
    if (!saving.current) {
      selectionPhase.current = null;
      drag.current = null;
      setPicture(null);
    }
  };

  const confirm = async () => {
    if (!picture || !crop || saving.current) return;
    try {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 256;
      const context = canvas.getContext("2d");
      if (!context) throw new Error(t("头像裁剪失败，请重试"));
      context.drawImage(picture, crop.sx, crop.sy, crop.size, crop.size, 0, 0, 256, 256);
      if (await persist(canvas.toDataURL("image/png"), "crop")) discard();
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
  };

  return <div className="avatar-settings">
    <UserAvatar name={name} url={url} />
    <input ref={input} type="file" accept="image/png,image/jpeg,image/webp,image/gif" hidden aria-label={t("选择头像图片")} onChange={event => { void select(event.target.files?.[0]); event.target.value = ""; }} />
    <button type="button" className="secondary-button" disabled={loading || picture !== null || pending !== null} aria-busy={loading || undefined} onClick={() => input.current?.click()}>{t(loading ? "正在读取图片" : "上传头像")}</button>
    {url && <button type="button" className="secondary-button" aria-disabled={loading || picture !== null || pending !== null || undefined} aria-busy={pending === "remove" || undefined} onClick={() => { void persist("", "remove"); }}>{t("移除头像")}</button>}
    {pending === "remove" && <p role="status">{t("正在保存设置…")}</p>}
    {error && !picture && <p role="alert">{error}</p>}
    {picture && crop && <dialog ref={dialog} className="avatar-dialog" aria-labelledby="avatar-crop-title" onCancel={event => { event.preventDefault(); discard(); }}>
      <h2 id="avatar-crop-title">{t("裁剪头像")}</h2>
      <p>{t("拖动图片选择区域，也可以使用下方滑块调整")}</p>
      <div className="avatar-crop-frame" onPointerDown={event => {
        if (saving.current) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX, y: event.clientY, ox: crop.offsetX, oy: crop.offsetY };
      }} onPointerMove={event => {
        if (!drag.current || saving.current) return;
        const next = avatarCrop(picture.width, picture.height, zoom, drag.current.ox + event.clientX - drag.current.x, drag.current.oy + event.clientY - drag.current.y);
        setOffset({ x: next.offsetX, y: next.offsetY });
      }} onPointerUp={() => { drag.current = null; }} onPointerCancel={() => { drag.current = null; }}>
        <img src={picture.src} alt={t("头像裁剪预览")} draggable={false} style={{ width: picture.width * crop.scale, height: picture.height * crop.scale, left: `calc(50% + ${crop.offsetX}px)`, top: `calc(50% + ${crop.offsetY}px)` }} />
        <span className="avatar-crop-grid" />
      </div>
      <label>{t("缩放")}<input type="range" min="1" max="4" step="0.01" value={zoom} disabled={pending === "crop"} onChange={event => {
        if (saving.current) return;
        const nextZoom = Number(event.target.value);
        const next = avatarCrop(picture.width, picture.height, nextZoom, crop.offsetX, crop.offsetY);
        setZoom(nextZoom); setOffset({ x: next.offsetX, y: next.offsetY });
      }} /></label>
      <label>{t("水平位置")}<input type="range" min={-crop.limitX} max={crop.limitX} step="1" value={crop.offsetX} disabled={!crop.limitX || pending === "crop"} onChange={event => { if (!saving.current) setOffset(current => ({ ...current, x: Number(event.target.value) })); }} /></label>
      <label>{t("垂直位置")}<input type="range" min={-crop.limitY} max={crop.limitY} step="1" value={crop.offsetY} disabled={!crop.limitY || pending === "crop"} onChange={event => { if (!saving.current) setOffset(current => ({ ...current, y: Number(event.target.value) })); }} /></label>
      {error && <p role="alert">{error}</p>}
      {pending === "crop" && <p role="status">{t("正在保存设置…")}</p>}
      <div className="avatar-dialog-actions">
        <button type="button" className="secondary-button" aria-disabled={pending === "crop" || undefined} onClick={discard}>{t("取消")}</button>
        <button type="button" className="primary-button" aria-disabled={pending === "crop" || undefined} aria-busy={pending === "crop" || undefined} onClick={() => { void confirm(); }}>{t("保存头像")}</button>
      </div>
    </dialog>}
  </div>;
}
