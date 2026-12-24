// @vitest-environment jsdom
import { Profiler } from "react";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TokenStatistics from "./TokenStatistics";
import { I18nProvider } from "./i18n";
import type { TokenStatisticsData, TokenTotals } from "./types";

const projectRoot = "C:/scratch/report-only";
const title = "Token 用量趋势（UTC）";
const A = "2026-03-08";
const B = "2026-03-09";
function reply(count: number, date: string) {
  const totals: TokenTotals = { calls: 1, input_tokens: count - 1, uncached_input_tokens: count - 1, cached_input_tokens: 0,
    output_tokens: 1, total_tokens: count, api_calls: 1, mixed_calls: 0, local_calls: 0, historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 1, costs: {} };
  const statistics: TokenStatisticsData = { filters: {}, totals,
    daily: [{ ...totals, date }], prices: {}, timezone: "UTC", excluded_historical_calls: 0, warnings: [],
    models: [{ ...totals, model_key: "synthetic::" + date, model: date, name: "Model fixture " + date, provider: "synthetic", price: null }],
    options: { projects: [], sessions: [], models: [] } };
  return { type: "token.statistics", statistics };
}
function deferred() {
  let resolve!: (value: ReturnType<typeof reply>) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<ReturnType<typeof reply>>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}
const request = vi.fn();
function mount(onRender?: () => void) {
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  const child = <I18nProvider language="zh-CN"><TokenStatistics projectRoot={projectRoot} /></I18nProvider>;
  render(onRender ? <Profiler id="report-commit" onRender={onRender}>{child}</Profiler> : child);
}
const dateInput = () => screen.getByLabelText("开始日期（UTC）");
const changeDate = (value: string) => fireEvent.change(dateInput(), { target: { value } });
const chart = () => screen.queryByRole("img", { name: title });
const total = (count: string) => screen.queryByText(count, { selector: "dd" });
const ranking = (date: string) => screen.queryByRole("button", { name: "筛选模型 Model fixture " + date });
const exportButton = () => screen.getByRole("button", { name: "导出 CSV" }) as HTMLButtonElement;
const assertNoReport = () => { expect(chart()).toBeNull(); expect(total("137")).toBeNull(); expect(total("243")).toBeNull(); };
const earlierDate = "2026-03-07";
afterEach(() => { cleanup(); request.mockReset(); });

it("keeps the failed B selection and its retry when a prior A request completes late", async () => {
  const firstA = deferred();
  const firstB = deferred();
  const retryB = deferred();
  request.mockResolvedValueOnce(reply(137, earlierDate)).mockReturnValueOnce(firstA.promise)
    .mockReturnValueOnce(firstB.promise).mockReturnValueOnce(retryB.promise);
  mount();
  await screen.findByText("137", { selector: "dd" });
  expect(ranking(earlierDate)).not.toBeNull();
  expect(chart()).not.toBeNull();

  changeDate(A);
  expect(screen.getByRole("status").textContent).toBe("正在加载 Token 统计…");
  expect(ranking(earlierDate)).toBeNull();
  assertNoReport();
  changeDate(B);
  expect(dateInput()).toHaveProperty("value", B);
  expect(exportButton().disabled).toBe(true);
  assertNoReport();

  await act(async () => { firstB.reject(new Error("Synthetic B read failed")); });
  expect(screen.getByRole("alert").textContent).toContain("Synthetic B read failed");
  expect(ranking(earlierDate)).toBeNull();
  assertNoReport();

  await act(async () => { firstA.resolve(reply(243, A)); });
  expect(screen.getByRole("alert").textContent).toContain("Synthetic B read failed");
  expect(ranking(A)).toBeNull();
  assertNoReport();

  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(dateInput()).toHaveProperty("value", B);
  expect(screen.getByRole("status").textContent).toBe("正在加载 Token 统计…");
  expect(exportButton().disabled).toBe(true);
  await act(async () => { retryB.resolve(reply(859, B)); });
  expect(total("859")).not.toBeNull();
  expect(ranking(B)).not.toBeNull();
  expect(within(chart()!).getByText(B, { selector: "text" })).not.toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(exportButton().disabled).toBe(false);
  expect(request.mock.calls).toEqual(
    [{}, { start: A }, { start: B }, { start: B }].map(filters => ["getTokenStatistics", { projectRoot, filters }]),
  );
});

it("does not commit a settled old total or chart under a new date label before its load effect", async () => {
  const next = deferred();
  const commits: { date: string; total: boolean; chart: boolean; exportEnabled: boolean }[] = [];
  request.mockResolvedValueOnce(reply(137, earlierDate)).mockReturnValueOnce(next.promise);
  mount(() => {
    commits.push({
      date: (dateInput() as HTMLInputElement).value,
      total: total("137") !== null,
      chart: chart() !== null,
      exportEnabled: !exportButton().disabled,
    });
  });
  await screen.findByText("137", { selector: "dd" });
  changeDate(B);
  expect(screen.getByRole("status").textContent).toBe("正在加载 Token 统计…");
  await act(async () => { next.reject(new Error("Synthetic B read failed")); });
  expect(screen.getByRole("alert").textContent).toContain("Synthetic B read failed");
  assertNoReport();

  const bCommits = commits.filter(commit => commit.date === B);
  expect(bCommits.length).toBeGreaterThanOrEqual(2);
  expect(bCommits.filter(commit => commit.total || commit.chart || commit.exportEnabled)).toEqual([]);
});

it("uses a different report attempt when a filter is picked again before old replies finish", async () => {
  const firstA = deferred();
  const abandonedB = deferred();
  const currentA = deferred();
  request.mockResolvedValueOnce(reply(137, earlierDate)).mockReturnValueOnce(firstA.promise)
    .mockReturnValueOnce(abandonedB.promise).mockReturnValueOnce(currentA.promise);
  mount();
  await screen.findByText("137", { selector: "dd" });
  changeDate(A);
  changeDate(B);
  changeDate(A);
  await act(async () => { firstA.resolve(reply(243, A)); abandonedB.reject(new Error("Synthetic abandoned B")); });
  expect(screen.getByRole("status").textContent).toBe("正在加载 Token 统计…");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(exportButton().disabled).toBe(true);
  assertNoReport();
  await act(async () => { currentA.resolve(reply(859, A)); });
  expect(total("859")).not.toBeNull();
  expect(ranking(A)).not.toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(exportButton().disabled).toBe(false);
  expect(request.mock.calls).toEqual(
    [{}, { start: A }, { start: B }, { start: A }].map(filters => ["getTokenStatistics", { projectRoot, filters }]),
  );
});

it("treats a rejection without an error message as a failed report, not an old report", async () => {
  const pending = deferred();
  request.mockResolvedValueOnce(reply(137, earlierDate)).mockReturnValueOnce(pending.promise);
  mount();
  await screen.findByText("137", { selector: "dd" });
  changeDate(B);
  await act(async () => { pending.reject(""); });
  expect(screen.getByRole("alert").textContent).toContain("无法加载 Token 统计。");
  expect(screen.getByRole("button", { name: "重试" })).not.toBeNull();
  expect(exportButton().disabled).toBe(true);
  assertNoReport();
});
