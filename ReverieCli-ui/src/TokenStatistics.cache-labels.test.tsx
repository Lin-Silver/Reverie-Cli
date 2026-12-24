// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import { TokenBreakdown } from "./TokenUsageCharts";
import type { TokenStatisticsData, TokenTotals } from "./types";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const mixed: TokenTotals = {
  calls: 2, input_tokens: 120, uncached_input_tokens: 80, cached_input_tokens: 40,
  output_tokens: 30, total_tokens: 153, api_calls: 2, mixed_calls: 0, local_calls: 0,
  historical_calls: 0, unknown_cache_calls: 1, unpriced_calls: 2, costs: {},
};
const measured: TokenTotals = {
  ...mixed, calls: 1, input_tokens: 50, uncached_input_tokens: 50, cached_input_tokens: 0,
  output_tokens: 9, total_tokens: 59, api_calls: 1, unknown_cache_calls: 0, unpriced_calls: 1,
};

function breakdown() {
  const chart = within(screen.getByRole("img", { name: /Cached input:|缓存输入:/ }).closest("section")!);
  return {
    image: chart.getByRole("img"),
    amount(label: string) { return chart.getByText(label, { selector: "dt" }).parentElement?.querySelector("dd")?.textContent; },
  };
}

it.each([
  ["en-US", "Input tokens", "Uncached or unclassified input", "Cached input", "40 known (1 request with unreported cache usage)"],
  ["zh-CN", "总输入", "未缓存或未分类输入", "缓存输入", "40（已知小计；1 次未报告）"],
] as const)("keeps exact input and labels the partially classified subtotal in %s", (language: UiLanguage, total, uncached, cache, cacheText) => {
  render(<I18nProvider language={language}><TokenBreakdown totals={mixed} /></I18nProvider>);
  const chart = breakdown();
  expect(chart.amount(total)).toBe("120");
  expect(chart.amount(uncached)).toBe("80");
  expect(chart.amount(cache)).toBe(cacheText);
  expect(chart.image.getAttribute("aria-label")).toContain(total + ": 120");
  expect(chart.image.getAttribute("aria-label")).toContain(uncached + ": 80");
  expect(Array.from(chart.image.children)).toHaveLength(4);
  expect(chart.amount(language === "en-US" ? "Not classified as input or output" : "未归入输入或输出")).toBe("3");
  expect(Number.parseFloat(chart.image.querySelector<HTMLElement>(".token-part-cache")!.style.width)).toBeCloseTo(40 / 153 * 100);
});

it("does not treat a legacy subtotal with missing coverage as measured uncached input", () => {
  const legacy: Partial<TokenTotals> = { ...measured };
  delete legacy.unknown_cache_calls;
  render(<I18nProvider language="en-US"><TokenBreakdown totals={legacy as TokenTotals} /></I18nProvider>);
  const chart = breakdown();
  expect(chart.amount("Input tokens")).toBe("50");
  expect(chart.amount("Uncached or unclassified input")).toBe("50");
  expect(chart.amount("Cached input")).toBe("Unknown");
});

it("uses the selected model's returned cache coverage and input count rather than the previous aggregate", async () => {
  const item = { id: "synthetic::zero-cache", name: "Measured model", provider: "synthetic" };
  const reportFor = (totals: TokenTotals, filters: TokenStatisticsData["filters"]): TokenStatisticsData => ({
    totals, filters, models: [{ ...measured, model_key: item.id, model: "zero-cache", name: item.name, provider: item.provider, price: null }],
    daily: [], prices: {}, timezone: "UTC", excluded_historical_calls: 0, warnings: [],
    options: { projects: [], sessions: [], models: [item] },
  });
  const request = vi.fn(async (_action: string, payload: { filters: TokenStatisticsData["filters"] }) => ({
    type: "token.statistics", statistics: reportFor(payload.filters.model ? measured : mixed, payload.filters),
  }));
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot="C:/Synthetic" /></I18nProvider>);
  await screen.findByText("Uncached or unclassified input", { selector: "dt" });
  expect(breakdown().amount("Input tokens")).toBe("120");

  const ranking = within(screen.getByRole("heading", { name: "Usage by model" }).closest("section")!);
  fireEvent.click(ranking.getByRole("button"));
  await screen.findByText("Uncached input", { selector: "dt" });
  expect(request).toHaveBeenLastCalledWith("getTokenStatistics", { projectRoot: "C:/Synthetic", filters: { model: item.id } });
  const chart = breakdown();
  expect(chart.amount("Input tokens")).toBe("50");
  expect(chart.amount("Uncached input")).toBe("50");
  expect(chart.amount("Cached input")).toBe("0");
});
