// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import { TokenBreakdown, TokenProvenance } from "./TokenUsageCharts";
import type { TokenTotals } from "./types";

afterEach(cleanup);

const totals: TokenTotals = {
  calls: 2, input_tokens: 120, uncached_input_tokens: 120, cached_input_tokens: 0,
  output_tokens: 30, total_tokens: 150, api_calls: 2, mixed_calls: 0, local_calls: 0,
  historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 0, costs: {},
};

function show(value: TokenTotals, language: UiLanguage, cacheLabel: string) {
  const { container } = render(<I18nProvider language={language}><TokenBreakdown totals={value} /></I18nProvider>);
  const chart = screen.getByRole("img");
  const term = within(container).getByText(cacheLabel, { selector: "dt" });
  const legend = term.parentElement?.querySelector("dd");
  const width = chart.querySelector<HTMLElement>(".token-part-cache")!.style.width;
  return { chart, legend, width };
}

it("keeps a real measured zero distinct", () => {
  const { chart, legend, width } = show(totals, "zh-CN", "缓存输入");
  expect(legend?.textContent).toBe("0");
  expect(chart.getAttribute("aria-label")).toContain("缓存输入: 0");
  expect(width).toBe("0%");
});

it.each([
  ["zh-CN", "缓存输入", "未知（2 次未报告）"],
  ["en-US", "Cached input", "Unknown (2 requests with unreported cache usage)"],
] as const)("shows fully unreported cache as unknown in %s without inventing a segment", (language, label, expected) => {
  const { chart, legend, width } = show({ ...totals, unknown_cache_calls: 2 }, language, label);
  expect(legend?.textContent).toBe(expected);
  expect(chart.getAttribute("aria-label")).toContain(label + ": " + expected);
  expect(width).toBe("0%");
});

it.each([
  ["zh-CN", "缓存输入", "40（已知小计；1 次未报告）"],
  ["en-US", "Cached input", "40 known (1 request with unreported cache usage)"],
] as const)("labels a known nonzero mixed subtotal in %s and keeps the same numeric proportion", (language, label, expected) => {
  const { chart, legend, width } = show({ ...totals, uncached_input_tokens: 80, cached_input_tokens: 40, unknown_cache_calls: 1 }, language, label);
  expect(legend?.textContent).toBe(expected);
  expect(chart.getAttribute("aria-label")).toContain(label + ": " + expected);
  expect(Number.parseFloat(width)).toBeCloseTo(40 / (80 + 40 + 30) * 100);
});

it("does not imply cache was measured when the component has no requests", () => {
  const { chart, legend, width } = show({ ...totals, calls: 0, input_tokens: 0, uncached_input_tokens: 0, output_tokens: 0, total_tokens: 0 }, "zh-CN", "缓存输入");
  expect(legend?.textContent).toBe("—");
  expect(chart.getAttribute("aria-label")).toContain("缓存输入: —");
  expect(width).toBe("0%");
});

it("treats an old zero subtotal with no reporting-count field as unknown", () => {
  const legacy: Partial<TokenTotals> = { ...totals };
  delete legacy.unknown_cache_calls;
  const { chart, legend, width } = show(legacy as TokenTotals, "en-US", "Cached input");
  expect(legend?.textContent).toBe("Unknown");
  expect(chart.getAttribute("aria-label")).toContain("Cached input: Unknown");
  expect(width).toBe("0%");
});

it("retains an old positive subtotal but does not invent a missing count", () => {
  const legacy: Partial<TokenTotals> = { ...totals, uncached_input_tokens: 80, cached_input_tokens: 40 };
  delete legacy.unknown_cache_calls;
  const { chart, legend, width } = show(legacy as TokenTotals, "en-US", "Cached input");
  expect(legend?.textContent).toBe("40 known (reporting coverage unknown)");
  expect(chart.getAttribute("aria-label")).toContain("Cached input: 40 known (reporting coverage unknown)");
  expect(Number.parseFloat(width)).toBeCloseTo(40 / 150 * 100);
});

it("handles an older response without a cached-token value without treating it as zero", () => {
  const legacy: Partial<TokenTotals> = { ...totals };
  delete legacy.cached_input_tokens;
  const { chart, legend, width } = show(legacy as TokenTotals, "zh-CN", "缓存输入");
  expect(legend?.textContent).toBe("未知");
  expect(chart.getAttribute("aria-label")).toContain("缓存输入: 未知");
  expect(width).toBe("0%");
});

it("keeps an existing positive subtotal when the reported request coverage contradicts it", () => {
  const { chart, legend, width } = show({ ...totals, uncached_input_tokens: 80, cached_input_tokens: 40, unknown_cache_calls: 2 }, "en-US", "Cached input");
  expect(legend?.textContent).toBe("40 known (reporting coverage unknown)");
  expect(chart.getAttribute("aria-label")).toContain("Cached input: 40 known (reporting coverage unknown)");
  expect(Number.parseFloat(width)).toBeCloseTo(40 / 150 * 100);
});

it.each([
  ["zh-CN","API 实测","混合计数","历史汇总","未知","0 次调用"],
  ["en-US","API reported","Mixed counts","Historical aggregate","Unknown","0 requests"],
] as const)("does not convert missing or null provenance counts to a measured zero (%s)",(language,missing,explicitZero,nullLabel,unknown,known)=>{
  const legacy:Partial<TokenTotals>={...totals};
  delete legacy.api_calls;
  const {container}=render(<I18nProvider language={language}><TokenProvenance totals={{...legacy,historical_calls:null} as unknown as TokenTotals}/></I18nProvider>);
  const groups=[...container.querySelectorAll(".token-provenance > div")];
  expect(groups).toHaveLength(4);
  const read=(i:number)=>groups[i].querySelector("dd")?.textContent;
  expect(groups[0].querySelector("dt")?.textContent).toBe(missing);
  expect(groups[1].querySelector("dt")?.textContent).toBe(explicitZero);
  expect(groups[3].querySelector("dt")?.textContent).toBe(nullLabel);
  expect(read(0)).toBe(unknown);
  expect(read(1)).toBe(known);
  expect(read(3)).toBe(unknown);
});
const renderTotalSource = (total_sources: unknown) => render(
  <I18nProvider language="en-US"><TokenProvenance totals={{...totals,calls:5,api_calls:5,total_sources} as TokenTotals}/></I18nProvider>
);

it("distinguishes reported, derived and unrecorded total-token evidence in a complete receipt",()=>{
  const {container}=renderTotalSource({api:2,derived:2,unknown:1});
  const sources=container.querySelector(".token-total-sources")!;
  expect(sources).toBeTruthy();
  expect(Array.from(sources.querySelectorAll("dt"),node=>node.textContent)).toEqual(["Reported total","Derived total","Unrecorded source"]);
  expect(Array.from(sources.querySelectorAll("dd"),node=>node.textContent)).toEqual(["2","2","1"]);
});
it("retains a demonstrable zero for omitted buckets when all requests reconcile",()=>{
  const {container}=renderTotalSource({api:5});
  expect(Array.from(container.querySelectorAll(".token-total-sources dd"),node=>node.textContent)).toEqual(["5","0","0"]);
});
it.each([undefined,null,{}, {api:3,derived:1}, {api:5,unknown:null}, {api:5,other:0}, {api:4,derived:1.5}])(
 "does not report precise provenance counts from missing or inconsistent metadata (%j)",value=>{
  const {container}=renderTotalSource(value);
  expect(container.querySelector(".token-total-sources")).toBeNull();
 });
