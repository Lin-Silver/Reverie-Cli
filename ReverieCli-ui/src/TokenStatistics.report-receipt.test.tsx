// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenStatisticsData } from "./types";

const projectRoot = "C:/fixture/report-receipt";
const model = { id:"fixture::a", name:"Fixture A", provider:"fixture" };
function report(total = 137): TokenStatisticsData {
  return {
    filters:{}, totals:{calls:1,input_tokens:total-1,uncached_input_tokens:total-1,cached_input_tokens:0,
      output_tokens:1,total_tokens:total,api_calls:1,mixed_calls:0,local_calls:0,historical_calls:0,
      unknown_cache_calls:0,unpriced_calls:1,costs:{}},
    models:[],daily:[],prices:{},options:{projects:[],sessions:[],models:[model]},
    timezone:"UTC",excluded_historical_calls:0,warnings:[],
  };
}
function receipt(total = 137) { return {type:"token.statistics", statistics:report(total)}; }
const request=vi.fn();
const invalidText = "The statistics response was incomplete or invalid.";
function mount() {
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot} /></I18nProvider>);
}
function exportButton(){return screen.getByRole("button",{name:"Export CSV"}) as HTMLButtonElement;}
function retry(){return screen.getByRole("button",{name:"Retry"});}
afterEach(()=>{cleanup();request.mockReset();Reflect.deleteProperty(window,"reverie");});

it.each([
  ["missing statistics payload",{ type:"token.statistics" }],
  ["empty envelope",{}],
  ["null envelope",null],
  ["wrong type",{...receipt(),type:"token.csv"}],
  ["empty statistics",{type:"token.statistics",statistics:{}}],
  ["missing totals",{...receipt(),statistics:{...report(),totals:undefined}}],
  ["missing prices",{...receipt(),statistics:{...report(),prices:undefined}}],
  ["incomplete options",{...receipt(),statistics:{...report(),options:{projects:[],sessions:[]}}}],
  ["invalid warning container",{...receipt(),statistics:{...report(),warnings:null}}],
  ["invalid daily container",{...receipt(),statistics:{...report(),daily:null}}],
  ["invalid model row",{...receipt(),statistics:{...report(),models:[null]}}],
])("offers retry rather than a blank/crashed or falsely exportable report on %s", async (_case, bad) => {
  request.mockResolvedValueOnce(bad).mockResolvedValueOnce(receipt(427));
  mount();
  const alert=await screen.findByRole("alert");
  expect(alert.textContent).toContain(invalidText);
  expect(screen.queryByText("Total tokens",{selector:"dt"})).toBeNull();
  expect(exportButton().disabled).toBe(true);
  fireEvent.click(retry());
  await screen.findByText("427",{selector:"dd"});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(exportButton().disabled).toBe(false);
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics",{projectRoot,filters:{}}],
    ["getTokenStatistics",{projectRoot,filters:{}}],
  ]);
});
it("keeps last confirmed options but never presents old totals or enables export under a failed new scope",async()=>{
  request.mockResolvedValueOnce(receipt(137)).mockResolvedValueOnce({type:"token.statistics",statistics:null})
    .mockResolvedValueOnce(receipt(427));
  mount();
  await screen.findByText("137",{selector:"dd"});
  await act(async()=>{fireEvent.change(screen.getByRole("combobox",{name:"Model"}),{target:{value:model.id}})});
  expect(screen.getByRole("alert").textContent).toContain(invalidText);
  expect((screen.getByRole("combobox",{name:"Model"}) as HTMLSelectElement).value).toBe(model.id);
  expect(screen.queryByText("137",{selector:"dd"})).toBeNull();
  expect(exportButton().disabled).toBe(true);
  fireEvent.click(retry());
  await screen.findByText("427",{selector:"dd"});
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics",{projectRoot,filters:{}}],
    ["getTokenStatistics",{projectRoot,filters:{model:model.id}}],
    ["getTokenStatistics",{projectRoot,filters:{model:model.id}}],
  ]);
});
it("ignores a malformed abandoned scope when a later report has already succeeded",async()=>{
  let resolveOld!:(value:unknown)=>void;
  request.mockResolvedValueOnce(receipt(137))
    .mockReturnValueOnce(new Promise(resolve=>{resolveOld=resolve;}))
    .mockResolvedValueOnce(receipt(427));
  mount();
  await screen.findByText("137",{selector:"dd"});
  const picker=screen.getByRole("combobox",{name:"Model"});
  fireEvent.change(picker,{target:{value:model.id}});
  fireEvent.change(picker,{target:{value:""}});
  await screen.findByText("427",{selector:"dd"});
  await act(async()=>{resolveOld(null)});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText("427",{selector:"dd"})).toBeTruthy();
  expect(exportButton().disabled).toBe(false);
});

const noUsage = "No usage records match these filters.";
it.each(["aggregate", "daily", "model"] as const)(
  "rejects zero requests contradicted by measured %s usage and accepts an empty retry",
  async source => {
    const statistics = report();
    const recorded = statistics.totals;
    statistics.totals = {...recorded, calls:0, input_tokens:0, uncached_input_tokens:0,
      output_tokens:0, total_tokens:0, api_calls:0, unpriced_calls:0};
    const empty = {...statistics};
    if (source === "aggregate") statistics.totals = {...statistics.totals, total_tokens:recorded.total_tokens};
    if (source === "daily") statistics.daily = [{...recorded, date:"2026-12-01"}];
    if (source === "model") statistics.models = [{...recorded, calls:0, provider:model.provider,
      model_key:model.id, model:"a", name:model.name, price:null}];
    request.mockResolvedValueOnce({type:"token.statistics", statistics})
      .mockResolvedValueOnce({type:"token.statistics", statistics:empty});
    mount();
    expect((await screen.findByRole("alert")).textContent).toContain(invalidText);
    expect(screen.queryByText(noUsage)).toBeNull();
    expect(screen.queryByText("Total tokens", {selector:"dt"})).toBeNull();
    expect(exportButton().disabled).toBe(true);
    fireEvent.click(retry());
    await screen.findByText(noUsage);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(exportButton().disabled).toBe(false);
    expect(request.mock.calls).toEqual(Array.from({length:2}, () => ["getTokenStatistics", {projectRoot, filters:{}}]));
  },
);
