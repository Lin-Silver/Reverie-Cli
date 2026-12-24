import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { useI18n } from "./i18n";
import { DailyTokenChart, TokenBreakdown, TokenModelRanking, TokenProvenance, isTokenCount, isCostMap, isCostValue, tokenCostCurrencies, tokenCostText, ReasoningUsage, hasReasoningTelemetry, reasoningUsageDisplay, AnthropicCacheUsage, anthropicCacheDisplay } from "./TokenUsageCharts";
import type { TokenFilters, TokenModelOption, TokenPrice, TokenStatisticsData } from "./types";
import { summarizeTokenCsv, type CsvDisplaySummary } from "./token-csv-summary";
import { DiffStatBadge } from "./DiffStatBadge";
import { previewLineTotals, readableEntries } from "./FileChanges";
import "./token-statistics.css";

function samplingRowLabel(sampling: NonNullable<CsvDisplaySummary["sampling"]> | null, language: string, unknown: string) {
  if (sampling === null) return unknown;
  if (!sampling.count) return language === "en-US" ? "0 reported" : "已报告 0 行";
  const ids = sampling.preview.map(i => i.toLocaleString(language, { useGrouping: false })).join(language === "en-US" ? ", " : "、");
  const suffix = sampling.count > sampling.preview.length ? "…" : "";
  return language === "en-US" ? ids + suffix + " (" + sampling.count.toLocaleString(language) + " total)"
    : ids + suffix + "（共 " + sampling.count.toLocaleString(language) + " 行）";
}

function reportObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function reportsPositiveUsage(row: Record<string, unknown>) {
  return [row.calls, row.input_tokens, row.output_tokens, row.total_tokens]
    .some(count => isTokenCount(count) && count > 0);
}

// Validate structure and display identities without treating missing metrics
// as zero. A confirmed zero request count cannot coexist with measured usage.
function hasReportStructure(value: unknown): boolean {
  if (!reportObject(value) || !reportObject(value.totals) || !reportObject(value.prices)
    || !reportObject(value.options) || !reportObject(value.filters) || value.timezone !== "UTC"
    || !Array.isArray(value.daily) || !Array.isArray(value.models) || !Array.isArray(value.warnings)) return false;
  const rows = (items: unknown, fields: string[]) => Array.isArray(items)
    && items.every(item => reportObject(item) && fields.every(field => typeof item[field] === "string"));
  const hasIdentities = rows(value.options.projects, ["id", "name"])
    && rows(value.options.sessions, ["id", "name", "project_id", "project_name"])
    && rows(value.options.models, ["id", "name", "provider"])
    && rows(value.daily, ["date"])
    && rows(value.models, ["model_key", "model", "name", "provider"])
    && value.warnings.every(warning => typeof warning === "string");
  return hasIdentities && (value.totals.calls !== 0 || !(
    reportsPositiveUsage(value.totals) || value.daily.some(reportsPositiveUsage) || value.models.some(reportsPositiveUsage)
  ));
}

function modelOptionName(option: TokenModelOption): string {
  if (option.name !== "") return option.name;
  const prefix = option.provider + "::";
  return option.id.startsWith(prefix) ? option.id.slice(prefix.length) || option.id : option.id;
}

function modelOptionLabels(options: TokenModelOption[]) {
  const labels = options.map((option) => {
    const prefix = option.provider + "::";
    const rawId = option.id.startsWith(prefix) ? option.id.slice(prefix.length) || option.id : option.id;
    const label = modelOptionName(option) + " · " + option.provider;
    return { id: option.id, rawId, label, normalized: label.trim().replace(/\s+/gu, " ") };
  });
  const counts = new Map<string, number>();
  for (const { normalized } of labels) counts.set(normalized, (counts.get(normalized) ?? 0) + 1);
  return new Map(labels.map(({ id, rawId, label, normalized }) => [
    id, (counts.get(normalized) ?? 0) > 1 ? label + " (" + rawId + ")" : label,
  ]));
}

function conversationFilterOptions(sessions: TokenStatisticsData["options"]["sessions"], project?: string) {
  const rows = sessions.filter(item => !project || item.project_id === project).map(item => {
    const label = item.project_name + " · " + (item.name.trim() ? item.name : item.id);
    // A native select collapses whitespace; compare the text users actually see.
    return { id: item.id, label, visible: label.trim().replace(/\s+/gu, " ") };
  });
  const counts = new Map<string, number>();
  for (const { visible } of rows) counts.set(visible, (counts.get(visible) ?? 0) + 1);
  return rows.map(({ id, label, visible }) => ({
    id, label: (counts.get(visible) ?? 0) > 1 ? label + " [" + id + "]" : label,
  }));
}

function PriceForm({ price, save, busy }: { price?: TokenPrice; save: (price: TokenPrice) => Promise<boolean>; busy: boolean }) {
  const { t } = useI18n();
  const form = useRef<HTMLFormElement>(null);
  const editVersion = useRef(0);
  const dirty = useRef(false);
  const { currency, input, cached_input, output, updated_at } = price ?? {};
  // Refresh a clean form in place; replacing the element loses both new edits and focus.
  useLayoutEffect(() => {
    if (!form.current || dirty.current) return;
    for (const [name, value] of Object.entries({ currency: currency ?? "USD", input, cached_input, output })) {
      const control = form.current.elements.namedItem(name);
      if (control instanceof HTMLInputElement || control instanceof HTMLSelectElement) control.value = String(value ?? "");
    }
  }, [currency, input, cached_input, output, updated_at]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const submittedVersion = editVersion.current;
    if (await save({
      currency: data.get("currency") === "CNY" ? "CNY" : "USD",
      input: Number(data.get("input")),
      cached_input: Number(data.get("cached_input")),
      output: Number(data.get("output")),
    }) && editVersion.current === submittedVersion) dirty.current = false;
  }
  return <form ref={form} className="token-fields" aria-label={t("模型 Token 价格")} onSubmit={submit} onChange={() => { editVersion.current += 1; dirty.current = true; }}>
    <label>{t("货币")}<select name="currency" defaultValue={price?.currency ?? "USD"}><option>USD</option><option>CNY</option></select></label>
    <label>{t("普通输入")}<input name="input" type="number" min="0" step="any" defaultValue={price?.input} required /></label>
    <label>{t("缓存输入")}<input name="cached_input" type="number" min="0" step="any" defaultValue={price?.cached_input} required /></label>
    <label>{t("输出")}<input name="output" type="number" min="0" step="any" defaultValue={price?.output} required /></label>
    <button className="primary-button" type="submit" disabled={busy}>{t("保存价格")}</button>
  </form>;
}

export default function TokenStatistics({ projectRoot, sessionId, assistantId }: { projectRoot: string; sessionId?: string; assistantId?: "aio" }) {
  const { t, language } = useI18n();
  const csvScopeHintId = useId();
  const projectScopeHintId = useId();
  const [filters, setFilters] = useState<TokenFilters>({});
  const [priceModel, setPriceModel] = useState("");
  const [refresh, setRefresh] = useState(0);
  const [codeChanges, setCodeChanges] = useState<{ scope: string; additions: number; deletions: number; files: number; kind: "exact" | "preview" | "unknown" } | null>(null);
  const reportRequest = useMemo(() => ({ projectRoot, filters, refresh }), [projectRoot, filters, refresh]);
  const [reportResult, setReportResult] = useState<
    | { request: typeof reportRequest; report: TokenStatisticsData }
    | { request: typeof reportRequest; report?: TokenStatisticsData; error: string; invalidReceipt?: true }
  >();
  const [busy, setBusy] = useState(false);
  const [exportBusy, setExportBusy] = useState(false);
  const [discardedExport, setDiscardedExport] = useState(false);
  const exportEpoch = useRef(0);
  const exportSummaryVersion = useRef(0);
  const pendingExport = useRef<number | null>(null);
  const [priceFeedback, setPriceFeedback] = useState<
    { owner: object } & ({ saved: true } | { unconfirmed: true } | { error: string })
  >();
  const [exportFeedback, setExportFeedback] = useState<{ kind: "requested"; filename: string; summary?: CsvDisplaySummary } | { kind: "invalid" } | { kind: "failed"; detail: string }>();
  const invalidDates = Boolean(filters.start && filters.end && filters.start > filters.end);
  const dateRangeErrorId = invalidDates ? csvScopeHintId + "-invalid-range" : undefined;

  useLayoutEffect(() => {
    setExportFeedback(undefined);
    if (pendingExport.current !== null) {
      pendingExport.current = null;
      setExportBusy(false);
      setDiscardedExport(true);
    }
    return () => { exportEpoch.current += 1; exportSummaryVersion.current += 1; };
  }, [projectRoot, filters.start, filters.end, filters.project, filters.session, filters.model]);

  useEffect(() => {
    if (invalidDates) return;
    let current = true;
    window.reverie.request("getTokenStatistics", { projectRoot: reportRequest.projectRoot, filters: reportRequest.filters }).then(
      response => {
        if (!current) return;
        if (response?.type !== "token.statistics" || !hasReportStructure(response.statistics)) {
          setReportResult(previous => ({ request: reportRequest, report: previous?.report, error: "", invalidReceipt: true }));
          return;
        }
        setReportResult({ request: reportRequest, report: response.statistics });
      },
      error => {
        if (current) setReportResult(previous => ({ request: reportRequest, report: previous?.report, error: String(error) }));
      },
    );
    return () => { current = false; };
  }, [reportRequest, invalidDates]);

  const changeScope = sessionId ? JSON.stringify([projectRoot, assistantId, sessionId]) : "";
  useEffect(() => {
    if (!sessionId) {
      setCodeChanges(null);
      return;
    }
    let current = true;
    window.reverie.request("getFileChanges", { sessionId, projectRoot, ...(assistantId ? { assistantId } : {}) }).then(
      response => {
        if (!current) return;
        if (!response || response.session_id !== sessionId || !readableEntries(response.changes)) {
          setCodeChanges(null);
          return;
        }
        const totals = previewLineTotals(response.changes);
        setCodeChanges({ scope: changeScope, additions: totals.additions, deletions: totals.deletions, files: response.changes.length, kind: totals.kind });
      },
      () => { if (current) setCodeChanges(null); },
    );
    return () => { current = false; };
  }, [changeScope, projectRoot, sessionId, assistantId, refresh]);

  function changeFilter(key: keyof TokenFilters, value: string) {
    setFilters(previous => {
      const next = { ...previous };
      if (value) next[key] = value;
      else delete next[key];
      if (key === "project") delete next.session;
      return next;
    });
  }
  async function exportCsv() {
    if (pendingExport.current !== null || busy) return;
    const epoch = exportEpoch.current;
    const summaryVersion = ++exportSummaryVersion.current;
    pendingExport.current = epoch;
    const isCurrent = () => exportEpoch.current === epoch && pendingExport.current === epoch;
    setExportBusy(true);
    setDiscardedExport(false);
    setExportFeedback(undefined);
    try {
      const response = await window.reverie.request("exportTokenStatistics", { projectRoot, filters });
      if (!isCurrent()) return;
      if (!response || typeof response.filename !== "string" || !response.filename.trim()
        || typeof response.content !== "string" || !response.content) {
        setExportFeedback({ kind: "invalid" });
        return;
      }
      const { filename, content } = response;
      const url = URL.createObjectURL(new Blob(["\uFEFF", content], { type: "text/csv;charset=utf-8" }));
      const link = document.createElement("a");
      link.href = url;
      link.download = filename;
      try {
        link.click();
        // Browser handoff does not acknowledge a file was saved.
        if (isCurrent()) {
          const currentSummary = () => exportSummaryVersion.current === summaryVersion;
          const requested = { kind: "requested", filename } as const;
          setExportFeedback(requested);
          // Only summarize this exact, already handed-off response; old clients
          // can still download their existing format but cannot attest row counts.
          const summary = response.type === "token.csv"
            ? summarizeTokenCsv(content, response.mcp_sampling_rows, currentSummary)
            : Promise.resolve<CsvDisplaySummary>({ rows: null });
          void summary.then(
            details => { if (currentSummary()) setExportFeedback({ ...requested, summary: details }); },
            () => { if (currentSummary()) setExportFeedback({ ...requested, summary: { rows: null } }); },
          );
        }
      } finally { setTimeout(() => URL.revokeObjectURL(url), 0); }
    } catch (error) {
      if (isCurrent()) setExportFeedback({ kind: "failed", detail: error == null ? "" : (error instanceof Error ? error.message : String(error)).trim() });
    } finally {
      if (isCurrent()) {
        pendingExport.current = null;
        setExportBusy(false);
      }
    }
  }

  async function savePrice(modelKey: string, price: TokenPrice) {
    setBusy(true);
    setPriceFeedback(undefined);
    try {
      const receipt = await window.reverie.request("setTokenPrice", { modelKey, price });
      const saved = receipt?.price;
      if (receipt?.type !== "token.price" || receipt.model_key !== modelKey || !saved
        || saved.currency !== price.currency || saved.input !== price.input
        || saved.cached_input !== price.cached_input || saved.output !== price.output
        || saved.per_tokens !== 1_000_000) {
        // A fulfilled promise is not proof of the intended write. Re-read
        // statistics without repeating a save or clearing the user's draft.
        setPriceFeedback({ owner: priceSelection, unconfirmed: true });
        setRefresh(value => value + 1);
        return false;
      }
      setPriceFeedback({ owner: priceSelection, saved: true });
      setRefresh(value => value + 1);
      return true;
    } catch (error) {
      setPriceFeedback({ owner: priceSelection, error: String(error) });
      return false;
    }
    finally { setBusy(false); }
  }

  // Only the matching attempt can render totals, surface its error or enable export.
  const settledReport = reportResult?.request === reportRequest ? reportResult : undefined;
  const failedReport = settledReport && "error" in settledReport ? settledReport : undefined;
  const report = reportResult?.report; // Keep the last successful options and prices during refresh.
  const options = report?.options;
  const modelLabels = useMemo(() => modelOptionLabels(options?.models ?? []), [options?.models]);
  const selectedPriceModel = priceModel || filters.model || options?.models[0]?.id || "";
  // An A → B → A selection does not adopt feedback from the original A form.
  const priceSelection = useMemo(() => ({ projectRoot, selectedPriceModel }), [projectRoot, selectedPriceModel]);
  const currentPriceFeedback = priceFeedback?.owner === priceSelection ? priceFeedback : undefined;
  const modelOptions = options?.models ?? [];
  const sessionOptions = useMemo(() => conversationFilterOptions(options?.sessions ?? [], filters.project), [options?.sessions, filters.project]);
  const selectedPriceAvailable = modelOptions.some(option => option.id === selectedPriceModel);
  const unavailableLabel = (id: string) => language === "en-US"
    ? id + " (not in current options)"
    : id + "（不在当前选项中）";
  const price = report?.prices[selectedPriceModel];
  const totals = report?.totals;
  return <section className="token-statistics" aria-label={t("Token 用量统计")}>
    <header className="token-statistics-head">
      <div><h1>{t("Token 用量统计")}</h1><p><span id={projectScopeHintId}>{language === "en-US" ? "Only requests recorded for the current project are included. Other local projects are not included." : "仅统计当前项目已记录的请求与预估费用，不包含本机其他项目。"}</span>{" "}<span id={csvScopeHintId}>{t("CSV 按当前筛选导出；日期范围按 UTC 计算。")}</span></p></div>
      <button type="button" className="secondary-button" aria-describedby={dateRangeErrorId ? csvScopeHintId + " " + dateRangeErrorId : csvScopeHintId} onClick={() => void exportCsv()} disabled={!settledReport || !!failedReport || !report || busy || exportBusy || invalidDates}>{t("导出 CSV")}</button>
    </header>
    {discardedExport && <p role="status">{language === "en-US"
      ? "The filters changed, so the previous CSV wasn’t downloaded. You can export again with the current filters."
      : "筛选已改变，上一份 CSV 未下载。可按当前筛选重新导出。"}</p>}
    {exportFeedback?.kind === "requested" && <p role="status">{language === "en-US"
      ? "CSV download requested. Check your downloads to confirm it was saved."
      : "已发起 CSV 下载，请在下载列表中确认是否保存。"}</p>}
    {exportFeedback?.kind === "requested" && <dl className="token-provenance" aria-live="polite">
      <div><dt>{language === "en-US" ? "Suggested filename" : "建议文件名"}</dt><dd><bdi>{exportFeedback.filename}</bdi></dd></div>
      <div><dt>{language === "en-US" ? "Data rows (header excluded)" : "数据行数（不含表头）"}</dt><dd>{!exportFeedback.summary
        ? language === "en-US" ? "Counting…" : "统计中…"
        : exportFeedback.summary.rows === null ? t("未知") : exportFeedback.summary.rows.toLocaleString(language)}</dd></div>
      {exportFeedback.summary?.sampling !== undefined && <div><dt>{language === "en-US" ? "MCP sampling data rows" : "MCP 采样数据行号"}</dt>
        <dd>{samplingRowLabel(exportFeedback.summary.sampling, language, t("未知"))}</dd></div>}
    </dl>}
    <div className="token-fields">
      <label>{t("开始日期（UTC）")}<input type="date" aria-invalid={invalidDates || undefined} aria-describedby={dateRangeErrorId} value={filters.start ?? ""} onChange={event => changeFilter("start", event.target.value)} /></label>
      <label>{t("结束日期（UTC）")}<input type="date" aria-invalid={invalidDates || undefined} aria-describedby={dateRangeErrorId} value={filters.end ?? ""} onChange={event => changeFilter("end", event.target.value)} /></label>
      <label>{t("统计项目")}<select aria-describedby={projectScopeHintId} value={filters.project ?? ""} onChange={event => changeFilter("project", event.target.value)}>
        <option value="">{language === "en-US" ? "Current project (all matching records)" : "当前项目（全部符合条件的记录）"}</option>{options?.projects.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
      </select></label>
      <label>{t("统计会话")}<select value={filters.session ?? ""} onChange={event => changeFilter("session", event.target.value)}>
        <option value="">{t("所有会话")}</option>{filters.session && !sessionOptions.some(item => item.id === filters.session) && <option value={filters.session} disabled>{unavailableLabel(filters.session)}</option>}{sessionOptions.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}
      </select></label>
      <label>{t("统计模型")}<select value={filters.model ?? ""} onChange={event => changeFilter("model", event.target.value)}>
        <option value="">{t("所有模型")}</option>{filters.model && !modelOptions.some(item => item.id === filters.model) && <option value={filters.model} disabled>{unavailableLabel(filters.model)}</option>}{modelOptions.map(item => <option key={item.id} value={item.id}>{modelLabels.get(item.id)}</option>)}
      </select></label>
    </div>
    {invalidDates ? <p id={dateRangeErrorId} role="alert">{t("结束日期不能早于开始日期。")}</p> : failedReport ? <div role="alert" className="token-notice">
      <p>{t("无法加载 Token 统计。")} {failedReport.invalidReceipt ? language === "en-US" ? "The statistics response was incomplete or invalid." : "统计响应不完整或无效。" : failedReport.error}</p><button type="button" className="secondary-button" onClick={() => setRefresh(value => value + 1)}>{t("重试")}</button>
    </div> : !settledReport ? <p role="status">{t("正在加载 Token 统计…")}</p> : totals && report && <>
      <dl className="token-summary">
        <div><dt>{t("总 Tokens")}</dt><dd>{isTokenCount(totals.total_tokens) ? totals.total_tokens.toLocaleString() : t("未知")}</dd></div>
        <div><dt>{t("请求次数")}</dt><dd>{isTokenCount(totals.calls) ? totals.calls.toLocaleString() : t("未知")}</dd></div>
        <div><dt>{t("预估费用")}</dt><dd>{tokenCostText(totals.costs, t("未知"), "—")}</dd></div>
        {codeChanges?.scope === changeScope && <div className="token-code-changes-card">
          <dt>{language === "en-US" ? "Agent Code Changes" : "Agent 代码改动"}</dt>
          <dd>
            <DiffStatBadge
              additions={codeChanges.additions}
              deletions={codeChanges.deletions}
              unknown={codeChanges.kind === "unknown"}
              unknownLabel={language === "en-US" ? "Unavailable" : "行数未知"}
              prefix={codeChanges.kind === "preview" ? (language === "en-US" ? "~" : "≈") : ""}
            />
            <small className="token-code-changes-meta">
              {codeChanges.files === 0
                ? (language === "en-US" ? "Current session · no edits" : "当前会话 · 暂无改动")
                : (language === "en-US" ? `Current session · ${codeChanges.files} ${codeChanges.files === 1 ? "file" : "files"}` : `当前会话 · ${codeChanges.files} 个文件`)}
            </small>
          </dd>
        </div>}
      </dl>
      <p className="token-chart-empty"><ReasoningUsage total={totals} /></p>
      <AnthropicCacheUsage total={totals} />
      {(totals.calls === 0 || (isTokenCount(totals.unpriced_calls) && totals.unpriced_calls > 0) || (isTokenCount(totals.unknown_cache_calls) && totals.unknown_cache_calls > 0) || (isTokenCount(report.excluded_historical_calls) && report.excluded_historical_calls > 0) || report.warnings.length > 0) && <div className="token-notice">
        {totals.calls === 0 && <p>{t("没有符合筛选条件的用量记录。")}</p>}
        {isTokenCount(totals.unpriced_calls) && totals.unpriced_calls > 0 && <p>{t("尚未设置价格，以下请求未计入费用：")}{totals.unpriced_calls.toLocaleString()}</p>}
        {isTokenCount(totals.unknown_cache_calls) && totals.unknown_cache_calls > 0 && <p>{t("缓存用量未提供，按普通输入估算：")}{totals.unknown_cache_calls.toLocaleString()}</p>}
        {isTokenCount(report.excluded_historical_calls) && report.excluded_historical_calls > 0 && <p>{t("以下历史汇总缺少筛选所需的明细，未计入结果：")}{report.excluded_historical_calls.toLocaleString()}</p>}
        {report.warnings.map(warning => <p key={warning}>{warning}</p>)}
      </div>}
      {(isTokenCount(totals.calls) ? totals.calls > 0 : report.daily.length > 0 || report.models.length > 0) && <div className="token-charts">
        <DailyTokenChart label={t("Token 用量趋势（UTC）")} points={report.daily.map(day => ({ date: day.date, value: day.total_tokens,
          reasoning: hasReasoningTelemetry(day) ? reasoningUsageDisplay(day, language, t("未知")) : undefined,
          anthropicCache: anthropicCacheDisplay(day, language, t("未知")) }))} />
        <TokenBreakdown totals={totals} />
        {tokenCostCurrencies([totals.costs, ...report.daily.map(day => day.costs)]).map(currency => <DailyTokenChart key={currency} label={`${t("预估费用趋势（UTC）")} · ${currency}`} currency={currency}
          aggregateCostUnknown={!isCostMap(totals.costs) || !Object.hasOwn(totals.costs, currency) || !isCostValue(totals.costs[currency])}
          points={report.daily.flatMap(day => isCostMap(day.costs) && Object.hasOwn(day.costs, currency) ? [{ date: day.date, value: day.costs[currency],
            // Coverage is for the entire date, not attributed to any currency.
            unpricedCalls: isTokenCount(day.calls) && day.calls > 0 && isTokenCount(day.unpriced_calls)
              && day.unpriced_calls <= day.calls ? day.unpriced_calls : undefined }] : [])} />)}
        <TokenModelRanking totals={totals} models={report.models.map(model => model.name === "" ? { ...model, name: model.model } : model)} selectModel={model => changeFilter("model", model)} />
        <TokenProvenance totals={totals} />
      </div>}
    </>}
    {options && (modelOptions.length > 0 || selectedPriceModel) ? <section className="token-chart token-pricing">
      <h2>{t("模型 Token 价格")}</h2>
      <p>{t("按每 100 万 Tokens 输入价格。USD 和 CNY 分开统计，不换算。")}</p>
      <label className="token-price-model">{t("计价模型")}<select value={selectedPriceModel} onChange={event => setPriceModel(event.target.value)}>
        {selectedPriceModel && !selectedPriceAvailable && <option value={selectedPriceModel} disabled>{unavailableLabel(selectedPriceModel)}</option>}{modelOptions.map(item => <option key={item.id} value={item.id}>{modelLabels.get(item.id)}</option>)}
      </select></label>
      {selectedPriceAvailable
        ? <PriceForm key={selectedPriceModel} price={price} busy={busy || exportBusy} save={next => savePrice(selectedPriceModel, next)} />
        : <p role="status">{language === "en-US"
          ? "The selected model is not in the current options. Choose an available model before saving prices."
          : "所选模型不在当前选项中，请选择可用模型后再保存价格。"}</p>}
      {currentPriceFeedback && "saved" in currentPriceFeedback && <p role="status">{t("价格已保存。")}</p>}
    </section> : null}
    {currentPriceFeedback && "unconfirmed" in currentPriceFeedback && <p role="alert">{language === "en-US"
      ? "Price save could not be confirmed. Your draft was kept. Check the refreshed statistics before retrying."
      : "无法确认价格保存结果，已保留当前草稿。请查看刷新后的统计再重试。"}</p>}
    {currentPriceFeedback && "error" in currentPriceFeedback && <p role="alert">{currentPriceFeedback.error}</p>}
    {exportFeedback?.kind === "invalid" && <p role="alert">{language === "en-US"
      ? "Could not export CSV. The export response was invalid."
      : "无法导出 CSV，收到的导出结果无效。"}</p>}
    {exportFeedback?.kind === "failed" && <p role="alert">{language === "en-US"
      ? "Could not export CSV. Try again."
      : "无法导出 CSV，请重试。"}{exportFeedback.detail && " " + exportFeedback.detail}</p>}
  </section>;
}
