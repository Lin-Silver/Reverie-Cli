// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import { DailyTokenChart, tokenMoney } from "./TokenUsageCharts";
import type { TokenStatisticsData, TokenTotals } from "./types";

const label = "预估费用趋势（UTC）";
function markerLocations(chart: HTMLElement) {
  return Array.from(chart.querySelectorAll("circle"), point => [point.getAttribute("cx"), point.getAttribute("cy")].join(","));
}
function chartLines(chart: HTMLElement) {
  return Array.from(chart.querySelectorAll("polyline"), line => line.getAttribute("points"));
}
const totals: TokenTotals = {
  calls: 1, input_tokens: 10, uncached_input_tokens: 10, cached_input_tokens: 0, output_tokens: 2,
  total_tokens: 12, api_calls: 1, mixed_calls: 0, local_calls: 0, historical_calls: 0,
  unknown_cache_calls: 0, unpriced_calls: 0, costs: {},
};
const charged = (date: string, costs: Record<string, number>, unpriced_calls=0) => ({ ...totals, date, costs, unpriced_calls });
afterEach(cleanup);

it("does not join USD estimates over a date that only has other-currency or unpriced requests", async () => {
  const fixture: TokenStatisticsData = {
    filters: {}, timezone: "UTC", excluded_historical_calls: 0, warnings: [],
    totals: { ...totals, calls: 6, input_tokens: 60, uncached_input_tokens: 60, output_tokens: 12, total_tokens: 72, api_calls: 6, unpriced_calls: 1,
      costs: { USD: 0.009, CNY: 0.2 } },
    daily: [
      charged("2028-02-27", { USD: 0.004 }),
      charged("2028-02-28", { USD: 0 }),
      { ...charged("2028-02-29", { CNY: 0.2 }, 1), calls: 2, input_tokens: 20, uncached_input_tokens: 20, output_tokens: 4, total_tokens: 24, api_calls: 2 },
      charged("2028-03-01", { USD: 0.003 }),
      charged("2028-03-02", { USD: 0.002 }),
    ],
    models: [], prices: {}, options: { projects: [], sessions: [], models: [] },
  };
  const request = vi.fn(async () => ({ type: "token.statistics", statistics: fixture }));
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="zh-CN"><TokenStatistics projectRoot="C:/synthetic-usage" /></I18nProvider>);
  const usd = await screen.findByRole("img", { name: label + " · USD" });
  const cny = screen.getByRole("img", { name: label + " · CNY" });
  const usdPanel = within(usd.closest("section")!);
  expect(usdPanel.getByText(tokenMoney(0, "USD"), { selector: "td" })).toBeTruthy();
  expect(usdPanel.queryByText("2028-02-29", { selector: "td" })).toBeNull();
  expect(within(cny.closest("section")!).getByText("2028-02-29", { selector: "td" })).toBeTruthy();
  expect(within(cny.closest("section")!).getByText(tokenMoney(0.2, "CNY"), { selector: "td" })).toBeTruthy();
  expect(request.mock.calls).toEqual([["getTokenStatistics", { projectRoot: "C:/synthetic-usage", filters: {} }]]);
  const [first, zero, afterGap, last] = markerLocations(usd);
  expect(chartLines(usd)).toEqual([[first, zero].join(" "), [afterGap, last].join(" ")]);
});

it("keeps isolated measured estimates as keyboard-focusable points without connecting missing UTC dates", () => {
  render(<I18nProvider language="zh-CN"><DailyTokenChart label={label} currency="USD"
    points={[{ date: "2026-12-31", value: 0 }, { date: "2027-01-02", value: 0.006 }]} /></I18nProvider>);
  const chart = screen.getByRole("img", { name: label });
  expect(chart.querySelectorAll('circle[tabindex="0"]')).toHaveLength(2);
  expect(screen.getByText(tokenMoney(0, "USD"), { selector: "td" })).toBeTruthy();
  expect(screen.queryByText("2027-01-01", { selector: "td" })).toBeNull();
  expect(chartLines(chart)).toEqual([]);
});

it("does not change the connected series or UTC horizontal position for the Tokens chart", () => {
  render(<I18nProvider language="zh-CN"><DailyTokenChart label="Token test"
    points={[{ date: "2028-02-28", value: 12 }, { date: "2028-03-01", value: 20 }, { date: "2028-03-02", value: 35 }]} /></I18nProvider>);
  const chart = screen.getByRole("img", { name: "Token test" });
  const markers = markerLocations(chart);
  const [x0,x1,x2] = markers.map(marker => Number(marker.split(",")[0]));
  expect((x1-x0)/(x2-x0)).toBeCloseTo(2/3);
  expect(chartLines(chart)).toEqual([markers.join(" ")]);
});
it("does not present a positive sub-micro-unit estimate as a known zero", () => {
  const zero = tokenMoney(0, "USD");
  const leastDisplayUnit = tokenMoney(0.000001, "USD");
  render(<DailyTokenChart label="USD precision" currency="USD"
    points={[{date:"2028-02-28",value:0},{date:"2028-02-29",value:0.0000001},{date:"2028-03-01",value:0.000001}]}/>);
  const rows=screen.getAllByRole("row").slice(1);
  expect(rows.map(row=>row.querySelectorAll("td")[1].textContent)).toEqual([zero,"< "+leastDisplayUnit,leastDisplayUnit]);
  const chart=screen.getByRole("img",{name:"USD precision"});
  expect(chart.querySelectorAll("circle title")[1]?.textContent).toBe("2028-02-29: < "+leastDisplayUnit);
});
it.each(["USD","CNY"])("keeps the %s formatter's nonzero rounding and rejects invalid legacy values", (currency) => {
  const legacy = new Intl.NumberFormat(undefined,{style:"currency",currency,maximumFractionDigits:6});
  expect(tokenMoney(0,currency)).toBe(legacy.format(0));
  expect(tokenMoney(0.0000001,currency)).toBe("< "+legacy.format(0.000001));
  expect(tokenMoney(0.00000049,currency)).toBe("< "+legacy.format(0.000001));
  expect(tokenMoney(0.0000005,currency)).toBe(legacy.format(0.0000005));
  expect(tokenMoney(0.0000009,currency)).toBe(legacy.format(0.0000009));
  for(const value of [null,undefined,NaN,Infinity,-0.0000001]) expect(tokenMoney(value as number,currency)).toBe("-");
});
