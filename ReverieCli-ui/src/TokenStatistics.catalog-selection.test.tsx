// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenStatisticsData, TokenPrice } from "./types";

const projectRoot = "C:/fixture/price-catalog-only";
const a = "fixture::a", b = "fixture::b";
const initialA: TokenPrice = { currency: "USD", input: 1, cached_input: 0, output: 3 };
const initialB: TokenPrice = { currency: "USD", input: 6, cached_input: 1, output: 7 };
const request = vi.fn();
function report(ids: string[]) {
  const statistics: TokenStatisticsData = {
    filters: {},
    totals: { calls: 0, input_tokens: 0, uncached_input_tokens: 0, cached_input_tokens: 0,
      output_tokens: 0, total_tokens: 0, api_calls: 0, mixed_calls: 0, local_calls: 0,
      historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 0, costs: {} },
    models: [], daily: [], prices: { [a]: initialA, [b]: initialB },
    options: { projects: [], sessions: [], models: ids.map(id => ({ id, name: id === a ? "Fixture A" : "Fixture B", provider: "fixture" })) },
    timezone: "UTC", excluded_historical_calls: 0, warnings: [],
  };
  return { type: "token.statistics", statistics };
}
afterEach(() => { cleanup(); request.mockReset(); Reflect.deleteProperty(window, "reverie"); });
const picker = () => screen.getByRole("combobox", {name: "Model to price"}) as HTMLSelectElement;
const filter = () => screen.getByRole("combobox", {name: "Model"}) as HTMLSelectElement;
const field = () => (screen.getByRole("form", {name: "Model token prices"}) as HTMLFormElement).elements.namedItem("input") as HTMLInputElement;
async function mount() {
  request.mockResolvedValueOnce(report([a,b])).mockResolvedValueOnce(report([a])).mockResolvedValueOnce(report([a]));
  Object.defineProperty(window, "reverie", { configurable: true, value: {request} });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByRole("combobox", {name:"Model to price"});
}
it("retains the unavailable selected model visibly and refuses to save until a current model is explicitly chosen", async () => {
  await mount();
  fireEvent.change(picker(), {target:{value:b}});
  expect(field().value).toBe("6");
  await act(async () => { fireEvent.change(filter(), {target:{value:a}}); });
  expect(picker().value).toBe(b);
  expect(picker().selectedOptions[0]?.textContent).toContain(b);
  expect(screen.queryByRole("button", {name:"Save prices"})).toBeNull();
  expect(request.mock.calls.filter(([action]) => action==="setTokenPrice")).toEqual([]);
  fireEvent.change(picker(), {target:{value:a}});
  expect(field().value).toBe("1");
});
it("retains the unavailable report filter visibly without silently changing the actual filter", async () => {
  await mount();
  await act(async () => { fireEvent.change(filter(), {target:{value:b}}); });
  expect(filter().value).toBe(b);
  expect(filter().selectedOptions[0]?.textContent).toContain(b);
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics", {projectRoot, filters:{}}],
    ["getTokenStatistics", {projectRoot, filters:{model:b}}],
  ]);
  await act(async () => { fireEvent.change(filter(), {target:{value:""}}); });
  expect(filter().value).toBe("");
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot, filters:{}}]);
});