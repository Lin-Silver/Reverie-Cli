// @vitest-environment jsdom
import {cleanup, render, screen, within} from "@testing-library/react";
import {afterEach, expect, it, vi} from "vitest";
import {I18nProvider} from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type {TokenStatisticsData, TokenTotals} from "./types";

const projectRoot="C:/fixture/reasoning-summary";
const reason="Reasoning tokens (included in output)";
const coverage="Requests with unreported reasoning usage";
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

it("shows reasoning subtotal and coverage for summary, models and day rows without adding to existing token/cost totals",async()=>{
  await setup({reasoning_tokens:5,unknown_reasoning_calls:1},[
    day("2026-12-01",{calls:1,output_tokens:3,total_tokens:15,reasoning_tokens:2,unknown_reasoning_calls:0}),
    day("2026-12-02",{calls:2,output_tokens:6,total_tokens:30,reasoning_tokens:0,unknown_reasoning_calls:1}),
    day("2026-12-03",{calls:1,output_tokens:3,total_tokens:15,reasoning_tokens:3,unknown_reasoning_calls:0}),
  ],[
    model("Model A",{calls:2,output_tokens:6,total_tokens:30,reasoning_tokens:2,unknown_reasoning_calls:1}),
    model("Model B",{calls:2,output_tokens:6,total_tokens:30,reasoning_tokens:3,unknown_reasoning_calls:0}),
  ]);
  expect(screen.getByText(reason+": 5 (known subtotal)")).toBeTruthy();
  expect(screen.getByText("Total tokens",{selector:"dt"}).nextElementSibling?.textContent).toBe("60");
  const a=within(screen.getByRole("button",{name:"Filter by model Model A"}));
  expect(a.getByText(reason+": 2 (known subtotal)")).toBeTruthy();
  expect(a.getByText(coverage+": 1")).toBeTruthy();
  const b=within(screen.getByRole("button",{name:"Filter by model Model B"}));
  expect(b.getByText(reason+": 3")).toBeTruthy();
  expect(b.getByText(coverage+": 0")).toBeTruthy();
  const panel=dailyPanel();
  expect(within(panel).getByRole("columnheader",{name:reason})).toBeTruthy();
  expect(within(panel).getByRole("columnheader",{name:coverage})).toBeTruthy();
  expect(cells(panel)).toEqual([["2026-12-01","15","2","0"],["2026-12-02","30","0 (known subtotal)","1"],["2026-12-03","15","3","0"]]);
  expect(panel.querySelectorAll("circle title")[1]?.textContent).toContain(reason+": 0 (known subtotal)");
  expect(screen.getByRole("img",{name:/Input tokens:/}).querySelectorAll("span")).toHaveLength(3);
});

it("leaves old report and missing rows unknown, and preserves reported zero without adding a charge",async()=>{
  await setup({reasoning_tokens:0,unknown_reasoning_calls:3},[
    day("2026-12-01",{calls:1,output_tokens:3,total_tokens:15}),
    day("2026-12-02",{calls:2,output_tokens:6,total_tokens:30,unknown_reasoning_calls:2}),
    day("2026-12-03",{calls:1,output_tokens:3,total_tokens:15,reasoning_tokens:0,unknown_reasoning_calls:0}),
  ],[model("Old model",{calls:1,output_tokens:3,total_tokens:15})]);
  expect(screen.getByText(reason+": 0 (known subtotal)",{selector:"span"})).toBeTruthy();
  expect(screen.getByText(coverage+": 3")).toBeTruthy();
  expect(cells(dailyPanel())).toEqual([["2026-12-01","15","Unknown","Unknown"],["2026-12-02","30","Unknown","2"],["2026-12-03","15","0","0"]]);
  expect(within(screen.getByRole("button",{name:"Filter by model Old model"})).queryByText(reason+": 0")).toBeNull();
});

it("recognizes all reasoning unknown, and does not create a measured zero from absent telemetry",async()=>{
  await setup({unknown_reasoning_calls:4},[day("2026-12-01",{unknown_reasoning_calls:4})]);
  expect(screen.getByText(reason+": Unknown",{selector:"span"})).toBeTruthy();
  expect(screen.getByText(coverage+": 4")).toBeTruthy();
  expect(cells(dailyPanel())).toEqual([["2026-12-01","60","Unknown","4"]]);
});

it("rejects incoherent or unsafe numeric fields instead of confidently showing a fake subtotal",async()=>{
  await setup({reasoning_tokens:13,unknown_reasoning_calls:0},[
    day("2026-12-01",{calls:1,output_tokens:3,reasoning_tokens:4,unknown_reasoning_calls:0}),
    day("2026-12-02",{calls:1,output_tokens:3,reasoning_tokens:0,unknown_reasoning_calls:1}),
    day("2026-12-03",{calls:1,output_tokens:3,reasoning_tokens:2,unknown_reasoning_calls:5}),
    day("2026-12-04",{calls:1,output_tokens:Number.MAX_SAFE_INTEGER+1,reasoning_tokens:2,unknown_reasoning_calls:0}),
  ]);
  expect(screen.getByText(reason+": Unknown",{selector:"span"})).toBeTruthy();
  expect(cells(dailyPanel()).map(r=>r.slice(2))).toEqual([["Unknown","Unknown"],["Unknown","Unknown"],["2 (known subtotal; coverage unknown)","Unknown"],["Unknown","Unknown"]]);
});

it("preserves ordinary legacy chart columns and identifies summary reasoning as unavailable",async()=>{
  await setup({},[day("2026-12-01",{})],[model("Legacy",{})]);
  expect(screen.getByText(reason+": Unknown",{selector:"span"})).toBeTruthy();
  expect(screen.getByText(coverage+": Unknown",{selector:"span"})).toBeTruthy();
  expect(cells(dailyPanel())).toEqual([["2026-12-01","60"]]);
});

it("shows Chinese subset and coverage labels without adding reasoning to existing total",async()=>{
  await setup({reasoning_tokens:0,unknown_reasoning_calls:0},[],[],"zh-CN");
  expect(screen.getByText("思考 Token（已包含在输出中）: 0",{selector:"span"})).toBeTruthy();
  expect(screen.getByText("未报告思考用量的请求数: 0",{selector:"span"})).toBeTruthy();
  expect(screen.getByText("总 Tokens",{selector:"dt"}).nextElementSibling?.textContent).toBe("60");
});
