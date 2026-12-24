// @vitest-environment jsdom
import {cleanup, render, screen, within} from "@testing-library/react";
import {afterEach, expect, it, vi} from "vitest";
import {I18nProvider} from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type {TokenStatisticsData, TokenTotals} from "./types";

const projectRoot="C:/fixture/anthropic-cache-summary";
const cache="Anthropic cache creation tokens (included in input)";
const coverage="Unreported cache creation / Anthropic requests";
const base:TokenTotals={calls:4,input_tokens:48,uncached_input_tokens:32,cached_input_tokens:16,output_tokens:12,total_tokens:60,api_calls:4,mixed_calls:0,local_calls:0,historical_calls:0,unknown_cache_calls:0,unpriced_calls:0,costs:{USD:0.25,CNY:0.5}};
const row=(rest:Partial<TokenTotals>)=>({...base,...rest});
const day=(date:string,rest:Partial<TokenTotals>)=>({...row(rest),date});
const model=(name:string,rest:Partial<TokenTotals>)=>({...row(rest),model:name,model_key:"fixture::"+name,provider:"fixture",name,price:null});
afterEach(()=>{cleanup();Reflect.deleteProperty(window,"reverie");});
async function setup(total:Partial<TokenTotals>, daily:TokenStatisticsData["daily"]=[], models:TokenStatisticsData["models"]=[], language:"en-US"|"zh-CN"="en-US") {
  const statistics:TokenStatisticsData={filters:{},totals:row(total),models,daily,prices:{},options:{projects:[],sessions:[],models:[]},timezone:"UTC",excluded_historical_calls:0,warnings:[]};
  const request=vi.fn(async()=>({type:"token.statistics",statistics}));
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language={language}><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByText(language==="en-US"?"Total tokens":"总 Tokens",{selector:"dt"});
  expect(request.mock.calls).toEqual([["getTokenStatistics",{projectRoot,filters:{}}]]);
}
function dailyPanel(){return screen.getByRole("img",{name:"Token usage over time (UTC)"}).closest("section")!;}
function cells(panel:Element){return Array.from(panel.querySelectorAll("tbody tr"),tr=>Array.from(tr.querySelectorAll("td"),td=>td.textContent));}

it("shows Anthropic-only known subtotal and coverage in summary, model and daily without changing request or token totals",async()=>{
  await setup({anthropic_calls:3,anthropic_cache_creation_tokens:8,unknown_anthropic_cache_creation_calls:1},[
    day("2026-12-01",{calls:2,anthropic_calls:1,anthropic_cache_creation_tokens:5,unknown_anthropic_cache_creation_calls:0}),
    day("2026-12-02",{calls:1,anthropic_calls:1,unknown_anthropic_cache_creation_calls:1}),
    day("2026-12-03",{calls:1,anthropic_calls:1,anthropic_cache_creation_tokens:3,unknown_anthropic_cache_creation_calls:0}),
  ],[
    {...model("Anthropic",{calls:3,input_tokens:36,total_tokens:45,anthropic_calls:3,anthropic_cache_creation_tokens:8,unknown_anthropic_cache_creation_calls:1}),provider:"anthropic"},
    {...model("Other",{calls:1,input_tokens:12,total_tokens:15,anthropic_calls:0,unknown_anthropic_cache_creation_calls:0}),provider:"openai-responses"}
  ]);
  expect(screen.getAllByText(cache+": 8 (known subtotal)",{selector:"span"})).toHaveLength(2);
  expect(screen.getAllByText(coverage+": 1 / 3")).toHaveLength(2);
  expect(screen.getByText("Total tokens",{selector:"dt"}).nextElementSibling?.textContent).toBe("60");
  expect(within(screen.getByRole("button",{name:"Filter by model Other"})).queryByText(/Anthropic cache creation tokens/)).toBeNull();
  expect(cells(dailyPanel()).map(r=>r.slice(2))).toEqual([["5","0 / 1"],["Unknown","1 / 1"],["3","0 / 1"]]);
  expect(dailyPanel().querySelector("circle title")?.textContent).toContain(cache+": 5");
  expect(screen.getByRole("img",{name:/Input tokens:/}).querySelectorAll("span")).toHaveLength(3);
});

it("distinguishes reported zero, absent telemetry, excluded other protocols and malformed data",async()=>{
  await setup({anthropic_calls:3,anthropic_cache_creation_tokens:0,unknown_anthropic_cache_creation_calls:1},[
    day("2026-12-01",{anthropic_calls:1,anthropic_cache_creation_tokens:0,unknown_anthropic_cache_creation_calls:0}),
    day("2026-12-02",{anthropic_calls:0,unknown_anthropic_cache_creation_calls:0}),
    day("2026-12-03",{}),
    day("2026-12-04",{anthropic_calls:1,anthropic_cache_creation_tokens:0,unknown_anthropic_cache_creation_calls:1}),
    day("2026-12-05",{anthropic_calls:1,anthropic_cache_creation_tokens:49,unknown_anthropic_cache_creation_calls:0}),
  ]);
  expect(screen.getByText(cache+": 0 (known subtotal)",{selector:"span"})).toBeTruthy();
  expect(cells(dailyPanel()).map(r=>r.slice(2))).toEqual([["0","0 / 1"],["No Anthropic requests","—"],["Unknown","Unknown"],["Unknown","Unknown"],["Unknown","Unknown"]]);
});

it("does not add cache creation sections for a report containing no Anthropic requests",async()=>{
  await setup({anthropic_calls:0,unknown_anthropic_cache_creation_calls:0},[
    day("2026-12-01",{anthropic_calls:0,unknown_anthropic_cache_creation_calls:0})
  ]);
  expect(screen.queryByText(new RegExp("Anthropic cache creation tokens"))).toBeNull();
  expect(cells(dailyPanel())).toEqual([["2026-12-01","60"]]);
});

it("does not render a number when all Anthropic requests have unreported creation",async()=>{
  await setup({anthropic_calls:2,unknown_anthropic_cache_creation_calls:2});
  expect(screen.getByText(cache+": Unknown",{selector:"span"})).toBeTruthy();
  expect(screen.getByText(coverage+": 2 / 2",{selector:"span"})).toBeTruthy();
});