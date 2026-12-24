import { useEffect, useId, useState } from "react";
import { useI18n, type UiLanguage } from "./i18n";
import type { TokenModelTotals, TokenTotals } from "./types";

const compact = (value: number) => new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 }).format(value);
const MONEY_FRACTION_DIGITS = 6;
export function tokenMoney(value: number, currency: string): string {
  if (!isCostValue(value) || !isCostCurrency(currency)) return "-";
  const formatter = new Intl.NumberFormat(undefined, { style: "currency", currency, maximumFractionDigits: MONEY_FRACTION_DIGITS });
  const formatted = formatter.format(value);
  const unit = 10 ** -MONEY_FRACTION_DIGITS;
  // Use the formatter's rounding as the boundary, not just value < unit.
  return value > 0 && value < unit && formatted === formatter.format(0) ? "< " + formatter.format(unit) : formatted;
}

export function isCostMap(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function isCostCurrency(currency: string): boolean {
  // The native price ledger supports exactly these currencies.
  return currency === "USD" || currency === "CNY";
}

export function isCostValue(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

export function tokenCostCurrencies(costMaps: readonly unknown[]): string[] {
  // A partial receipt can include daily data for a currency omitted from the
  // aggregate. Preserve those already-returned rows, not an inferred total.
  const currencies = new Set<string>();
  for (const costs of costMaps) {
    if (isCostMap(costs)) Object.keys(costs).filter(isCostCurrency).forEach(currency => currencies.add(currency));
  }
  return [...currencies];
}
export function tokenCostText(costs: unknown, unknown: string, empty: string): string {
  if (!isCostMap(costs)) return unknown;
  const entries = Object.entries(costs);
  return entries.map(([currency, cost]) => isCostCurrency(currency)
    ? isCostValue(cost) ? tokenMoney(cost, currency) : currency + ": " + unknown
    : unknown).join(" · ") || empty;
}

export type ReasoningDisplay = { tokens: string; unreported: string };
type ReasoningReceipt = Pick<TokenTotals, "calls" | "output_tokens" | "reasoning_tokens" | "unknown_reasoning_calls">;

export function hasReasoningTelemetry(total: ReasoningReceipt): boolean {
  return Object.hasOwn(total, "reasoning_tokens") || Object.hasOwn(total, "unknown_reasoning_calls");
}

function reasoningLabels(language: UiLanguage) {
  return language === "en-US"
    ? { tokens: "Reasoning tokens (included in output)", unreported: "Requests with unreported reasoning usage" }
    : { tokens: "思考 Token（已包含在输出中）", unreported: "未报告思考用量的请求数" };
}

export function reasoningUsageDisplay(total: ReasoningReceipt, language: UiLanguage, unknown: string): ReasoningDisplay {
  const { calls, output_tokens: output, reasoning_tokens: reasoning, unknown_reasoning_calls: missing } = total;
  const unavailable = { tokens: unknown, unreported: unknown };
  if (!isTokenCount(calls) || !isTokenCount(output)) return unavailable;
  const coverageKnown = isTokenCount(missing) && missing <= calls;
  const amountKnown = isTokenCount(reasoning) && reasoning <= output;
  const absent = reasoning === undefined || reasoning === null;
  if (calls === 0) {
    return output === 0 && (absent || reasoning === 0) && (!hasReasoningTelemetry(total) || missing === 0)
      ? { tokens: language === "en-US" ? "No requests" : "无请求", unreported: coverageKnown ? "0" : unknown }
      : unavailable;
  }
  // Current native reports omit the known subtotal when every request lacks
  // reasoning telemetry. A provided number in that case is inconsistent.
  if (coverageKnown && missing === calls) {
    return absent ? { tokens: unknown, unreported: missing.toLocaleString() } : unavailable;
  }
  if (!amountKnown) return unavailable;
  const known = reasoning.toLocaleString();
  if (coverageKnown && missing === 0) return { tokens: known, unreported: "0" };
  return {
    tokens: language === "en-US"
      ? known + (coverageKnown ? " (known subtotal)" : " (known subtotal; coverage unknown)")
      : known + (coverageKnown ? "（已知小计）" : "（已知小计；上报覆盖未知）"),
    unreported: coverageKnown ? missing.toLocaleString() : unknown,
  };
}

export function ReasoningUsage({ total }: { total: ReasoningReceipt }) {
  const { language, t } = useI18n();
  const labels = reasoningLabels(language);
  const value = reasoningUsageDisplay(total, language, t("未知"));
  return <><span>{labels.tokens}: {value.tokens}</span>{" · "}<span>{labels.unreported}: {value.unreported}</span></>;
}

type AnthropicCacheReceipt = Pick<TokenTotals, "calls" | "input_tokens" | "anthropic_calls" | "anthropic_cache_creation_tokens" | "unknown_anthropic_cache_creation_calls">;
export type AnthropicCacheDisplay = { tokens: string; coverage: string; applicable: boolean };
function anthropicCacheLabels(language: UiLanguage) {
  return language === "en-US"
    ? { tokens: "Anthropic cache creation tokens (included in input)", coverage: "Unreported cache creation / Anthropic requests" }
    : { tokens: "Anthropic 缓存创建 Token（已包含在输入中）", coverage: "未报告缓存创建 / Anthropic 请求数" };
}
export function anthropicCacheDisplay(total: AnthropicCacheReceipt, language: UiLanguage, unknown: string): AnthropicCacheDisplay | undefined {
  if (!["anthropic_calls", "anthropic_cache_creation_tokens", "unknown_anthropic_cache_creation_calls"].some(key => Object.hasOwn(total, key))) return undefined;
  const { calls, input_tokens: input, anthropic_calls: applicable, anthropic_cache_creation_tokens: creation, unknown_anthropic_cache_creation_calls: missing } = total;
  const unavailable = { tokens: unknown, coverage: unknown, applicable: true };
  if (!isTokenCount(calls) || !isTokenCount(input) || !isTokenCount(applicable) || applicable > calls) return unavailable;
  const absent = creation === undefined || creation === null;
  if (applicable === 0) {
    return absent && missing === 0
      ? { tokens: language === "en-US" ? "No Anthropic requests" : "无 Anthropic 请求", coverage: "—", applicable: false }
      : unavailable;
  }
  if (!isTokenCount(missing) || missing > applicable) return unavailable;
  const coverage = missing.toLocaleString() + " / " + applicable.toLocaleString();
  if (missing === applicable) return absent ? { tokens: unknown, coverage, applicable: true } : unavailable;
  if (!isTokenCount(creation) || creation > input) return unavailable;
  const known = creation.toLocaleString();
  return { tokens: missing > 0 ? known + (language === "en-US" ? " (known subtotal)" : "（已知小计）") : known, coverage, applicable: true };
}
export function AnthropicCacheUsage({ total, compact: small = false }: { total: AnthropicCacheReceipt; compact?: boolean }) {
  const { language, t } = useI18n();
  const value = anthropicCacheDisplay(total, language, t("未知"));
  if (!value?.applicable) return null;
  const labels = anthropicCacheLabels(language);
  const Tag = small ? "small" : "p";
  return <Tag className={small ? undefined : "token-chart-empty"}><span>{labels.tokens}: {value.tokens}</span>{" · "}<span>{labels.coverage}: {value.coverage}</span></Tag>;
}
type DailyTokenPoint = { date: string; value: number; unpricedCalls?: number; reasoning?: ReasoningDisplay; anthropicCache?: AnthropicCacheDisplay };

function canonicalUtcDay(date: string): number {
  // The native ledger emits canonical YYYY-MM-DD UTC keys. Date.parse alone
  // accepts non-canonical dates and normalizes impossible days into the next month.
  if (!/^\d{4}-\d{2}-\d{2}$/u.test(date)) return NaN;
  const day = Date.parse(date);
  return Number.isFinite(day) && new Date(day).toISOString().slice(0, 10) === date ? day : NaN;
}

export function DailyTokenChart({ label, points, currency, aggregateCostUnknown = false }: { label: string; points: DailyTokenPoint[]; currency?: string; aggregateCostUnknown?: boolean }) {
  const { t, language } = useI18n();
  const validValue = (value: unknown): value is number => currency
    ? typeof value === "number" && Number.isFinite(value) && value >= 0
    : isTokenCount(value);
  const showCoverage = Boolean(currency) && points.some(point => Object.hasOwn(point, "unpricedCalls"));
  const showReasoning = !currency && points.some(point => point.reasoning !== undefined);
  const showAnthropicCache = !currency && points.some(point => point.anthropicCache?.applicable);
  const cacheLabels = anthropicCacheLabels(language);
  const creationValue = (point: DailyTokenPoint) => point.anthropicCache ?? { tokens: t("未知"), coverage: t("未知") };
  const reasonLabels = reasoningLabels(language);
  const reasonValue = (point: DailyTokenPoint) => point.reasoning ?? { tokens: t("未知"), unreported: t("未知") };
  const coverageLabel = language === "en-US" ? "Unpriced requests on date (all currencies)" : "当日未计价请求（所有币种）";
  const priceCoverage = (point: DailyTokenPoint) => isTokenCount(point.unpricedCalls) ? point.unpricedCalls.toLocaleString() : t("未知");
  const checked = points.map(point => ({ ...point, day: canonicalUtcDay(point.date) }));
  // Native daily rows are unique and ascending. Do not silently sort, merge,
  // normalize, or attribute a malformed series to a different UTC day.
  const datesConfirmed = checked.every((point, index) => Number.isFinite(point.day)
    && (index === 0 || checked[index - 1].day < point.day));
  const dated = datesConfirmed ? checked : [];
  const start = dated[0]?.day ?? 0;
  const span = (dated.at(-1)?.day ?? start) - start;
  const xAt = (day: number) => span > 0 ? 50 + (day - start) / span * 610 : 350;
  const largest = dated.reduce((max, point) => validValue(point.value) ? Math.max(max, point.value) : max, 0);
  // Fractional currencies must use their actual positive peak, not a whole-unit
  // floor that makes sub-unit costs visually indistinguishable from zero.
  const max = currency ? largest || 1 : Math.max(1, largest);
  const coordinates: Array<DailyTokenPoint & { x: number; y: number }> = [];
  const runs: string[][] = [[]];
  let previousDay: number | undefined;
  for (const point of dated) {
    if (!Number.isFinite(point.day) || !validValue(point.value)) {
      // Unknown or invalid measurements are not zero or an interpolated value.
      if (runs.at(-1)?.length) runs.push([]);
      previousDay = undefined;
      continue;
    }
    const x = xAt(point.day);
    const y = 150 - point.value / max * 120;
    coordinates.push({ date: point.date, value: point.value, unpricedCalls: point.unpricedCalls, reasoning: point.reasoning, anthropicCache: point.anthropicCache, x, y });
    // Absence of a currency estimate is not a zero, even if other currencies have a point.
    if (currency && previousDay !== undefined && point.day - previousDay !== 86_400_000) runs.push([]);
    runs[runs.length - 1].push(`${x},${y}`);
    previousDay = point.day;
  }
  const format = (value: number) => currency ? tokenMoney(value, currency) : compact(value);
  return <section className="token-chart">
    <h2>{label}</h2>
    {!datesConfirmed && <p className="token-chart-empty" role="status">{language === "en-US"
      ? "Daily date identities are invalid, duplicated, or out of order. The trend is unconfirmed; returned rows are shown for reference only."
      : "每日日期无效、重复或顺序异常，趋势未能确认；返回的数据行仅供参考。"}</p>}
    {currency && aggregateCostUnknown && <p role="status" className="token-chart-empty">{language === "en-US"
      ? "The aggregate cost for this currency is unavailable. Returned daily estimates are shown only as reported; no aggregate amount is inferred."
      : "此币种的总费用估算不可用。仅展示返回的每日估算，不推算总金额。"}</p>}
    {showCoverage && <p>{language === "en-US"
      ? "Daily cost estimates include priced requests only. Unpriced request counts refer to the entire date across all currencies."
      : "每日费用仅包含已计价请求。未计价请求数为当日所有币种的计数。"}</p>}
    {points.length ? <>
      {coordinates.length ? <svg className="token-line-chart" viewBox="0 0 700 185" role="img" aria-label={label}>
        <title>{label}</title>
        {[0, 0.5, 1].map(ratio => <g key={ratio}><line className="token-chart-grid" x1="50" x2="670" y1={150 - ratio * 120} y2={150 - ratio * 120} /><text x="44" y={154 - ratio * 120} textAnchor="end">{format(max * ratio)}</text></g>)}
        {runs.map((run, index) => (currency ? run.length > 1 : run.length > 0) &&
          <polyline key={index} className="token-chart-line" points={run.join(" ")} />)}
        {coordinates.map(point => <circle key={point.date} cx={point.x} cy={point.y} r="3.5" tabIndex={0}><title>{point.date}: {format(point.value)}{showCoverage && (" · " + coverageLabel + ": " + priceCoverage(point))}{showReasoning && (" · " + reasonLabels.tokens + ": " + reasonValue(point).tokens + " · " + reasonLabels.unreported + ": " + reasonValue(point).unreported)}{showAnthropicCache && (" · " + cacheLabels.tokens + ": " + creationValue(point).tokens + " · " + cacheLabels.coverage + ": " + creationValue(point).coverage)}</title></circle>)}
        <text x={xAt(dated[0].day)} y="178" textAnchor={dated.length === 1 ? "middle" : "start"}>{dated[0].date}</text>
        {dated.length > 1 && <text x={xAt(dated[dated.length - 1].day)} y="178" textAnchor="end">{dated[dated.length - 1].date}</text>}
      </svg> : datesConfirmed ? <p className="token-chart-empty">{language === "en-US"
        ? "No measured daily values are available." : "没有可用的每日实测数值。"}</p> : null}
      {coordinates.length > 0 && coordinates.length < points.length && <p className="token-chart-empty">{language === "en-US"
        ? "Missing or invalid daily data is not plotted." : "缺失或无效的每日数据未绘入图表。"}</p>}
      <details className="token-chart-data"><summary>{t("查看图表数据")}</summary><table><thead><tr><th>{t("日期（UTC）")}</th><th>{currency ? t("预估费用") : "Tokens"}</th>{showCoverage && <th>{coverageLabel}</th>}{showReasoning && <><th>{reasonLabels.tokens}</th><th>{reasonLabels.unreported}</th></>}{showAnthropicCache && <><th>{cacheLabels.tokens}</th><th>{cacheLabels.coverage}</th></>}</tr></thead><tbody>{points.map((point, index) => <tr key={datesConfirmed ? point.date : index}><td>{point.date}</td><td>{!validValue(point.value) ? t("未知") : currency ? format(point.value) : point.value.toLocaleString()}</td>{showCoverage && <td>{priceCoverage(point)}</td>}{showReasoning && <><td>{reasonValue(point).tokens}</td><td>{reasonValue(point).unreported}</td></>}{showAnthropicCache && <><td>{creationValue(point).tokens}</td><td>{creationValue(point).coverage}</td></>}</tr>)}</tbody></table></details>
    </> : <p className="token-chart-empty">{t("当前筛选没有可按日期展示的请求。")}</p>}
  </section>;
}

export function isTokenCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function cacheBreakdownValue(totals: TokenTotals, language: UiLanguage, unknown: string) {
  const { calls, cached_input_tokens: cached, unknown_cache_calls: missing } = totals;
  if (calls === 0) return { value: 0, text: "—" };
  if (!isTokenCount(cached)) return { value: 0, text: unknown };
  const english = language === "en-US";
  const known = cached.toLocaleString();
  if (!Number.isInteger(missing) || missing < 0 || missing > calls || (missing === calls && cached > 0)) {
    return !cached ? { value: 0, text: unknown } : {
      value: cached,
      text: english ? known + " known (reporting coverage unknown)" : known + "（已知小计；上报覆盖未知）",
    };
  }
  if (missing === 0) return { value: cached, text: known };
  const count = missing.toLocaleString();
  const missingLabel = english
    ? count + (missing === 1 ? " request" : " requests") + " with unreported cache usage"
    : count + " 次未报告";
  if (missing === calls) {
    return { value: 0, text: english ? unknown + " (" + missingLabel + ")" : unknown + "（" + missingLabel + "）" };
  }
  return {
    value: cached,
    text: english ? known + " known (" + missingLabel + ")" : known + "（已知小计；" + missingLabel + "）",
  };
}

export function TokenBreakdown({ totals }: { totals: TokenTotals }) {
  const { t, language } = useI18n();
  const noCalls = totals.calls === 0;
  const unknown = t("未知");
  const countText = (value: unknown) => noCalls ? "—" : isTokenCount(value) ? value.toLocaleString() : unknown;
  const cache = cacheBreakdownValue(totals, language, unknown);
  const inputLabel = language === "en-US" ? "Input tokens" : "总输入";
  const inputText = countText(totals.input_tokens);
  // The aggregate puts input without cache telemetry in this bucket for pricing.
  // Only name it wholly uncached when all requests report a cache value.
  const hasCalls = isTokenCount(totals.calls) && totals.calls > 0;
  const completeCache = hasCalls && totals.unknown_cache_calls === 0 && isTokenCount(totals.cached_input_tokens);
  const uncachedLabel = completeCache ? t("普通输入") : language === "en-US"
    ? "Uncached or unclassified input" : "未缓存或未分类输入";
  const parts = [
    { key: "input", label: uncachedLabel, value: totals.uncached_input_tokens, text: countText(totals.uncached_input_tokens) },
    { key: "cache", label: t("缓存输入"), ...cache },
    { key: "output", label: t("输出"), value: totals.output_tokens, text: countText(totals.output_tokens) },
  ];
  const [ordinary, cached, input, output, total] = [
    totals.uncached_input_tokens, totals.cached_input_tokens, totals.input_tokens, totals.output_tokens, totals.total_tokens,
  ];
  const accounted = hasCalls && isTokenCount(ordinary) && isTokenCount(cached)
    && isTokenCount(input) && isTokenCount(output) && ordinary + cache.value === input
    ? input + output
    : undefined;
  const chartTotal = isTokenCount(accounted) && isTokenCount(total) && total >= accounted ? total : undefined;
  // An upstream total can exceed input + output. Keep the difference visible,
  // without attributing it to cache, reasoning, or another billed category.
  if (chartTotal !== undefined && accounted !== undefined && chartTotal > accounted) {
    const difference = chartTotal - accounted;
    parts.push({
      key: "unclassified",
      label: language === "en-US" ? "Not classified as input or output" : "未归入输入或输出",
      value: difference,
      text: countText(difference),
    });
  }
  const unavailable = !noCalls && chartTotal === undefined
    ? language === "en-US" ? "Token proportions unavailable because counts are missing or inconsistent." : "计数缺失或无法核对，无法展示 Token 占比。"
    : "";
  const description = [`${inputLabel}: ${inputText}`, ...parts.map(part => `${part.label}: ${part.text}`), unavailable].filter(Boolean).join(" · ");
  return <section className="token-chart token-breakdown"><h2>{t("Token 构成")}</h2>
    <div className="token-stacked-bar" role="img" aria-label={description}>{parts.map(part => <span key={part.key} className={`token-part-${part.key}`} style={{ width: `${chartTotal && isTokenCount(part.value) ? part.value / chartTotal * 100 : 0}%` }} />)}</div>
    <dl className="token-breakdown-values"><div><dt>{inputLabel}</dt><dd>{inputText}</dd></div>{parts.map(part => <div key={part.key}><dt><span className={`token-swatch token-part-${part.key}`} />{part.label}</dt><dd>{part.text}</dd></div>)}</dl>
    {unavailable && <p className="token-chart-empty">{unavailable}</p>}
    <p>{t("输入包含缓存输入；输出包含 API 报告的思考 Tokens。未报告的缓存按普通输入估算费用。")}</p>
  </section>;
}

function rankingModelIdentities(models: TokenModelTotals[]) {
  // A visual row and an accessible name both collapse whitespace. Keep the
  // underlying selector key untouched; this only identifies the choice.
  const visible = (text: string) => text.trim().replace(/\s+/gu, " ");
  const names = new Map<string, { count: number; providers: Map<string, number> }>();
  for (const model of models) {
    const name = visible(model.name);
    const provider = visible(model.provider);
    const group = names.get(name) ?? { count: 0, providers: new Map<string, number>() };
    group.count += 1;
    group.providers.set(provider, (group.providers.get(provider) ?? 0) + 1);
    names.set(name, group);
  }
  return (model: TokenModelTotals) => {
    const group = names.get(visible(model.name));
    const addProvider = (group?.count ?? 0) > 1;
    const addModelId = (group?.providers.get(visible(model.provider)) ?? 0) > 1;
    return {
      accessibleName: [model.name, ...(addProvider ? [model.provider] : []), ...(addModelId ? [model.model] : [])].join(" · "),
      addModelId,
    };
  };
}

type ModelRankingTotals = Pick<TokenTotals, "calls" | "total_tokens">;

function modelRankingNote(models: TokenModelTotals[], totals: ModelRankingTotals | undefined, language: UiLanguage) {
  const en = language === "en-US";
  if (!models.length) {
    return totals?.calls === 0 && totals.total_tokens === 0
      ? en ? "No model usage for these filters." : "当前筛选没有模型用量。"
      : en ? "No model rows were returned. A usage ranking is unavailable." : "本次未返回模型明细，无法确认用量排行。";
  }
  const limited = en
    ? "Only returned models are shown. They cannot be confirmed as a complete breakdown of the reported usage."
    : "仅展示本次返回的模型，无法确认它们覆盖汇总中的全部用量。";
  if (!totals || !isTokenCount(totals.calls) || !isTokenCount(totals.total_tokens) || totals.calls === 0) return limited;
  let callsLeft = totals.calls, tokensLeft = totals.total_tokens;
  const seen = new Set<string>();
  for (const row of models) {
    if (!row.model_key || seen.has(row.model_key) || !isTokenCount(row.calls) || !isTokenCount(row.total_tokens)
      || (row.calls === 0 && row.total_tokens > 0) || row.calls > callsLeft || row.total_tokens > tokensLeft) return limited;
    seen.add(row.model_key);
    // Compare then subtract: no potentially imprecise overflowing sum or inferred rows.
    callsLeft -= row.calls;
    tokensLeft -= row.total_tokens;
  }
  return callsLeft === 0 && tokensLeft === 0 ? null : limited;
}

export function TokenModelRanking({ models, totals, selectModel }: { models: TokenModelTotals[]; totals?: ModelRankingTotals; selectModel: (key: string) => void }) {
  const { t, language } = useI18n();
  const note = modelRankingNote(models, totals, language);
  const max = models.reduce((largest, model) => isTokenCount(model.total_tokens) ? Math.max(largest, model.total_tokens) : largest, 1);
  const identityFor = rankingModelIdentities(models);
  return <div className="token-chart"><section className="token-ranking-main"><h2>{t("模型用量排行")}</h2>
    {note && <p className="token-chart-empty">{note}</p>}
    {models.length > 0 && <p>{t("选择模型可筛选全部统计和导出。")}</p>}
    <div className="token-model-ranking">{models.map(model => {
      const { accessibleName, addModelId } = identityFor(model);
      return <button type="button" key={model.model_key} onClick={() => selectModel(model.model_key)} aria-label={`${t("筛选模型")} ${accessibleName}`}>
        <span className="token-model-name"><strong>{model.name}</strong><small>{model.provider}{addModelId && <> · <bdi>{model.model}</bdi></>} · {isTokenCount(model.calls) ? model.calls.toLocaleString() : t("未知")} {t("次调用")}</small>{hasReasoningTelemetry(model) && <small><ReasoningUsage total={model} /></small>}{model.provider === "anthropic" && <AnthropicCacheUsage total={model} compact />}</span>
        <span className="token-ranking-bar"><span style={{ width: `${isTokenCount(model.total_tokens) ? model.total_tokens / max * 100 : 0}%` }} /></span>
        <span className="token-model-value">{isTokenCount(model.total_tokens) ? compact(model.total_tokens) : t("未知")}<small>{tokenCostText(model.costs, t("未知"), t("尚未计价"))}</small></span>
      </button>;
    })}</div></section>
    {models.length > 0 && <ModelUsageComparison models={models}/>}
  </div>;
}

const TOTAL_SOURCE_BUCKETS = ["api", "derived", "unknown"] as const;
function confirmedTotalSources(totals: TokenTotals) {
  const values = totals.total_sources;
  if (!values || typeof values !== "object" || Array.isArray(values)
    || !Number.isSafeInteger(totals.calls) || totals.calls <= 0) return null;
  if (Object.entries(values).some(([key, count]) =>
    !TOTAL_SOURCE_BUCKETS.some(bucket => bucket === key) || !Number.isSafeInteger(count) || count < 0)) return null;
  // The native map is sparse. A missing bucket is zero only if the whole map reconciles.
  const counts = TOTAL_SOURCE_BUCKETS.map(bucket => Object.hasOwn(values, bucket) ? values[bucket]! : 0);
  const sum = counts.reduce((total, count) => total + count, 0);
  return Number.isSafeInteger(sum) && sum === totals.calls ? counts : null;
}

const COMPARISON_PAGE_SIZE = 20;

function ModelUsageComparison({ models }: { models: TokenModelTotals[] }) {
  const { t, language } = useI18n();
  const en = language === "en-US";
  const panel = useId();
  const [page, setPage] = useState<number | null>(null);
  const last = Math.max(0, Math.ceil(models.length / COMPARISON_PAGE_SIZE) - 1);
  useEffect(() => { setPage(previous => previous === null ? null : Math.min(previous, last)); }, [last]);
  const current = Math.min(page ?? 0, last);
  const from = current * COMPARISON_PAGE_SIZE;
  const formatter = new Intl.NumberFormat(language);
  const count = (value: unknown) => isTokenCount(value) ? formatter.format(value) : t("未知");
  const tableName = en ? "Exact model usage" : "各模型精确用量";
  // This disclosure only reads the current report; don't load or build another
  // list of model rows while it is closed. Preserve its source order when paging.
  return <div className="token-chart-data token-model-comparison">
    <button type="button" className="secondary-button" aria-expanded={page !== null} aria-controls={panel}
      onClick={() => setPage(page === null ? 0 : null)}>
      {en ? "Compare exact model usage" : "比较各模型明细"}
    </button>
    <div id={panel} hidden={page === null}>
      {page !== null && <>
        <div className="token-comparison-scroll" role="region" tabIndex={0} aria-label={tableName}>
          <table aria-label={tableName}><thead><tr>{(en
            ? ["Model / provider", "Requests", "Input tokens", "Output tokens", "Total tokens", "Total source (requests)"]
            : ["模型 / 提供方", "请求数", "输入 Tokens", "输出 Tokens", "总 Tokens", "总量来源（请求数）"]
          ).map(title => <th key={title} scope="col">{title}</th>)}</tr></thead><tbody>
            {models.slice(from, from + COMPARISON_PAGE_SIZE).map(row => {
              const sources = confirmedTotalSources(row);
              return <tr key={row.model_key}><th scope="row">{row.name || row.model} <small>{row.provider} · {row.model}</small></th>
                <td>{count(row.calls)}</td><td>{count(row.input_tokens)}</td><td>{count(row.output_tokens)}</td><td>{count(row.total_tokens)}</td>
                <td>{sources ? (en
                  ? "API: " + count(sources[0]) + " · Derived: " + count(sources[1]) + " · Unrecorded: " + count(sources[2])
                  : "API：" + count(sources[0]) + " · 推算：" + count(sources[1]) + " · 未记录：" + count(sources[2])) : t("未知")}</td>
              </tr>;
            })}
          </tbody></table>
        </div>
        {last > 0 && <div className="token-comparison-pages">
          <button className="secondary-button" type="button" disabled={current === 0}
            aria-label={en ? "Previous model details page" : "上一页模型明细"} onClick={() => setPage(current - 1)}>{en ? "Previous" : "上一页"}</button>
          <span aria-live="polite">{en ? "Page " + (current + 1) + " of " + (last + 1) : "第 " + (current + 1) + " / " + (last + 1) + " 页"}</span>
          <button className="secondary-button" type="button" disabled={current === last}
            aria-label={en ? "Next model details page" : "下一页模型明细"} onClick={() => setPage(current + 1)}>{en ? "Next" : "下一页"}</button>
        </div>}
      </>}
    </div>
  </div>;
}

export function TokenProvenance({ totals }: { totals: TokenTotals }) {
  const { t, language } = useI18n();
  const sources = confirmedTotalSources(totals);
  // The native ledger already includes sampling calls in api_calls. Older
  // receipts omit this optional metadata, and omission is not measured zero.
  const sampling = totals.mcp_sampling_calls;
  const samplingConfirmed = isTokenCount(sampling) && isTokenCount(totals.api_calls)
    && isTokenCount(totals.calls) && sampling <= totals.api_calls && totals.api_calls <= totals.calls;
  const headings = language === "en-US" ? ["Reported total", "Derived total", "Unrecorded source"] : ["API 返回总量", "推算总量", "来源未记录"];
  // A source is a subset of requests. Preserve an independently reported count
  // when the overall count is absent, but never confirm a subset larger than it.
  return <section className="token-chart"><h2>{t("计数来源")}</h2><dl className="token-provenance">{[
    [t("API 实测"), totals.api_calls], [t("混合计数"), totals.mixed_calls], [t("本地估算"), totals.local_calls], [t("历史汇总"), totals.historical_calls],
  ].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{isTokenCount(value) && (!isTokenCount(totals.calls) || value <= totals.calls) ? `${value.toLocaleString()} ${t("次调用")}` : t("未知")}</dd></div>)}</dl>
    {Object.hasOwn(totals, "mcp_sampling_calls") && <dl className="token-provenance">
      <div><dt>{language === "en-US" ? "MCP sampling (included in API-reported requests)" : "MCP 采样（已计入 API 报告的请求）"}</dt>
        <dd>{samplingConfirmed ? sampling.toLocaleString() + (language === "en-US" ? sampling === 1 ? " request" : " requests" : " 次请求") : t("未知")}</dd></div>
    </dl>}
    {sources && <><h3>{language === "en-US" ? "Total-token source (requests)" : "总 Token 来源（请求数）"}</h3>
      <dl className="token-provenance token-total-sources">{headings.map((label,index)=><div key={label}><dt>{label}</dt><dd>{sources[index].toLocaleString()}</dd></div>)}</dl></>}
    <p>{t("API 未返回的字段才使用本地估算；历史汇总的计数精度无法追溯。")}</p>
  </section>;
}
