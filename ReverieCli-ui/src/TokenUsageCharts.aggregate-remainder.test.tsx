// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import { TokenBreakdown } from "./TokenUsageCharts";
import type { TokenTotals } from "./types";

afterEach(cleanup);
const totals: TokenTotals = {
  calls: 2, input_tokens: 120, uncached_input_tokens: 80, cached_input_tokens: 40,
  output_tokens: 30, total_tokens: 180, api_calls: 2, mixed_calls: 0, local_calls: 0,
  historical_calls: 0, unknown_cache_calls: 1, unpriced_calls: 2, costs: {}, total_sources: { api: 2 },
};

function show(overrides: Partial<TokenTotals> = {}, language: UiLanguage = "en-US") {
  render(<I18nProvider language={language}><TokenBreakdown totals={{...totals,...overrides}} /></I18nProvider>);
  const chart = screen.getByRole("img");
  const width = (kind: string) => Number.parseFloat(chart.querySelector<HTMLElement>(".token-part-" + kind)!.style.width);
  return {chart,width};
}

it.each([
  ["en-US","Not classified as input or output"],
  ["zh-CN","未归入输入或输出"],
] as const)("does not hide the unattributed part of an authoritative total (%s)",(language,label)=>{
  const {chart,width}=show({},language);
  expect(screen.getByText(label,{selector:"dt"}).parentElement?.querySelector("dd")?.textContent).toBe("30");
  expect(chart.getAttribute("aria-label")).toContain(label + ": 30");
  expect(width("input")).toBeCloseTo(80 / 180 * 100);
  expect(width("cache")).toBeCloseTo(40 / 180 * 100);
  expect(width("output")).toBeCloseTo(30 / 180 * 100);
  expect(width("unclassified")).toBeCloseTo(30 / 180 * 100);
});

it("does not invent a fourth slice when the total exactly reconciles",()=>{
  const {chart,width}=show({total_tokens:150});
  expect(chart.querySelector(".token-part-unclassified")).toBeNull();
  expect(width("cache")).toBeCloseTo(40 / 150 * 100);
  expect(chart.getAttribute("aria-label")).not.toContain("Token proportions unavailable");
});

it.each([{total_tokens:145},{uncached_input_tokens:90}])("withholds percentages instead of renormalizing contradictory totals",overrides=>{
  const {chart,width}=show(overrides);
  expect(chart.querySelector(".token-part-unclassified")).toBeNull();
  expect(chart.getAttribute("aria-label")).toContain("Token proportions unavailable");
  expect(width("input")).toBe(0);
  expect(width("cache")).toBe(0);
  expect(width("output")).toBe(0);
});
