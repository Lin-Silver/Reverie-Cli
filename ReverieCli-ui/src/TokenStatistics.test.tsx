// @vitest-environment jsdom

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import userEvent from "@testing-library/user-event";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenStatisticsData, TokenTotals } from "./types";

const totals: TokenTotals = { calls: 2, input_tokens: 1000, uncached_input_tokens: 600, cached_input_tokens: 400, output_tokens: 200, total_tokens: 1200,
  api_calls: 1, mixed_calls: 1, local_calls: 0, historical_calls: 0, unknown_cache_calls: 1, unpriced_calls: 2, costs: {} };
const report: TokenStatisticsData = { filters: {}, totals, models: [{ ...totals, model_key: "gemini::model", model: "model", name: "Gemini Test", provider: "gemini", price: null }],
  daily: [{ ...totals, date: "2026-11-12" }], prices: {}, timezone: "UTC", excluded_historical_calls: 0, warnings: [],
  options: { projects: [{ id: "one", name: "One", path: "G:/One" }], sessions: [{ id: "one::s1", session_id: "s1", name: "First", project_id: "one", project_name: "One" }], models: [{ id: "gemini::model", name: "Gemini Test", provider: "gemini" }] } };
const request = vi.fn();

beforeEach(() => {
  request.mockReset().mockImplementation(async (action: string) => action === "exportTokenStatistics"
    ? { type: "token.csv", filename: "Tokens.csv", content: "model,total_tokens\nmodel,1200\n" }
    : action === "setTokenPrice" ? { type: "token.price", model_key: "gemini::model", price: { currency: "USD", input: 2, cached_input: 0.5, output: 8, per_tokens: 1_000_000 } }
    : { type: "token.statistics", statistics: report });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const show = () => render(<I18nProvider language="zh-CN"><TokenStatistics projectRoot="G:/One" /></I18nProvider>);
const waitForTotals = () => screen.findByText("1,200", { selector: "dd" });

describe("Token statistics", () => {
  it("shows totals, charts and provenance without a fabricated price", async () => {
    show();
    await screen.findByText("Token 用量统计");
    await waitForTotals();
    const chart = screen.getByRole("img", { name: "Token 用量趋势（UTC）" });
    const dateLabel = within(chart).getByText("2026-11-12", { selector: "text" });
    expect(dateLabel.getAttribute("x")).toBe(chart.querySelector("circle")?.getAttribute("cx"));
    expect(screen.getByText(/尚未设置价格/)).toBeTruthy();
    expect(screen.getByText(/缓存用量未提供/)).toBeTruthy();
  });

  it("plots missing days as gaps on the UTC timeline", async () => {
    request.mockResolvedValueOnce({ type: "token.statistics", statistics: { ...report, daily: [
      { ...totals, date: "2026-11-01" }, { ...totals, date: "2026-11-02" }, { ...totals, date: "2026-11-11" },
    ] } });
    show();
    const chart = await screen.findByRole("img", { name: "Token 用量趋势（UTC）" });
    const [first, second, last] = Array.from(chart.querySelectorAll("circle"), point => Number(point.getAttribute("cx")));
    expect((second - first) / (last - first)).toBeCloseTo(0.1);
  });

  it("sends date, project, session and model filters to the same core report", async () => {
    show();
    await waitForTotals();
    fireEvent.change(screen.getByLabelText("开始日期（UTC）"), { target: { value: "2026-11-10" } });
    fireEvent.change(screen.getByLabelText("结束日期（UTC）"), { target: { value: "2026-11-12" } });
    fireEvent.change(screen.getByLabelText("统计项目"), { target: { value: "one" } });
    fireEvent.change(screen.getByLabelText("统计会话"), { target: { value: "one::s1" } });
    fireEvent.change(screen.getByLabelText("统计模型"), { target: { value: "gemini::model" } });
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("getTokenStatistics", { projectRoot: "G:/One", filters: { start: "2026-11-10", end: "2026-11-12", project: "one", session: "one::s1", model: "gemini::model" } }));
  });

  it("persists all three price rates and currency per model", async () => {
    show();
    const form = await screen.findByRole("form", { name: "模型 Token 价格" });
    fireEvent.change(within(form).getByLabelText("普通输入"), { target: { value: "2" } });
    fireEvent.change(within(form).getByLabelText("缓存输入"), { target: { value: "0.5" } });
    fireEvent.change(within(form).getByLabelText("输出"), { target: { value: "8" } });
    fireEvent.click(within(form).getByRole("button", { name: "保存价格" }));
    await waitFor(() => expect(request).toHaveBeenCalledWith("setTokenPrice", { modelKey: "gemini::model", price: { currency: "USD", input: 2, cached_input: 0.5, output: 8 } }));
  });

  it("exports the active filter and releases the download object URL", async () => {
    const create = vi.fn(() => "blob:test");
    const revoke = vi.fn();
    Object.defineProperty(URL, "createObjectURL", { configurable: true, value: create });
    Object.defineProperty(URL, "revokeObjectURL", { configurable: true, value: revoke });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    show();
    await waitForTotals();
    fireEvent.change(screen.getByLabelText("统计模型"), { target: { value: "gemini::model" } });
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("getTokenStatistics", expect.objectContaining({ filters: { model: "gemini::model" } })));
    await waitForTotals();
    fireEvent.click(screen.getByRole("button", { name: "导出 CSV" }));
    await waitFor(() => expect(request).toHaveBeenCalledWith("exportTokenStatistics", { projectRoot: "G:/One", filters: { model: "gemini::model" } }));
    await waitFor(() => expect(revoke).toHaveBeenCalledWith("blob:test"));
  });

  it.each([
    ["zh-CN", "导出 CSV", "开始日期（UTC）", "结束日期（UTC）", "CSV 按当前筛选导出；日期范围按 UTC 计算。"],
    ["en-US", "Export CSV", "Start date (UTC)", "End date (UTC)", "CSV uses the current filters. The date range uses UTC."],
  ] as const)("describes UTC on the keyboard-accessible CSV export in %s", async (language, exportName, startLabel, endLabel, hint) => {
    const keyboard = userEvent.setup();
    Object.defineProperty(URL, "createObjectURL", { configurable: true, value: vi.fn(() => "blob:token-date-test") });
    Object.defineProperty(URL, "revokeObjectURL", { configurable: true, value: vi.fn() });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    render(<I18nProvider language={language}><TokenStatistics projectRoot="G:/One" /></I18nProvider>);
    await waitForTotals();
    const button = screen.getByRole("button", { name: exportName });
    expect(screen.getByText(hint)).toBeTruthy();
    expect(screen.getByRole("button", { name: exportName, description: hint })).toBe(button);

    const filters = { start: "2026-03-07", end: "2026-03-09" };
    fireEvent.change(screen.getByLabelText(startLabel), { target: { value: filters.start } });
    fireEvent.change(screen.getByLabelText(endLabel), { target: { value: filters.end } });
    await waitFor(() => {
      expect(request).toHaveBeenLastCalledWith("getTokenStatistics", { projectRoot: "G:/One", filters });
      expect((button as HTMLButtonElement).disabled).toBe(false);
    });
    expect(request.mock.calls.some(([action]) => action === "exportTokenStatistics")).toBe(false);
    await keyboard.tab();
    expect(document.activeElement).toBe(button);
    await keyboard.keyboard("{Enter}");
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("exportTokenStatistics", { projectRoot: "G:/One", filters }));
    expect(request.mock.calls.filter(([action]) => action === "exportTokenStatistics")).toHaveLength(1);
  });

  it("shows a missing legacy model label by ID without rewriting the report or CSV", async () => {
    const provider = "openai-chat";
    const rawId = "fixture-model-legacy";
    const modelKey = provider + "::" + rawId;
    const namedKey = provider + "::fixture-model-current";
    const currentName = "Current name fixture";
    const fixture: TokenStatisticsData = {
      ...report,
      models: [
        { ...report.models[0], provider, model: rawId, model_key: modelKey, name: "" },
        { ...report.models[0], provider, model: "fixture-model-current", model_key: namedKey, name: currentName },
      ],
      options: { ...report.options, models: [
        { provider, id: modelKey, name: "" },
        { provider, id: namedKey, name: currentName },
      ] },
    };
    const csv = "model,model_display_name,total_tokens\r\nfixture-model-legacy,,13\r\n";
    request.mockImplementation(async (action: string) => action === "exportTokenStatistics"
      ? { type: "token.csv", filename: "Reverie-Tokens.csv", content: csv }
      : { type: "token.statistics", statistics: fixture });
    const createUrl = vi.fn((_blob: Blob) => "blob:legacy-model-label");
    Object.defineProperty(URL, "createObjectURL", { configurable: true, value: createUrl });
    Object.defineProperty(URL, "revokeObjectURL", { configurable: true, value: vi.fn() });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    show();
    await waitForTotals();

    for (const name of ["统计模型", "计价模型"]) {
      const picker = screen.getByRole("combobox", { name });
      expect(within(picker).getByRole("option", { name: rawId + " · " + provider })).toHaveProperty("value", modelKey);
      expect(within(picker).getByRole("option", { name: currentName + " · " + provider })).toHaveProperty("value", namedKey);
    }
    expect(screen.getByRole("button", { name: "筛选模型 " + currentName })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "筛选模型 " + rawId }));
    const filters = { model: modelKey };
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("getTokenStatistics", { projectRoot: "G:/One", filters }));
    const exportButton = screen.getByRole("button", { name: "导出 CSV" });
    await waitFor(() => expect((exportButton as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(exportButton);
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("exportTokenStatistics", { projectRoot: "G:/One", filters }));
    await waitFor(() => expect(createUrl).toHaveBeenCalledOnce());
    const downloaded = await new Promise<ArrayBuffer>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as ArrayBuffer);
      reader.onerror = () => reject(reader.error);
      reader.readAsArrayBuffer(createUrl.mock.calls[0][0]);
    });
    expect(Array.from(new Uint8Array(downloaded))).toEqual(Array.from(new TextEncoder().encode("\uFEFF" + csv)));
    expect(fixture.models[0].name).toBe("");
    expect(fixture.options.models[0].name).toBe("");
  });

  it("shows core errors and allows a retry", async () => {
    request.mockRejectedValueOnce(new Error("Statistics unavailable"));
    show();
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("Statistics unavailable"));
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitForTotals();
  });

  it("does not let an obsolete export download or clear the next explicit export", async () => {
    let resolveOld!: (value: { filename: string; content: string }) => void;
    let resolveCurrent!: (value: { filename: string; content: string }) => void;
    const old = new Promise(resolve => { resolveOld = resolve; });
    const current = new Promise(resolve => { resolveCurrent = resolve; });
    const create = vi.fn(() => "blob:owned-scope-race");
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      expect(this.download).toBe("Current.csv");
    });
    Object.defineProperty(URL, "createObjectURL", { configurable: true, value: create });
    Object.defineProperty(URL, "revokeObjectURL", { configurable: true, value: vi.fn() });
    let exportCount = 0;
    request.mockImplementation(async (action: string) => {
      if (action === "getTokenStatistics") return { type: "token.statistics", statistics: report };
      if (action === "exportTokenStatistics") return ++exportCount === 1 ? old : current;
      throw new Error("Unexpected synthetic request");
    });
    show();
    await waitForTotals();
    const exportButton = screen.getByRole("button", { name: "导出 CSV" }) as HTMLButtonElement;
    fireEvent.click(exportButton);
    expect(exportButton.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("开始日期（UTC）"), { target: { value: "2026-03-09" } });
    await waitFor(() => expect(exportButton.disabled).toBe(false));
    expect(screen.getByText("筛选已改变，上一份 CSV 未下载。可按当前筛选重新导出。")).toBeTruthy();
    fireEvent.click(exportButton);
    expect(exportButton.disabled).toBe(true);
    await act(async () => { resolveOld({ filename: "Old.csv", content: "synthetic-old" }); });
    expect(create).not.toHaveBeenCalled();
    expect(click).not.toHaveBeenCalled();
    expect(exportButton.disabled).toBe(true);
    await act(async () => { resolveCurrent({ filename: "Current.csv", content: "synthetic-current" }); });
    expect(create).toHaveBeenCalledTimes(1);
    expect(click).toHaveBeenCalledTimes(1);
    expect(exportButton.disabled).toBe(false);
    expect(request.mock.calls.filter(([action]) => action === "exportTokenStatistics")).toEqual([
      ["exportTokenStatistics", { projectRoot: "G:/One", filters: {} }],
      ["exportTokenStatistics", { projectRoot: "G:/One", filters: { start: "2026-03-09" } }],
    ]);
  });
});

it.each(["filters","workspace"] as const)("does not carry a completed CSV failure into new %s and permits a deliberate retry",async(scope)=>{
  let attempted=0;
  request.mockImplementation(async(action:string)=>{
    if(action==="getTokenStatistics")return {type:"token.statistics",statistics:report};
    if(action==="exportTokenStatistics"){
      if(++attempted===1)throw new Error("Previous CSV failed");
      return {type:"token.csv",filename:"New.csv",content:"synthetic current scope"};
    }
    throw new Error("Unexpected synthetic action");
  });
  const create=vi.fn(()=>"blob:scope-only");
  const click=vi.spyOn(HTMLAnchorElement.prototype,"click").mockImplementation(()=>{});
  Object.defineProperty(URL,"createObjectURL",{configurable:true,value:create});
  Object.defineProperty(URL,"revokeObjectURL",{configurable:true,value:vi.fn()});
  const view=show();
  await waitForTotals();
  const button=screen.getByRole<HTMLButtonElement>("button",{name:"导出 CSV"});
  fireEvent.click(button);
  expect((await screen.findByRole("alert")).textContent).toContain("Previous CSV failed");
  expect(create).not.toHaveBeenCalled();
  if(scope==="filters")fireEvent.change(screen.getByLabelText("开始日期（UTC）"),{target:{value:"2026-03-09"}});
  else view.rerender(<I18nProvider language="zh-CN"><TokenStatistics projectRoot="G:/Two"/></I18nProvider>);
  await waitFor(()=>expect(button.disabled).toBe(false));
  expect(screen.queryByText(/Previous CSV failed/)).toBeNull();
  expect(attempted).toBe(1);
  fireEvent.click(button);
  await waitFor(()=>expect(click).toHaveBeenCalledTimes(1));
  expect(request.mock.calls.filter(([action])=>action==="exportTokenStatistics")).toEqual([
    ["exportTokenStatistics",{projectRoot:"G:/One",filters:{}}],
    ["exportTokenStatistics",{projectRoot:scope==="filters"?"G:/One":"G:/Two",filters:scope==="filters"?{start:"2026-03-09"}:{}}],
  ]);
});
it("links an invalid UTC interval to both date inputs and prevents stale report/export",async()=>{
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot="G:/OwnedSynthetic" /></I18nProvider>);
  await waitForTotals();
  const start=screen.getByLabelText("Start date (UTC)");
  const end=screen.getByLabelText("End date (UTC)");
  const csv=screen.getByRole<HTMLButtonElement>("button",{name:"Export CSV"});
  const settledChart=screen.getAllByRole("img")[0];
  fireEvent.change(start,{target:{value:"2026-11-12"}});
  await waitFor(()=>expect(csv.disabled).toBe(false));
  const beforeInvalid=request.mock.calls.length;
  fireEvent.change(end,{target:{value:"2026-11-10"}});
  const invalid=screen.getByRole("alert");
  expect(csv.disabled).toBe(true);
  expect(settledChart.isConnected).toBe(false);
  fireEvent.click(csv);
  expect(request).toHaveBeenCalledTimes(beforeInvalid);
  expect(invalid.id).not.toBe("");
  for(const input of [start,end]){
    expect(input.getAttribute("aria-invalid")).toBe("true");
    expect(input.getAttribute("aria-describedby")).toBe(invalid.id);
  }
  expect(csv.getAttribute("aria-describedby")?.split(" ")).toContain(invalid.id);
  fireEvent.change(end,{target:{value:"2026-11-12"}});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(start.hasAttribute("aria-invalid")).toBe(false);
  expect(end.hasAttribute("aria-describedby")).toBe(false);
  expect(csv.getAttribute("aria-describedby")?.split(" ")).not.toContain(invalid.id);
  await waitFor(()=>expect(csv.disabled).toBe(false));
  expect(request).toHaveBeenLastCalledWith("getTokenStatistics",{projectRoot:"G:/OwnedSynthetic",filters:{start:"2026-11-12",end:"2026-11-12"}});
});
