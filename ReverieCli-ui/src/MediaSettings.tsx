import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { CorePayload } from "./core-protocol";
import type { ImageModelRecord, ImageModelSource, ImageModelSourcesState, MediaConfigurationState, MediaConnectionState, MediaSection } from "./types";
import { useDialogFocus } from "./dialog-focus";
import { useI18n } from "./i18n";
import "./media-settings.css";

type Catalogues = Partial<Record<MediaSection, ImageModelSourcesState>>;
type CatalogueReadError = { section: MediaSection; message: string };
type Edit = CorePayload<"setMediaConfig">;

const publicTextFields = ["base_url", "api_key_env", "default_model"] as const;
// Compare only the public connection contract. JSON member order and additional metadata
// are not configuration changes, and must not erase a sibling tab's draft.
function publicConnection(value: MediaConnectionState): MediaConnectionState {
  return { enabled: value.enabled, api_format: value.api_format, base_url: value.base_url,
    api_key_env: value.api_key_env, default_model: value.default_model, has_api_key: value.has_api_key };
}

function sameConnection(a: MediaConnectionState, b: MediaConnectionState): boolean {
  return a.enabled === b.enabled && a.api_format === b.api_format && a.has_api_key === b.has_api_key &&
    publicTextFields.every(field => a[field] === b[field]);
}

function hasPublicConnection(value: MediaConnectionState | undefined): value is MediaConnectionState {
  return !!value && typeof value.enabled === "boolean" && typeof value.api_format === "string" &&
    typeof value.has_api_key === "boolean" && publicTextFields.every(field => typeof value[field] === "string");
}

function hasReadableMediaConfiguration(media: MediaConfigurationState): boolean {
  return !!media && typeof media === "object" && !Array.isArray(media) &&
    hasPublicConnection(media.text_to_image) && hasPublicConnection(media.text_to_video) &&
    typeof media.migration?.config_digest === "string" && !!media.migration.config_digest &&
    typeof media.migration.required === "boolean" && Array.isArray(media.diagnostics);
}

const incompleteCatalogue = "媒体模型目录读取结果不完整，请重新读取配置。";
const isRecord = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

function catalogueFor(response: unknown, kind: MediaSection): unknown {
  return isRecord(response) ? response[kind === "text_to_image" ? "imageModels" : "videoModels"] : undefined;
}

// Check only the public catalogue fields used by the renderer and selection receipt.
// Older metadata fields can be omitted: the card already labels their origin as unconfirmed.
function hasRenderableCatalogue(value: unknown): value is ImageModelSourcesState {
  const sourceIds = new Set<string>();
  return isRecord(value) && typeof value.active_source === "string" &&
    (value.active_model === null || isRecord(value.active_model) &&
      typeof value.active_model.id === "string" && typeof value.active_model.source === "string" &&
      typeof value.active_model.display_name === "string") &&
    Array.isArray(value.sources) && value.sources.every(source => {
      if (!isRecord(source) || typeof source.id !== "string" || !source.id.trim() ||
          sourceIds.has(source.id) || typeof source.display_name !== "string" ||
          typeof source.selected_model_id !== "string" || !Array.isArray(source.models)) return false;
      sourceIds.add(source.id);
      // A provider/model pair must be unique. Repeated provider IDs or model IDs
      // within one provider make the selected card and its metadata ambiguous.
      const modelIds = new Set<string>();
      return source.models.every(model => {
        if (!isRecord(model) || typeof model.id !== "string" || !model.id.trim() ||
            modelIds.has(model.id) || typeof model.display_name !== "string") return false;
        modelIds.add(model.id);
        return true;
      });
    });
}

/** Native catalog_current only attests to a matching persisted connection key. */
function catalogueCacheStatus(source?: ImageModelSource): string {
  const current = source && "catalog_current" in source ? source.catalog_current : undefined;
  return current === true ? "目录缓存与连接匹配；实时状态未验证。" :
    current === false ? "未找到匹配的目录缓存；实时状态未验证。" :
    "目录缓存匹配状态未确认；实时状态未验证。";
}

function matchesCatalogueConnection(catalogue: ImageModelSourcesState, connection: MediaConnectionState): boolean {
  if (catalogue.active_source !== connection.api_format) return false;
  const source = catalogue.sources.find(item => item.id === catalogue.active_source);
  if (!connection.default_model) return catalogue.active_model === null && (!source || source.selected_model_id === "");
  return catalogue.active_model?.id === connection.default_model && catalogue.active_model.source === connection.api_format &&
    source?.active === true && source.selected_model_id === connection.default_model &&
    source.models.some(model => model.id === connection.default_model);
}

function matchesSavedConnection(media: MediaConfigurationState, section: MediaSection, expectedPublic: MediaConnectionState,
  patch: Edit["patch"], clearFields?: Edit["clearFields"]): boolean {
  if (!hasReadableMediaConfiguration(media)) return false;
  const connection = media[section];
  if (connection.enabled !== expectedPublic.enabled || connection.api_format !== expectedPublic.api_format) return false;
  // Validate the complete public receipt, not only the submitted fields. The Rust
  // inspection view trims public strings using Unicode White_Space.
  for (const field of publicTextFields) {
    const expected = clearFields?.includes(field) ? "" : expectedPublic[field];
    if (connection[field] !== expected.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "")) return false;
  }
  // Only the native public presence flag is inspected, never stored key contents.
  // An explicit nonempty replacement cannot be confirmed by a false presence flag.
  if (clearFields?.includes("api_key")) return connection.has_api_key === false;
  if (typeof patch.api_key === "string" && patch.api_key.length > 0) return connection.has_api_key === true;
  return connection.has_api_key === expectedPublic.has_api_key;
}

function MigrationMessage({ media, busy, error, retryBlocked, close, retry }: { media: MediaConfigurationState; busy: string; error: string; retryBlocked: boolean; close: () => void; retry: () => void }) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDivElement>(null);
  const migrating = busy === "migration";
  useDialogFocus(dialog, migrating ? undefined : close);
  return <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget && !migrating) close(); }}>
    <div ref={dialog} className="form-modal media-migration-message" role="dialog" aria-modal="true" aria-labelledby="media-migration-title" tabIndex={-1}>
      <header className="form-modal-header"><div><h2 id="media-migration-title">{t("媒体配置兼容性")}</h2>
      <p>{t("兼容配置会在启动时自动转换并保留原字节备份。以下诊断来自内核；不兼容连接保持禁用。")}</p></div></header>
      <div className="media-migration-body">
      {error && <p role="alert" className="persistent-error">{error}</p>}
      {retryBlocked && <p role="status" className="setting-hint">{t("结果未确认")}{" "}{t("重新读取配置会重置未保存输入。")}</p>}
      <pre>{JSON.stringify(media.diagnostics, null, 2)}</pre>
      {!retryBlocked && <p>{t(media.migration.required ? "重试将按当前配置摘要执行兼容转换，不会请求模型服务。" : "当前配置已转换。重新检查不会启用不兼容连接，也不会请求模型服务。")}</p>}
      </div>
      <footer className="form-modal-footer"><button type="button" className="secondary-button" autoFocus disabled={migrating} onClick={close}>{t("关闭")}</button>
        <button type="button" className="primary-button" disabled={!!busy || retryBlocked} onClick={retry}>{t(media.migration.required ? "确认并重试兼容迁移" : "重新检查兼容配置")}</button></footer>
    </div>
  </div>;
}

function catalogueOutputNotice(origin: unknown, declared: readonly string[], target: "image" | "video", english: boolean): string | undefined {
  if (origin !== "provider_catalog" || declared.includes(target)) return undefined;
  const media = target === "image" ? (english ? "image" : "图片") : (english ? "video" : "视频");
  if (!declared.length) return english
    ? "No recognized output types were returned; " + media + " generation is unconfirmed."
    : "目录未返回可识别的输出类型，无法确认是否支持" + media + "生成。";
  return english ? "The catalog does not list " + media + " output; this does not prove it is unsupported."
    : "目录未列出" + media + "输出，不代表模型不支持。";
}

function MediaModelCard({ source, model, target, disabled, select }: { source: ImageModelSource; model: ImageModelRecord; target: "image" | "video"; disabled: boolean; select: () => void }) {
  const { t, language } = useI18n();
  const detailsId = useId();
  const visibleModelName = model.display_name.trim();
  const accessibleModelName = visibleModelName && visibleModelName !== model.id ? visibleModelName + " (" + model.id + ")" : model.id;
  const origin = "metadata_source" in model ? model.metadata_source : undefined;
  const declaredOutputs = origin === "provider_catalog" && Array.isArray(model.output_modalities)
    ? [...new Set(model.output_modalities.filter(value => ["image", "video", "audio", "text"].includes(value)))]
    : [];
  const outputNotice = catalogueOutputNotice(origin, declaredOutputs, target, language === "en-US");
  // Native directory entries and manually configured defaults are metadata, not a generation test.
  return <div className="settings-model-card">
    <button type="button" className="model-card-main" aria-label={t("选择模型") + " " + accessibleModelName} aria-describedby={detailsId} aria-pressed={source.selected_model_id === model.id} disabled={disabled} onClick={select}><strong>{model.display_name}</strong><span>{model.id}</span></button>
    <div id={detailsId} className="tag-row">
      <span>{source.display_name}</span>
      <span>{t(origin === "configured_default" ? "手动配置的默认模型" : origin === "provider_catalog" ? "提供商目录条目" : "目录条目来源未确认")}</span>
      <span>{t("生成能力未验证")}</span>
      {declaredOutputs.length > 0 && <span>{t("提供商声明输出")}: {declaredOutputs.join(", ")}</span>}
      {outputNotice && <span>{outputNotice}</span>}
    </div>
  </div>;
}

function Connection({ section, configuration, digest, catalogue: receivedCatalogue, busy, active, refreshing, stopping, stop, save, refresh, select }: {
  section: MediaSection; configuration: MediaConnectionState; digest: string; catalogue?: ImageModelSourcesState; busy: boolean; active: boolean;
  refreshing: boolean; stopping: boolean; stop: () => void;
  save: (section: MediaSection, patch: Edit["patch"], expectedPublic: MediaConnectionState, clearFields?: Edit["clearFields"]) => Promise<MediaConnectionState | false>;
  refresh: (section: MediaSection) => void; select: (section: MediaSection, source: string, modelId: string) => void;
}) {
  const { t } = useI18n();
  // Configuration inspection and the passive directory read are separate snapshots.
  // A missing legacy selection is not a mismatch. Only explicit, comparable
  // identities on a native format can disprove that these snapshots belong together.
  const reported = receivedCatalogue?.active_model;
  const supported = (format: string) => format === "openai" || format === "agnes";
  const comparableSetting = configuration.api_format === "openai" || (section === "text_to_video" && configuration.api_format === "agnes");
  const mismatch = !!(reported?.id && receivedCatalogue && comparableSetting &&
    supported(receivedCatalogue.active_source) && (
      receivedCatalogue.active_source !== configuration.api_format ||
      (supported(reported.source) && reported.source !== receivedCatalogue.active_source) ||
      (!!configuration.default_model && reported.id !== configuration.default_model)
    ));
  const catalogue = mismatch ? undefined : receivedCatalogue;
  const [baseline, setBaseline] = useState(() => publicConnection(configuration));
  const [draft, setDraft] = useState(() => publicConnection(configuration));
  const [keyMode, setKeyMode] = useState("keep");
  const [secret, setSecret] = useState("");
  // Rust trims Unicode White_Space when inspecting public configuration.
  const replacementReady = keyMode !== "replace" || /\P{White_Space}/u.test(secret);
  const replacementBlank = keyMode === "replace" && secret.length > 0 && !replacementReady;
  const replacementHintId = useId();
  const dirty = !sameConnection(draft, baseline) || keyMode !== "keep";
  const conflicted = dirty && !sameConnection(configuration, baseline);
  useEffect(() => {
    // A clean tab follows the latest public configuration. A dirty tab keeps its own
    // baseline and cannot save stale fields over a genuinely changed connection.
    if (!dirty && !sameConnection(configuration, baseline)) {
      const current = publicConnection(configuration);
      setDraft(current);
      setBaseline(current);
    }
  }, [configuration, baseline, dirty]);
  const image = section === "text_to_image";
  const formatSupported = draft.api_format === "openai" || !image && draft.api_format === "agnes";
  const formatHintId = useId();
  const field = (name: keyof MediaConnectionState, value: string | boolean) => setDraft(current => ({ ...current, [name]: value }));
  return <section className="media-connection" role="tabpanel" id={section + "-panel"} aria-labelledby={section + "-tab"} hidden={!active} inert={!active}>
    <form onSubmit={event => {
      event.preventDefault();
      if (busy || !dirty || conflicted || !formatSupported || !digest || !replacementReady) return;
      // The public Base URL may be redacted by native inspection. Never submit
      // an unchanged public projection as a replacement for hidden raw settings.
      const patch: Edit["patch"] = {};
      if (draft.enabled !== baseline.enabled) patch.enabled = draft.enabled;
      if (draft.api_format !== baseline.api_format) patch.api_format = draft.api_format;
      for (const field of publicTextFields) {
        if (draft[field] !== baseline[field]) patch[field] = draft[field];
      }
      if (keyMode === "replace") patch.api_key = secret;
      // The complete expectation is used locally only; no omitted fields are sent.
      void save(section, patch, publicConnection(draft), keyMode === "clear" ? ["api_key"] : undefined).then(saved => {
        if (saved) {
          const confirmed = publicConnection(saved);
          setDraft(confirmed);
          setBaseline(confirmed);
          setSecret("");
          setKeyMode("keep");
        }
      });
    }}><fieldset disabled={busy}>
      <label className="media-enabled"><input type="checkbox" checked={draft.enabled} onChange={event => field("enabled", event.target.checked)} />{t("启用连接")}</label>
      <div className="media-fields form-grid">
        <label>{t("请求格式")}<select value={draft.api_format} aria-describedby={formatSupported ? undefined : formatHintId} onChange={event => field("api_format", event.target.value)}>
          {!formatSupported && <option value={draft.api_format} disabled>{t("不支持")} ({draft.api_format || t("未知")})</option>}
          <option value="openai">OpenAI compatible</option>{!image && <option value="agnes">Agnes</option>}</select></label>
        <label>{t("基础 URL")}<input value={draft.base_url} autoComplete="off" spellCheck={false} onChange={event => field("base_url", event.target.value)} /></label>
        <label>{t("默认模型")}<input value={draft.default_model} autoComplete="off" spellCheck={false} onChange={event => field("default_model", event.target.value)} /></label>
        <label>{t("环境变量名称")}<input value={draft.api_key_env} autoComplete="off" spellCheck={false} placeholder="OPENAI_API_KEY" onChange={event => field("api_key_env", event.target.value)} /></label>
        <label>{t("密钥操作")}<select value={keyMode} onChange={event => { setKeyMode(event.target.value); setSecret(""); }}><option value="keep">{t("保留已保存密钥")}</option><option value="replace">{t("替换密钥")}</option><option value="clear">{t("清空已保存密钥")}</option></select></label>
        {keyMode === "replace" && <label>{t("新 API 密钥")}<input type="password" value={secret} autoComplete="off" spellCheck={false} aria-invalid={replacementBlank} aria-describedby={replacementBlank ? replacementHintId : undefined} onChange={event => setSecret(event.target.value)} /></label>}
      </div>
      {replacementBlank && <p role="status" id={replacementHintId} className="setting-hint">{t("替换密钥时不能只输入空白字符。")}</p>}
      {!formatSupported && <p id={formatHintId} role="status" className="setting-hint">{t("当前请求格式不受此连接支持。请选择支持的格式后再保存。")}</p>}
      <p className="setting-hint">{t(configuration.has_api_key ? "已保存密钥，内容不回显。" : "未保存直接密钥。")}{" "}{t("仅保存环境变量名，运行时读取；空白密钥不会清除旧值。")}</p>
      {keyMode === "clear" && <p className="setting-hint">{t("保存后将清除直接密钥，环境变量引用保持当前输入。")}</p>}
      <button type="submit" className="primary-button small" disabled={!dirty || conflicted || !formatSupported || !digest || !replacementReady}>{t("保存连接")}</button>
    </fieldset></form>
    {configuration.enabled === false && <p role="status" className="setting-hint">{t(image ? "图片连接" : "视频连接")}: {t("已禁用")}</p>}
    <div className="section-heading"><div><h3>{t("模型目录")}</h3><p>{t("目录仅表示提供商元数据，不代表生成能力已经验证。")}</p></div><div className="media-actions"><button type="button" className="secondary-button small" disabled={busy || dirty || !formatSupported} onClick={() => refresh(section)}>{t("刷新目录")}</button>{refreshing && <button type="button" className="secondary-button small" disabled={stopping} onClick={stop}>{t("停止刷新")}</button>}</div></div>
    {conflicted && !busy && <p role="status" className="setting-hint">{t("存在冲突")}。{t("重新读取配置会重置未保存输入。")}</p>}
    {dirty && !conflicted && <p className="setting-hint">{t("先保存连接更改，再刷新目录或选择模型。")}</p>}
    {mismatch && <p role="status" className="setting-hint">{t("媒体模型目录与当前连接不一致，请重新读取配置。")}</p>}
    {catalogue && (catalogue.sources.length ? catalogue.sources.map(source =>
      <p key={source.id} className="setting-hint">{source.display_name}: {t(catalogueCacheStatus(source))}</p>) :
      <p className="setting-hint">{t(catalogueCacheStatus())}</p>)}
    <div className="settings-model-grid">{catalogue?.sources.flatMap(source => source.models.map(model =>
      <MediaModelCard key={JSON.stringify([source.id, model.id])} source={source} model={model} target={image ? "image" : "video"} disabled={busy || dirty || !formatSupported} select={() => select(section, source.id, model.id)} />))}</div>
    {catalogue && !catalogue.sources.some(source => source.models.length) && <p className="setting-hint">{t("当前目录未返回模型条目。可以保存默认模型，或显式刷新已配置连接的目录。")}</p>}
  </section>;
}

export function MediaSettings({ projectRoot }: { projectRoot: string }) {
  const { t } = useI18n();
  const [media, setMedia] = useState<MediaConfigurationState | null>(null);
  const [catalogues, setCatalogues] = useState<Catalogues>({});
  const [section, setSection] = useState<MediaSection>("text_to_image");
  const [busy, setBusy] = useState("");
  const [error, setError] = useState<string | CatalogueReadError[]>("");
  const [notice, setNotice] = useState("");
  const [message, setMessage] = useState(false);
  const [migrationReadbackUnknown, setMigrationReadbackUnknown] = useState(false);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [refreshOperation, setRefreshOperation] = useState<{ section: MediaSection; id: string; stopping: boolean } | null>(null);
  const refreshId = useRef<string | null>(null);
  const shownDiagnostics = useRef("");
  const alive = useRef(true);
  const readSettings = useCallback(async () => {
    const response = await window.reverie.request("listSettings", { projectRoot });
    const settings = response.settings;
    const incomplete = "媒体配置读取结果不完整，请重新读取配置。";
    if (!settings || typeof settings !== "object" || Array.isArray(settings)) throw Error(incomplete);
    const current = settings.media;
    if (current == null) throw Error("当前内核未提供媒体配置接口。");
    if (!hasReadableMediaConfiguration(current)) throw Error(incomplete);
    if (alive.current) setMedia(current);
    return current;
  }, [projectRoot]);
  const readCatalogue = useCallback(async (kind: MediaSection) => {
    const value = kind === "text_to_image" ? (await window.reverie.request("getImageModelSources", { projectRoot }))?.imageModels : (await window.reverie.request("getVideoModelSources", { projectRoot }))?.videoModels;
    if (!hasRenderableCatalogue(value)) {
      if (alive.current) setCatalogues(current => ({ ...current, [kind]: undefined }));
      throw Error(incompleteCatalogue);
    }
    if (alive.current) setCatalogues(current => ({ ...current, [kind]: value }));
  }, [projectRoot]);
  const reload = useCallback(async () => {
    setBusy("load"); setError(""); setNotice(""); setCatalogues({});
    try {
      await readSettings();
      if (!alive.current) return;
      setMigrationReadbackUnknown(false);
      setReloadVersion(value => value + 1);
      // Settings are now current. Browsing a returned sibling tab is read-only; all writes and refreshes stay busy.
      setBusy("reading-catalogues");
      const sections = ["text_to_image", "text_to_video"] as const;
      // A rejection must not unlock the controls while a sibling read can still arrive.
      const results = await Promise.allSettled(sections.map(kind => readCatalogue(kind)));
      if (!alive.current) return;
      const failures = results.flatMap((result, index) => result.status === "rejected" ? [{
        section: sections[index],
        message: String(result.reason instanceof Error ? result.reason.message : result.reason),
      }] : []);
      if (failures.length) setError(failures);
    }
    catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { if (alive.current) setBusy(""); }
  }, [readSettings, readCatalogue]);
  useEffect(() => { alive.current = true; void reload(); return () => { alive.current = false; }; }, [reload]);
  useEffect(() => {
    if (!media) return;
    if (!media.diagnostics.length) {
      // A verified clean inspection ends this warning episode. Identical
      // diagnostics are meaningful again if they recur after resolution.
      shownDiagnostics.current = "";
      return;
    }
    const encoded = JSON.stringify(media.diagnostics);
    if (shownDiagnostics.current !== encoded) { shownDiagnostics.current = encoded; setMessage(true); }
  }, [media]);
  const save = async (kind: MediaSection, patch: Edit["patch"], expectedPublic: MediaConnectionState,
    clearFields?: Edit["clearFields"]): Promise<MediaConnectionState | false> => {
    if (!media || busy || migrationReadbackUnknown) return false;
    setBusy("save"); setError(""); setNotice("");
    try {
      const response = await window.reverie.request("setMediaConfig", { projectRoot, section: kind, patch, expectedDigest: media.migration.config_digest, ...(clearFields ? { clearFields } : {}) });
      if (!alive.current) return false;
      if (!response.settings?.media) throw Error("当前内核未提供媒体配置接口。");
      setCatalogues(current => ({ ...current, [kind]: undefined }));
      if (!matchesSavedConnection(response.settings.media, kind, expectedPublic, patch, clearFields)) {
        setError("媒体连接保存结果未确认，草稿已保留。请重新读取配置。");
        return false;
      }
      setMedia(response.settings.media); setNotice(t("媒体连接已保存。"));
      try { await readCatalogue(kind); } catch (failure) {
        if (alive.current) setError(t("配置已提交，但重新读取目录失败：") +
          (failure instanceof Error && failure.message === incompleteCatalogue ? t(incompleteCatalogue) : String(failure)));
      }
      return alive.current ? response.settings.media[kind] : false;
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); return false; }
    finally { if (alive.current) setBusy(""); }
  };
  const refresh = async (kind: MediaSection) => {
    if (!media || busy || migrationReadbackUnknown) return;
    const inspectedConnection = publicConnection(media[kind]);
    const operationId = crypto.randomUUID();
    refreshId.current = operationId;
    setRefreshOperation({ section: kind, id: operationId, stopping: false });
    setBusy("refresh"); setError(""); setNotice("");
    let diagnostic = "";
    try {
      const response = kind === "text_to_image" ? await window.reverie.request("refreshImageModelSources", { projectRoot, operationId }) : await window.reverie.request("refreshVideoModelSources", { projectRoot, operationId });
      if (!alive.current) return;
      const value = catalogueFor(response, kind);
      const readable = hasRenderableCatalogue(value);
      // The catalogue response and settings inspection are separate operations.
      // Do not publish it as current until the latter confirms the same connection.
      setCatalogues(current => ({ ...current, [kind]: undefined }));
      diagnostic = [
        typeof response?.catalog_error === "string" ? response.catalog_error : "",
        !readable || response?.catalog_error != null && typeof response.catalog_error !== "string" ? t(incompleteCatalogue) : "",
      ].filter(Boolean).join(" · ");
      if (diagnostic) setError(diagnostic);
      if (response?.cancelled === true) setNotice(t(kind === "text_to_image" ? "图片目录刷新已取消。" : "视频目录刷新已取消。"));
      const current = await readSettings();
      if (!alive.current) return;
      if (readable && sameConnection(inspectedConnection, current[kind]) && matchesCatalogueConnection(value, current[kind])) {
        setCatalogues(catalogues => ({ ...catalogues, [kind]: value }));
      } else if (readable) {
        setError([diagnostic, t("媒体模型目录与当前连接不一致，请重新读取配置。")].filter(Boolean).join(" · "));
      }
    } catch (failure) {
      if (alive.current) {
        setCatalogues(current => ({ ...current, [kind]: undefined }));
        setError([diagnostic, String(failure instanceof Error ? failure.message : failure)].filter(Boolean).join(" · "));
      }
    }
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
    if (!media || busy || migrationReadbackUnknown) return;
    setBusy("select"); setError(""); setNotice("");
    try {
      const payload = { projectRoot, source, modelId, expectedDigest: media.migration.config_digest };
      const response = kind === "text_to_image" ? await window.reverie.request("selectImageModel", payload) : await window.reverie.request("selectVideoModel", payload);
      if (!alive.current) return;
      const catalogue = catalogueFor(response, kind);
      const readable = hasRenderableCatalogue(catalogue);
      const matchingSource = readable && catalogue.sources.some(item =>
        item?.id === source && item.active === true && item.selected_model_id === modelId &&
        Array.isArray(item.models) && item.models.some(model => model?.id === modelId));
      const receiptConfirmed = readable && response?.selected?.id === modelId && response.selected?.source === source &&
        catalogue.active_source === source && catalogue.active_model?.id === modelId &&
        catalogue.active_model?.source === source && matchingSource;
      const unconfirmed = "默认媒体模型保存结果未确认，请重新读取配置。";
      const unconfirmedDetail = readable ? unconfirmed : t(unconfirmed) + " " + t(incompleteCatalogue);
      const clearCatalogue = () => setCatalogues(current => ({ ...current, [kind]: undefined }));
      if (!receiptConfirmed) { clearCatalogue(); setError(unconfirmedDetail); }
      try {
        const saved = await readSettings();
        if (!alive.current) return;
        if (!receiptConfirmed || saved[kind]?.default_model !== modelId || saved[kind]?.api_format !== source) {
          clearCatalogue();
          setError(unconfirmedDetail);
          return;
        }
        if (readable) setCatalogues(current => ({ ...current, [kind]: catalogue }));
        setNotice(t("默认媒体模型已保存。"));
      } catch (failure) {
        if (alive.current) {
          clearCatalogue();
          setError((receiptConfirmed ? t("配置已提交，但重新读取配置失败：") : t(unconfirmedDetail) + " ") + String(failure));
        }
      }
    } catch (failure) { if (alive.current) setError(String(failure instanceof Error ? failure.message : failure)); }
    finally { if (alive.current) setBusy(""); }
  };
  const retry = async () => {
    if (!media || busy || migrationReadbackUnknown) return;
    setBusy("migration"); setError(""); setNotice("");
    try {
      const response = await window.reverie.request("migrateMediaConfig", { projectRoot, expectedDigest: media.migration.config_digest, confirmed: true });
      if (!alive.current) return;
      const settings = response?.settings;
      const incomplete = "媒体配置读取结果不完整，请重新读取配置。";
      if (!settings || typeof settings !== "object" || Array.isArray(settings)) throw Error(incomplete);
      const current = settings.media;
      if (current == null) throw Error("当前内核未提供媒体配置接口。");
      if (!hasReadableMediaConfiguration(current)) throw Error(incomplete);
      setMedia(current);
      // Diagnostic rows alone cannot establish that the migration is complete.
      if (current.migration.required) { setMessage(true); return; }
      setMessage(false); setNotice(t(current.diagnostics.length ? "兼容检查已完成，仍有需要处理的诊断。" : "媒体配置迁移已完成。"));
    } catch (failure) {
      if (alive.current) {
        // The native operation may already have changed configuration. Keep the previous
        // diagnostic view, but require an explicit new inspection before another retry.
        setMigrationReadbackUnknown(true);
        setError(String(failure instanceof Error ? failure.message : failure));
      }
    } finally { if (alive.current) setBusy(""); }
  };
  const errorMessage = typeof error === "string" ? error && t(error) : error.map(failure => t(failure.section === "text_to_image" ? "图片连接" : "视频连接") + ": " + t(failure.message)).join(" · ");
  return <div className="media-settings">
    <div inert={message}>
      <p>{t("媒体连接使用当前全局或工作区默认配置；不会改写已保存对话。")}</p>
      {errorMessage && !message && <p role="alert" className="persistent-error">{errorMessage}</p>}
      {!message && migrationReadbackUnknown && <p role="status" className="setting-hint">{t("媒体配置状态尚未确认。重新读取配置前，保存、选模和目录刷新已停用。")}</p>}
      {!message && !migrationReadbackUnknown && media?.migration.required && media.diagnostics.length === 0 && <p role="status" className="setting-hint">{t("媒体配置仍需兼容转换，但内核未返回诊断明细。")}</p>}
      {notice && <p role="status">{notice}</p>}
      {busy && <p role="status">{t(refreshOperation?.stopping ? "正在停止目录刷新，等待原请求结束…" : "正在处理媒体配置…")}</p>}
      <div className="media-actions"><button type="button" className="secondary-button small" disabled={!!busy} onClick={() => void reload()}>{t("重新读取配置")}</button>{!!media?.diagnostics.length && <button type="button" className="secondary-button small" disabled={!!busy} onClick={() => setMessage(true)}>{t("媒体配置兼容性")}</button>}</div>
      <p className="setting-hint">{t("重新读取配置会重置未保存输入。")}</p>
      {media && <><div className="provider-tabs media-tabs" role="tablist" aria-label={t("媒体连接")}>{(["text_to_image", "text_to_video"] as const).map(kind => <button type="button" role="tab" id={kind + "-tab"} aria-controls={kind + "-panel"} aria-selected={section === kind} tabIndex={section === kind ? 0 : -1} className={section === kind ? "active" : ""} disabled={!!busy && busy !== "reading-catalogues"} key={kind} onClick={() => setSection(kind)} onKeyDown={event => {
          if (event.nativeEvent.isComposing || event.keyCode === 229 || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
          event.preventDefault();
          const next = event.key === "Home" ? "text_to_image" : event.key === "End" ? "text_to_video" : kind === "text_to_image" ? "text_to_video" : "text_to_image";
          setSection(next); document.getElementById(next + "-tab")?.focus();
        }}>{t(kind === "text_to_image" ? "图片连接" : "视频连接")}</button>)}</div>
        {(["text_to_image", "text_to_video"] as const).map(kind => <Connection key={kind + ":" + reloadVersion} section={kind} configuration={media[kind]} digest={media.migration.config_digest} catalogue={catalogues[kind]} busy={!!busy || migrationReadbackUnknown} active={section === kind} refreshing={refreshOperation?.section === kind} stopping={!!refreshOperation?.stopping} stop={() => void stopRefresh()} save={save} refresh={kind => void refresh(kind)} select={(...args) => void select(...args)} />)}</>}
    </div>
    {media && message && createPortal(<MigrationMessage media={media} busy={busy} error={errorMessage} retryBlocked={migrationReadbackUnknown} close={() => setMessage(false)} retry={() => void retry()} />, document.body)}
  </div>;
}
