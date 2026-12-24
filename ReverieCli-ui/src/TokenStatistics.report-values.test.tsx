// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import { TokenModelRanking, tokenMoney } from "./TokenUsageCharts";
import type { TokenModelTotals, TokenStatisticsData, TokenTotals } from "./types";

const fixture: TokenTotals = {
  calls: 1, input_tokens: 10, uncached_input_tokens: 10, cached_input_tokens: 0, output_tokens: 2,
  total_tokens: 12, api_calls: 1, mixed_calls: 0, local_calls: 0, historical_calls: 0,
  unknown_cache_calls: 0, unpriced_calls: 0, costs: { USD: 0 },
};
const model = (key: string, overrides: Record<string,unknown> = {}): TokenModelTotals =>
  ({ ...fixture, model_key: key, model: key, name: key, provider:"fixture",price:null,...overrides }) as TokenModelTotals;
afterEach(() => { cleanup(); Reflect.deleteProperty(window,"reverie"); });
const summary = (container: HTMLElement) => [...container.querySelectorAll(".token-summary dd")].map(el => el.textContent);
async function report(overrides: Record<string,unknown>, daily = [{...fixture,date:"2026-12-01"}]) {
  const statistics: TokenStatisticsData = {
    filters:{}, totals:{...fixture,...overrides} as TokenTotals, models:[], daily, prices:{},
    options:{projects:[],sessions:[],models:[]}, timezone:"UTC",excluded_historical_calls:0,warnings:[],
  };
  const request=vi.fn(async()=>({type:"token.statistics",statistics}));
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  const view=render(<I18nProvider language="en-US"><TokenStatistics projectRoot="C:/fixture/token-report"/></I18nProvider>);
  await screen.findByText("Total tokens",{selector:"dt"});
  return view.container;
}
it("does not report an imprecise JS integer as an exact aggregate", async()=>{
  const container=await report({total_tokens:Number.MAX_SAFE_INTEGER+1});
  expect(summary(container)).toEqual(["Unknown","1",tokenMoney(0,"USD")]);
});
it("keeps the confirmed zero cost when count fields are absent", async()=>{
  const container=await report({calls:undefined,total_tokens:null});
  expect(summary(container)).toEqual(["Unknown","Unknown",tokenMoney(0,"USD")]);
  expect(screen.queryByText("No usage records match these filters.")).toBeNull();
});
it("distinguishes missing cost metadata from a measured zero and keeps the report usable",async()=>{
  const container=await report({costs:undefined});
  expect(summary(container)).toEqual(["12","1","Unknown"]);
});
it("keeps independently valid currency evidence without plotting an unsupported cost key",async()=>{
  const container=await report({costs:{USD:0,CNY:null,bad_currency:2}},[{...fixture,date:"2026-12-01",costs:undefined} as unknown as TokenTotals & {date:string}]);
  const [, , costs]=summary(container);
  expect(costs).toContain(tokenMoney(0,"USD"));
  expect(costs).toContain("Unknown");
  expect(screen.queryByRole("img",{name:/bad_currency/})).toBeNull();
});
it("does not let an invalid model subtotal corrupt the confirmed ranking scale",()=>{
  const selectModel=vi.fn();
  const {container}=render(<I18nProvider language="en-US"><TokenModelRanking selectModel={selectModel}
    models={[model("confirmed",{total_tokens:12}),model("unknown",{total_tokens:undefined,calls:null,costs:null}),model("zero",{total_tokens:0})]}/></I18nProvider>);
  const buttons=screen.getAllByRole("button");
  const width=(el:HTMLElement)=>el.querySelector<HTMLElement>(".token-ranking-bar > span")?.style.width;
  expect(width(buttons[0])).toBe("100%");
  expect(width(buttons[1])).toBe("0%");
  expect(width(buttons[2])).toBe("0%");
  expect(within(buttons[1]).getAllByText(/Unknown/).length).toBeGreaterThan(0);
  expect(buttons[0].textContent).toContain(tokenMoney(0,"USD"));
  expect(container.textContent).not.toContain("NaN");
});
it("does not crash on malformed currency codes",()=>{
  expect(tokenMoney(2,"bad_currency")).toBe("-");
});
