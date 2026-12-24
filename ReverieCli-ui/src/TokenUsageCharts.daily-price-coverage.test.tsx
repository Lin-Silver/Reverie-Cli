// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import { DailyTokenChart, tokenMoney } from "./TokenUsageCharts";
import type { TokenStatisticsData, TokenTotals } from "./types";

const base:TokenTotals={calls:1,input_tokens:10,uncached_input_tokens:10,cached_input_tokens:0,
  output_tokens:2,total_tokens:12,api_calls:1,mixed_calls:0,local_calls:0,historical_calls:0,
  unknown_cache_calls:0,unpriced_calls:0,costs:{}};
const projectRoot="C:/fixture/daily-pricing";
const coverage="Unpriced requests on date (all currencies)";
const daily=(date:string,calls:number,costs:Record<string,number>,unpriced_calls:unknown)=>
  ({...base,date,calls,costs,unpriced_calls} as TokenTotals & {date:string});
afterEach(()=>{cleanup();Reflect.deleteProperty(window,"reverie");});
async function mount(days:Array<TokenTotals & {date:string}>) {
  const statistics:TokenStatisticsData={
    filters:{},totals:{...base,calls:6,unpriced_calls:1,costs:{USD:0.2,CNY:0.5}},
    models:[],daily:days,prices:{},options:{projects:[],sessions:[],models:[]},
    timezone:"UTC",excluded_historical_calls:0,warnings:[],
  };
  const request=vi.fn(async()=>({type:"token.statistics",statistics}));
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByRole("img",{name:"Estimated cost over time (UTC) · USD"});
  expect(request.mock.calls).toEqual([["getTokenStatistics",{projectRoot,filters:{}}]]);
}
const chart=(currency:string)=>screen.getByRole("img",{name:"Estimated cost over time (UTC) · "+currency});
const rows=(el:Element)=>Array.from(el.querySelectorAll("tbody tr"),row=>Array.from(row.querySelectorAll("td"),td=>td.textContent));
it("retains real zero and discloses the same partial day coverage on both currency charts without imputing other currency dates",async()=>{
  await mount([
    daily("2026-12-01",3,{USD:0,CNY:0.4},1),
    daily("2026-12-02",1,{USD:0.2},0),
    daily("2026-12-03",1,{CNY:0.1},0),
  ]);
  const usd=chart("USD"), cny=chart("CNY");
  const usdPanel=usd.closest("section")!, cnyPanel=cny.closest("section")!;
  expect(within(usdPanel).getByText(coverage,{selector:"th"})).toBeTruthy();
  expect(within(cnyPanel).getByText(coverage,{selector:"th"})).toBeTruthy();
  expect(rows(usdPanel)).toEqual([["2026-12-01",tokenMoney(0,"USD"),"1"],["2026-12-02",tokenMoney(0.2,"USD"),"0"]]);
  expect(rows(cnyPanel)).toEqual([["2026-12-01",tokenMoney(0.4,"CNY"),"1"],["2026-12-03",tokenMoney(0.1,"CNY"),"0"]]);
  expect(usd.querySelector("circle")?.getAttribute("cy")).toBe("150");
  expect(usd.querySelector("circle title")?.textContent).toContain(coverage+": 1");
  expect(cny.querySelector("circle title")?.textContent).toContain(coverage+": 1");
  expect(cny.querySelectorAll("polyline")).toHaveLength(0);
});
it("marks missing or inconsistent coverage unknown instead of pretending that every request was priced",async()=>{
  await mount([
    daily("2026-12-01",2,{USD:0},undefined),
    daily("2026-12-02",1,{USD:0.2},2),
    daily("2026-12-03",1,{USD:0.3},0),
  ]);
  const usd=chart("USD");
  expect(rows(usd.closest("section")!).map(row=>row[2])).toEqual(["Unknown","Unknown","0"]);
  expect(usd.querySelectorAll("circle title")[0]?.textContent).toContain(coverage+": Unknown");
  expect(usd.querySelectorAll("circle title")[1]?.textContent).toContain(coverage+": Unknown");
});
it("localizes price coverage without changing ordinary token charts",()=>{
  const {container}=render(<I18nProvider language="zh-CN">
    <DailyTokenChart label="费用" currency="USD" points={[{date:"2026-12-01",value:0,unpricedCalls:1}]} />
    <DailyTokenChart label="用量" points={[{date:"2026-12-01",value:12}]} />
  </I18nProvider>);
  const cost=screen.getByRole("img",{name:"费用"}).closest("section")!;
  const usage=screen.getByRole("img",{name:"用量"}).closest("section")!;
  expect(within(cost).getByText("当日未计价请求（所有币种）",{selector:"th"})).toBeTruthy();
  expect(rows(cost)).toEqual([["2026-12-01",tokenMoney(0,"USD"),"1"]]);
  expect(rows(usage)).toEqual([["2026-12-01","12"]]);
  expect(container.querySelectorAll("th")).toHaveLength(5);
});
