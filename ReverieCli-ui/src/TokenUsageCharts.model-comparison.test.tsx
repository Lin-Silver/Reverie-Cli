// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import { TokenModelRanking } from "./TokenUsageCharts";
import type { TokenModelTotals } from "./types";

afterEach(cleanup);
const model = (id: string, changes: Partial<TokenModelTotals> = {}): TokenModelTotals => ({
  model_key: "fixture::" + id, model: id, name: "Shared name", provider: "fixture", price: null,
  calls: 3, input_tokens: 1200001, cached_input_tokens: 1, uncached_input_tokens: 1200000,
  output_tokens: 3, total_tokens: 1200009, unknown_cache_calls: 0, unpriced_calls: 3, costs: {},
  api_calls: 3, mixed_calls: 0, local_calls: 0, historical_calls: 0,
  total_sources: { api: 2, derived: 1 }, ...changes,
});
function mount(rows: TokenModelTotals[], language: UiLanguage = "en-US", totals?: Pick<TokenModelTotals, "calls" | "total_tokens">) {
  const select = vi.fn();
  const view = (models: TokenModelTotals[]) => <I18nProvider language={language}><TokenModelRanking models={models} totals={totals} selectModel={select}/></I18nProvider>;
  const page = render(view(rows));
  return { select, rerender: (models: TokenModelTotals[]) => page.rerender(view(models)) };
}

it("on request compares distinct native IDs with the same name and exact counts, without selecting or inferring totals",async () => {
  const { select } = mount([model("one"), model("two",{provider:"other",model_key:"other::two",calls:1,input_tokens:0,output_tokens:0,total_tokens:0,total_sources:{unknown:1}})]);
  expect(screen.queryByRole("table")).toBeNull();
  fireEvent.click(screen.getByText("Compare exact model usage"));
  const table = await screen.findByRole("table",{name:"Exact model usage"});
  const rows = within(table).getAllByRole("row");
  expect(rows).toHaveLength(3);
  expect(within(rows[1]).getByRole("rowheader").textContent).toContain("fixture · one");
  expect(within(rows[2]).getByRole("rowheader").textContent).toContain("other · two");
  expect(within(rows[1]).getAllByRole("cell").map(td=>td.textContent)).toEqual([
    "3", "1,200,001", "3", "1,200,009", "API: 2 · Derived: 1 · Unrecorded: 0"
  ]);
  expect(within(rows[2]).getAllByRole("cell").map(td=>td.textContent)).toEqual([
    "1", "0", "0", "0", "API: 0 · Derived: 0 · Unrecorded: 1"
  ]);
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"Filter by model Shared name · other"}));
  expect(select.mock.calls).toEqual([["other::two"]]);
});
it("distinguishes visually identical ranking choices for one provider without renaming unique models", () => {
  const {select} = mount([
    model("one"),
    model("two", {name:"Shared   name"}),
    model("unique", {name:"Unique name"}),
  ]);
  const one = screen.getByRole("button", {name:"Filter by model Shared name · fixture · one"});
  const two = screen.getByRole("button", {name:"Filter by model Shared name · fixture · two"});
  expect(within(one).getByText("one", {selector:"bdi"})).toBeTruthy();
  expect(within(two).getByText("two", {selector:"bdi"})).toBeTruthy();
  const unique = screen.getByRole("button", {name:"Filter by model Unique name"});
  expect(within(unique).queryByText("unique", {selector:"bdi"})).toBeNull();
  expect(screen.queryByRole("table")).toBeNull();
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(two);
  fireEvent.click(one);
  expect(select.mock.calls).toEqual([["fixture::two"],["fixture::one"]]);
});
it("shows missing, invalid, or unsafe fields as unknown and never estimates a missing total or provenance from another model",async () => {
  mount([model("one",{input_tokens:-1,total_tokens:Number.MAX_SAFE_INTEGER+1, output_tokens:0,total_sources:{api:1}}),
    model("two",{input_tokens:2,output_tokens:1,total_tokens:undefined,total_sources:undefined} as unknown as Partial<TokenModelTotals>)],"zh-CN");
  fireEvent.click(screen.getByText("比较各模型明细"));
  const [a,b]=within(await screen.findByRole("table",{name:"各模型精确用量"})).getAllByRole("row").slice(1);
  expect(within(a).getAllByRole("cell").map(td=>td.textContent)).toEqual(["3","未知","0","未知","未知"]);
  expect(within(b).getAllByRole("cell").map(td=>td.textContent)).toEqual(["3","2","1","未知","未知"]);
});
it("pages the current receipt locally, keeps source order, clamps on shrink and resets when closed", async () => {
  const many=Array.from({length:21},(_,i)=>model("m"+i));
  const {select,rerender}=mount(many);
  fireEvent.click(screen.getByText("Compare exact model usage"));
  let table=await screen.findByRole("table",{name:"Exact model usage"});
  expect(within(table).getAllByRole("rowheader")).toHaveLength(20);
  fireEvent.click(screen.getByRole("button",{name:"Next model details page"}));
  expect(within(table).getAllByRole("rowheader")).toHaveLength(1);
  expect(within(table).getByRole("rowheader").textContent).toContain("fixture · m20");
  rerender([model("replacement")]);
  expect(within(table).getByRole("rowheader").textContent).toContain("fixture · replacement");
  rerender(many);
  expect(within(table).getAllByRole("rowheader")[0].textContent).toContain("fixture · m0");
  fireEvent.click(screen.getByText("Compare exact model usage"));
  await screen.findByText("Compare exact model usage");
  fireEvent.click(screen.getByText("Compare exact model usage"));
  table=await screen.findByRole("table",{name:"Exact model usage"});
  expect(within(table).getAllByRole("rowheader")[0].textContent).toContain("fixture · m0");
  expect(select).not.toHaveBeenCalled();
});
it("does not offer an empty comparison",()=> {
  mount([]);
  expect(screen.queryByText("Compare exact model usage")).toBeNull();
  expect(screen.queryByRole("table")).toBeNull();
});

it.each([
  ["en-US", "Only returned models are shown. They cannot be confirmed as a complete breakdown of the reported usage."],
  ["zh-CN", "仅展示本次返回的模型，无法确认它们覆盖汇总中的全部用量。"],
] as const)("qualifies a partial model breakdown without hiding its rows in %s", (language,note)=>{
  const {select}=mount([model("one",{calls:1,total_tokens:30}),model("two",{calls:2,total_tokens:40})],language,{calls:4,total_tokens:100});
  expect(screen.getByText(note)).toBeTruthy();
  expect(document.querySelectorAll(".token-model-ranking > button")).toHaveLength(2);
  fireEvent.click(document.querySelector<HTMLButtonElement>(".token-model-ranking > button")!);
  expect(select.mock.calls).toEqual([["fixture::one"]]);
});

it("does not tell the user to select a model when there is usage but no model rows",()=>{
  mount([],"en-US",{calls:4,total_tokens:100});
  const info=screen.getByText("No model rows were returned. A usage ranking is unavailable.");
  const section=info.closest("section")!;
  expect(section.querySelectorAll("button")).toHaveLength(0);
  expect(section.querySelectorAll("p")).toHaveLength(1);
});

it("does not qualify reconciled usage or drop a genuine zero-token model",()=>{
  mount([model("one",{calls:1,total_tokens:0}),model("two",{calls:2,total_tokens:70})],"en-US",{calls:3,total_tokens:70});
  expect(screen.queryByText(/Only returned models are shown/)).toBeNull();
  expect(document.querySelectorAll(".token-model-ranking > button")).toHaveLength(2);
});
