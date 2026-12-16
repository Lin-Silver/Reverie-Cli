import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { CorePayload } from "./core-protocol";
import type { ImageModelSourcesState, MediaConfigurationState, MediaConnectionState, MediaSection } from "./types";
import { useDialogFocus } from "./dialog-focus";
import { useI18n } from "./i18n";
import "./media-settings.css";

type Catalogues = Partial<Record<MediaSection, ImageModelSourcesState>>;
type Edit = CorePayload<"setMediaConfig">;

function MigrationMessage({ media, busy, close, retry }: { media: MediaConfigurationState; busy: boolean; close: () => void; retry: () => void }) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDivElement>(null);
  useDialogFocus(dialog, busy ? undefined : close);
  return <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget && !busy) close(); }}>
    <div ref={dialog} className="form-modal media-migration-message" role="dialog" aria-modal="true" aria-labelledby="media-migration-title" tabIndex={-1}>
      <header className="form-modal-header"><div><h2 id="media-migration-title">{t("媒体配置兼容性")}</h2>
      <p>{t("兼容配置会在启动时自动转换并保留原字节备份。以下诊断来自内核；不兼容连接保持禁用。")}</p></div></header>
      <div className="media-migration-body">
      <pre>{JSON.stringify(media.diagnostics, null, 2)}</pre>
      <p>{t(media.migration.required ? "重试将按当前配置摘要执行兼容转换，不会请求模型服务。" : "当前配置已转换。重新检查不会启用不兼容连接，也不会请求模型服务。")}</p>
      </div>
      <footer className="form-modal-footer"><button type="button" className="secondary-button" autoFocus disabled={busy} onClick={close}>{t("关闭")}</button>
        <button type="button" className="primary-button" disabled={busy} onClick={retry}>{t(media.migration.required ? "确认并重试兼容迁移" : "重新检查兼容配置")}</button></footer>
    </div>
  </div>;
}

function Connection({ section, configuration, digest, catalogue, busy, active, refreshing, stopping, stop, save, refresh, select }: {
  section: MediaSection; configuration: MediaConnectionState; digest: string; catalogue?: ImageModelSourcesState; busy: boolean; active: boolean;
  refreshing: boolean; stopping: boolean; stop: () => void;
  save: (section: MediaSection, patch: Edit["patch"], clearFields?: Edit["clearFields"]) => Promise<boolean>;
  refresh: (section: MediaSection) => void; select: (section: MediaSection, source: string, modelId: string) => void;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState(configuration);
  const [keyMode, setKeyMode] = useState("keep");
  const [secret, setSecret] = useState("");
  const encoded = JSON.stringify(configuration);
  useEffect(() => { setDraft(JSON.parse(encoded)); setKeyMode("keep"); setSecret(""); }, [encoded]);
  const dirty = JSON.stringify(draft) !== encoded || keyMode !== "keep";
  const image = section === "text_to_image";
  const field = (name: keyof MediaConnectionState, value: string | boolean) => setDraft(current => ({ ...current, [name]: value }));
  return <section className="media-connection" role="tabpanel" id={section + "-panel"} aria-labelledby={section + "-tab"} hidden={!active} inert={!active}>
    <form onSubmit={event => {
      event.preventDefault();
      const patch: Edit["patch"] = { enabled: draft.enabled, api_format: draft.api_format, base_url: draft.base_url, api_key_env: draft.api_key_env, default_model: draft.default_model };
      if (keyMode === "replace") patch.api_key = secret;
      void save(section, patch, keyMode === "clear" ? ["api_key"] : undefined).then(saved => { if (saved) { setSecret(""); setKeyMode("keep"); } });
    }}><fieldset disabled={busy}>
      <label className="media-enabled"><input type="checkbox" checked={draft.enabled} onChange={event => field("enabled", event.target.checked)} />{t("启用连接")}</label>
      <div className="media-fields form-grid">
        <label>{t("请求格式")}<select value={draft.api_format} onChange={event => field("api_format", event.target.value)}><option value="openai">OpenAI compatible</option>{!image && <option value="agnes">Agnes</option>}</select></label>
        <label>{t("基础 URL")}<input value={draft.base_url} autoComplete="off" spellCheck={false} onChange={event => field("base_url", event.target.value)} /></label>
        <label>{t("默认模型")}<input value={draft.default_model} autoComplete="off" spellCheck={false} onChange={event => field("default_model", event.target.value)} /></label>
        <label>{t("环境变量名称")}<input value={draft.api_key_env} autoComplete="off" spellCheck={false} placeholder="OPENAI_API_KEY" onChange={event => field("api_key_env", event.target.value)} /></label>
        <label>{t("密钥操作")}<select value={keyMode} onChange={event => { setKeyMode(event.target.value); setSecret(""); }}><option value="keep">{t("保留已保存密钥")}</option><option value="replace">{t("替换密钥")}</option><option value="clear">{t("清空已保存密钥")}</option></select></label>
        {keyMode === "replace" && <label>{t("新 API 密钥")}<input type="password" value={secret} autoComplete="off" spellCheck={false} onChange={event => setSecret(event.target.value)} /></label>}
      </div>
      <p className="setting-hint">{t(configuration.has_api_key ? "已保存密钥，内容不回显。" : "未保存直接密钥。")}{" "}{t("仅保存环境变量名，运行时读取；空白密钥不会清除旧值。")}</p>
      {keyMode === "clear" && <p className="setting-hint">{t("保存后将清除直接密钥，环境变量引用保持当前输入。")}</p>}
      <button type="submit" className="primary-button small" disabled={!dirty || !digest || keyMode === "replace" && !secret}>{t("保存连接")}</button>
    </fieldset></form>
    <div className="section-heading"><div><h3>{t("模型目录")}</h3><p>{t("目录仅表示提供商元数据，不代表生成能力已经验证。")}</p></div><div className="media-actions"><button type="button" className="secondary-button small" disabled={busy || dirty} onClick={() => refresh(section)}>{t("刷新目录")}</button>{refreshing && <button type="button" className="secondary-button small" disabled={stopping} onClick={stop}>{t("停止刷新")}</button>}</div></div>
    {dirty && <p className="setting-hint">{t("先保存连接更改，再刷新目录或选择模型。")}</p>}
    <div className="settings-model-grid">{catalogue?.sources.flatMap(source => source.models.map(model => <div className="settings-model-card" key={source.id + ":" + model.id}>
      <button type="button" className="model-card-main" aria-label={t("选择模型") + " " + model.id} aria-pressed={source.selected_model_id === model.id} disabled={busy || dirty} onClick={() => select(section, source.id, model.id)}><strong>{model.display_name}</strong><span>{model.id}</span></button>
    </div>))}</div>
    {!catalogue?.sources.some(source => source.models.length) && <p className="setting-hint">{t("当前没有缓存模型。可以保存默认模型，或显式刷新已配置连接的目录。")}</p>}
  </section>;
}

export function MediaSettings({ projectRoot }: { projectRoot: string }) {
  const { t } = useI18n();
  const [media, setMedia] = useState<MediaConfigurationState | null>(null);
  const [catalogues, setCatalogues] = useState<Catalogues>({});
  const [section, setSection] = useState<MediaSection>("text_to_image");
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [message, setMessage] = useState(false);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [refreshOperation, setRefreshOperation] = useState<{ section: MediaSection; id: string; stopping: boolean } | null>(null);
  const refreshId = useRef<string | null>(null);
  const shownDiagnostics = useRef("");
  const alive = useRef(true);
  const readSettings = useCallback(async () => {
    const response = await window.reverie.request("listSettings", { projectRoot });
    if (!response.settings.media) throw Error("当前内核未提供媒体配置接口。");
    if (alive.current) setMedia(response.settings.media);
    return response.settings.media;
  }, [projectRoot]);
  const readCatalogue = useCallback(async (kind: MediaSection) => {
    const value = kind === "text_to_image" ? (await window.reverie.request("getImageModelSources", { projectRoot })).imageModels : (await window.reverie.request("getVideoModelSources", { projectRoot })).videoModels;
    if (alive.current) setCatalogues(current => ({ ...current, [kind]: value }));
  }, [projectRoot]);
  const reload = useCallback(async () => {
    setBusy("load"); setError(""); setNotice("");
    try { await readSettings(); if (alive.current) setReloadVersion(value => value + 1); await Promise.all([readCatalogue("text_to_image"), readCatalogue("text_to_video")]); }
    catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { if (alive.current) setBusy(""); }
  }, [readSettings, readCatalogue]);
  useEffect(() => { alive.current = true; void reload(); return () => { alive.current = false; }; }, [reload]);
  useEffect(() => {
    if (!media?.diagnostics.length) return;
    const encoded = JSON.stringify(media.diagnostics);
    if (shownDiagnostics.current !== encoded) { shownDiagnostics.current = encoded; setMessage(true); }
  }, [media]);
  const save = async (kind: MediaSection, patch: Edit["patch"], clearFields?: Edit["clearFields"]) => {
    if (!media || busy) return false;
    setBusy("save"); setError(""); setNotice("");
    try {
      const response = await window.reverie.request("setMediaConfig", { projectRoot, section: kind, patch, expectedDigest: media.migration.config_digest, ...(clearFields ? { clearFields } : {}) });
      if (!alive.current) return false;
      if (!response.settings.media) throw Error("当前内核未提供媒体配置接口。");
      setMedia(response.settings.media); setNotice(t("媒体连接已保存。"));
      setCatalogues(current => ({ ...current, [kind]: undefined }));
      try { await readCatalogue(kind); } catch (failure) { if (alive.current) setError(t("配置已提交，但重新读取目录失败：") + String(failure)); }
      return true;
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); return false; }
    finally { if (alive.current) setBusy(""); }
  };
  const refresh = async (kind: MediaSection) => {
    if (busy) return;
    const operationId = crypto.randomUUID();
    refreshId.current = operationId;
    setRefreshOperation({ section: kind, id: operationId, stopping: false });
    setBusy("refresh"); setError(""); setNotice("");
    try {
      const response = kind === "text_to_image" ? await window.reverie.request("refreshImageModelSources", { projectRoot, operationId }) : await window.reverie.request("refreshVideoModelSources", { projectRoot, operationId });
      if (!alive.current) return;
      setCatalogues(current => ({ ...current, [kind]: "imageModels" in response ? response.imageModels : response.videoModels }));
      if (response.catalog_error) setError(response.catalog_error);
      if (response.cancelled) setNotice(t(kind === "text_to_image" ? "图片目录刷新已取消。" : "视频目录刷新已取消。"));
      await readSettings();
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { refreshId.current = null; if (alive.current) { setRefreshOperation(null); setBusy(""); } }
  };
  const stopRefresh = async () => {
    if (!refreshOperation || refreshOperation.stopping) return;
    const operationId = refreshOperation.id;
    setRefreshOperation(current => current?.id === operationId ? { ...current, stopping: true } : current);
    try { await window.reverie.request("stopMediaModelRefresh", { projectRoot, operationId }); }
    catch (failure) {
      if (alive.current && refreshId.current === operationId) {
        setError(String(failure instanceof Error ? failure.message : failure));
        setRefreshOperation(current => current?.id === operationId ? { ...current, stopping: false } : current);
      }
    }
  };
  const select = async (kind: MediaSection, source: string, modelId: string) => {
    if (!media || busy) return;
    setBusy("select"); setError(""); setNotice("");
    try {
      const payload = { projectRoot, source, modelId, expectedDigest: media.migration.config_digest };
      const response = kind === "text_to_image" ? await window.reverie.request("selectImageModel", payload) : await window.reverie.request("selectVideoModel", payload);
      if (!alive.current) return;
      setCatalogues(current => ({ ...current, [kind]: "imageModels" in response ? response.imageModels : response.videoModels }));
      setNotice(t("默认媒体模型已保存。"));
      try { await readSettings(); } catch (failure) { if (alive.current) setError(t("配置已提交，但重新读取配置失败：") + String(failure)); }
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { if (alive.current) setBusy(""); }
  };
  const retry = async () => {
    if (!media || busy) return;
    setBusy("migration"); setError("");
    try {
      const response = await window.reverie.request("migrateMediaConfig", { projectRoot, expectedDigest: media.migration.config_digest, confirmed: true });
      if (!alive.current) return;
      if (!response.settings.media) throw Error("当前内核未提供媒体配置接口。");
      setMedia(response.settings.media); setMessage(false); setNotice(t(response.settings.media.diagnostics.length ? "兼容检查已完成，仍有需要处理的诊断。" : "媒体配置迁移已完成。"));
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { if (alive.current) setBusy(""); }
  };
  return <div className="media-settings">
    <div inert={message}>
      <p>{t("媒体连接使用当前全局或工作区默认配置；不会改写已保存对话。")}</p>
      {error && <p role="alert" className="persistent-error">{t(error)}</p>}
      {notice && <p role="status">{notice}</p>}
      {busy && <p role="status">{t(refreshOperation?.stopping ? "正在停止目录刷新，等待原请求结束…" : "正在处理媒体配置…")}</p>}
      <div className="media-actions"><button type="button" className="secondary-button small" disabled={!!busy} onClick={() => void reload()}>{t("重新读取配置")}</button>{!!media?.diagnostics.length && <button type="button" className="secondary-button small" disabled={!!busy} onClick={() => setMessage(true)}>{t("媒体配置兼容性")}</button>}</div>
      <p className="setting-hint">{t("重新读取配置会重置未保存输入。")}</p>
      {media && <><div className="provider-tabs media-tabs" role="tablist" aria-label={t("媒体连接")}>{(["text_to_image", "text_to_video"] as const).map(kind => <button type="button" role="tab" id={kind + "-tab"} aria-controls={kind + "-panel"} aria-selected={section === kind} tabIndex={section === kind ? 0 : -1} className={section === kind ? "active" : ""} disabled={!!busy} key={kind} onClick={() => setSection(kind)} onKeyDown={event => {
          if (event.nativeEvent.isComposing || event.keyCode === 229 || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
          event.preventDefault();
          const next = event.key === "Home" ? "text_to_image" : event.key === "End" ? "text_to_video" : kind === "text_to_image" ? "text_to_video" : "text_to_image";
          setSection(next); document.getElementById(next + "-tab")?.focus();
        }}>{t(kind === "text_to_image" ? "图片连接" : "视频连接")}</button>)}</div>
        {(["text_to_image", "text_to_video"] as const).map(kind => <Connection key={kind + ":" + reloadVersion} section={kind} configuration={media[kind]} digest={media.migration.config_digest} catalogue={catalogues[kind]} busy={!!busy} active={section === kind} refreshing={refreshOperation?.section === kind} stopping={!!refreshOperation?.stopping} stop={() => void stopRefresh()} save={save} refresh={kind => void refresh(kind)} select={(...args) => void select(...args)} />)}</>}
    </div>
    {media && message && createPortal(<MigrationMessage media={media} busy={!!busy} close={() => setMessage(false)} retry={() => void retry()} />, document.body)}
  </div>;
}
