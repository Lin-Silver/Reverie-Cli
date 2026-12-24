// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DiffStatBadge } from "./DiffStatBadge";
import TokenStatistics from "./TokenStatistics";
import { I18nProvider } from "./i18n";
import type { TokenStatisticsData, TokenTotals } from "./types";

const totals: TokenTotals = {
  calls: 2,
  input_tokens: 1000,
  cached_input_tokens: 200,
  uncached_input_tokens: 800,
  output_tokens: 300,
  total_tokens: 1300,
  costs: { USD: 0.05 },
  unpriced_calls: 0,
  unknown_cache_calls: 0,
  api_calls: 2,
  mixed_calls: 0,
  local_calls: 0,
  historical_calls: 0,
};

const report: TokenStatisticsData = {
  filters: {},
  totals,
  models: [{ ...totals, model_key: "gemini::model", model: "model", name: "Gemini Test", provider: "gemini", price: null }],
  daily: [{ ...totals, date: "2026-12-24" }],
  prices: {},
  options: {
    projects: [{ id: "one", name: "One", path: "G:/One" }],
    sessions: [{ id: "s1", session_id: "s1", name: "Session 1", project_id: "one", project_name: "One" }],
    models: [{ id: "gemini::model", name: "Gemini Test", provider: "gemini" }],
  },
  excluded_historical_calls: 0,
  warnings: [],
  timezone: "UTC",
};

afterEach(() => {
  cleanup();
});

describe("DiffStatBadge", () => {
  it("renders additions, deletions, and clickable interaction", () => {
    const onClick = vi.fn();
    render(<DiffStatBadge additions={1107645} deletions={50631} onClick={onClick} />);
    const button = screen.getByRole("button", { name: "+1107645 −50631" });
    expect(button.textContent).toContain("+1107645");
    expect(button.textContent).toContain("−50631");
    fireEvent.click(button);
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("renders unknown state cleanly without numeric diff", () => {
    render(<DiffStatBadge additions={0} deletions={0} unknown unknownLabel="行数未知" />);
    expect(screen.getByText("行数未知")).toBeTruthy();
  });
});

describe("TokenStatistics Agent Code Changes card", () => {
  it("shows Agent code changes when sessionId is provided", async () => {
    const request = vi.fn(async (action: string) => {
      if (action === "getTokenStatistics") return { type: "token.statistics", statistics: report };
      if (action === "getFileChanges") {
        return {
          type: "file.changes",
          session_id: "s1",
          partial: false,
          changes: [
            { path: "src/a.ts", operation: "modify", diff: "+a", additions: 120, deletions: 15, unavailable: false, truncated: false },
            { path: "src/b.ts", operation: "create", diff: "+b", additions: 45, deletions: 0, unavailable: false, truncated: false },
          ],
        };
      }
      throw new Error("unexpected action: " + action);
    });
    (window as unknown as { reverie: { request: typeof request } }).reverie = { request };

    render(
      <I18nProvider language="zh-CN">
        <TokenStatistics projectRoot="G:/One" sessionId="s1" />
      </I18nProvider>,
    );

    await waitFor(() => expect(screen.getByText("Agent 代码改动")).toBeTruthy());
    expect(screen.getByLabelText("+165 −15")).toBeTruthy();
    expect(screen.getByText("当前会话 · 2 个文件")).toBeTruthy();
  });

  it("does not call getFileChanges when sessionId is omitted", async () => {
    const request = vi.fn(async (action: string) => {
      if (action === "getTokenStatistics") return { type: "token.statistics", statistics: report };
      throw new Error("unexpected action: " + action);
    });
    (window as unknown as { reverie: { request: typeof request } }).reverie = { request };

    render(
      <I18nProvider language="zh-CN">
        <TokenStatistics projectRoot="G:/One" />
      </I18nProvider>,
    );

    await waitFor(() => expect(screen.getAllByText("1,300").length).toBeGreaterThan(0));
    expect(request.mock.calls.some(([action]) => action === "getFileChanges")).toBe(false);
    expect(screen.queryByText("Agent 代码改动")).toBeNull();
  });
});
