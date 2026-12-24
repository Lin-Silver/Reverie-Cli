// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import { tokenMoney } from "./TokenUsageCharts";
import type { TokenStatisticsData, TokenTotals } from "./types";

const base:TokenTotals={calls:3,input_tokens:30,uncached_input_tokens:30,cached_input_tokens:0,
  output_tokens:6,total_tokens:36,api_calls:3,mixed_calls:0,local_calls:0,historical_calls:0,
  unknown_cache_calls:0,unpriced_calls:0,costs:{}};
const projectRoot="C:/fixture/daily-currency-coverage";
const notice="The aggregate cost for this currency is unavailable. Returned daily estimates are shown only as reported; no aggregate amount is inferred.";
const daily=(date:string,costs:unknown) => ({...base,date,calls:1,input_tokens:10,uncached_input_tokens:10,output_tokens:2,total_tokens:12,api_calls:1,costs} as TokenTotals & {date:string});
const chart=(currency:string)=>screen.getByRole("img",{name:"Estimated cost over time (UTC) · "+currency});
const rows=(el:Element)=>Array.from(el.querySelectorAll("tbody tr"),row=>Array.from(row.querySelectorAll("td"),td=>td.textContent));
afterEach(()=>{cleanup();Reflect.deleteProperty(window,"reverie");});
async function mount(costs:unknown, days:Array<TokenTotals & {date:string}>) {
  const statistics:TokenStatisticsData={filters:{},totals:{...base,costs} as TokenTotals,models:[],daily:days,prices:{},options:{projects:[],sessions:[],models:[]},timezone:"UTC",excluded_historical_calls:0,warnings:[]};
  const request=vi.fn(async()=>({type:"token.statistics",statistics}));
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByRole("img",{name:"Token usage over time (UTC)"});
  expect(request.mock.calls).toEqual([["getTokenStatistics",{projectRoot,filters:{}}]]);
}

it.each([undefined,null,{},[]])("keeps actual returned daily estimates when the aggregate cost map is unavailable: %j",async costs=>{
  await mount(costs,[daily("2026-12-01",{USD:0}),daily("2026-12-02",{USD:0.02}),daily("2026-12-03",{})]);
  const panel=chart("USD").closest("section")!;
  expect(within(panel).getByText(notice)).toBeTruthy();
  expect(rows(panel)).toEqual([["2026-12-01",tokenMoney(0,"USD"),"0"],["2026-12-02",tokenMoney(0.02,"USD"),"0"]]);
  // The aggregate summary remains missing/unknown; no sum was manufactured from daily points.
  expect(screen.getByText("Estimated cost",{selector:"dt"}).nextElementSibling?.textContent).not.toContain(tokenMoney(0.02,"USD"));
});

it("retains a supported currency missing in the summary without changing an already-confirmed currency",async()=>{
  await mount({USD:0.1},[daily("2026-12-01",{USD:0.1}),daily("2026-12-02",{CNY:0}),daily("2026-12-03",{CNY:0.2,GBP:7})]);
  const usd=chart("USD").closest("section")!, cny=chart("CNY").closest("section")!;
  expect(within(usd).queryByText(notice)).toBeNull();
  expect(within(cny).getByText(notice)).toBeTruthy();
  expect(rows(cny)).toEqual([["2026-12-02",tokenMoney(0,"CNY"),"0"],["2026-12-03",tokenMoney(0.2,"CNY"),"0"]]);
  expect(screen.queryByRole("img",{name:"Estimated cost over time (UTC) · GBP"})).toBeNull();
  expect(screen.getByText("Estimated cost",{selector:"dt"}).nextElementSibling?.textContent).toBe(tokenMoney(0.1,"USD"));
});

it("does not present an invalid aggregate as confirmed merely because a daily chart is populated",async()=>{
  await mount({USD:-1,CNY:0},[daily("2026-12-01",{USD:0.05,CNY:0}),daily("2026-12-02",{USD:0}),daily("2026-12-03",{})]);
  const usd=chart("USD").closest("section")!, cny=chart("CNY").closest("section")!;
  expect(within(usd).getByText(notice)).toBeTruthy();
  expect(within(cny).queryByText(notice)).toBeNull();
  expect(rows(usd)).toEqual([["2026-12-01",tokenMoney(0.05,"USD"),"0"],["2026-12-02",tokenMoney(0,"USD"),"0"]]);
  expect(rows(cny)).toEqual([["2026-12-01",tokenMoney(0,"CNY"),"0"]]);
});
