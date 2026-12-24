// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider } from "./i18n";
import { TokenBreakdown } from "./TokenUsageCharts";
import type { TokenTotals } from "./types";

afterEach(cleanup);

const fixture: TokenTotals = {
  calls: 2, input_tokens: 100, uncached_input_tokens: 75, cached_input_tokens: 25,
  output_tokens: 25, total_tokens: 125, api_calls: 2, mixed_calls: 0, local_calls: 0,
  historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 2, costs: {},
};

function show(overrides: Record<string, unknown>) {
  const { container } = render(<I18nProvider language="en-US">
    <TokenBreakdown totals={{ ...fixture, ...overrides } as TokenTotals} />
  </I18nProvider>);
  const segments = Array.from(screen.getByRole("img").querySelectorAll<HTMLElement>("span"), node => node.style.width);
  const legend = Array.from(container.querySelectorAll(".token-breakdown-values dd"), node => node.textContent);
  return { legend, segments, accessibleName: screen.getByRole("img").getAttribute("aria-label") };
}

it("has no measured values or colored segments when there were no calls", () => {
  const { legend, segments } = show({ calls: 0, input_tokens: 0, uncached_input_tokens: 0, cached_input_tokens: 0, output_tokens: 0 });
  expect(legend).toEqual(["—", "—", "—", "—"]);
  expect(segments).toEqual(["0%", "0%", "0%"]);
});

it("keeps measured zeros when one call explicitly returned zero", () => {
  const { legend, segments } = show({ calls: 1, input_tokens: 0, uncached_input_tokens: 0, cached_input_tokens: 0, output_tokens: 0, total_tokens: 0 });
  expect(legend).toEqual(["0", "0", "0", "0"]);
  expect(segments).toEqual(["0%", "0%", "0%"]);
});

it.each([
  ["uncached_input_tokens", null, ["100", "Unknown", "25", "25"]],
  ["output_tokens", undefined, ["100", "75", "25", "Unknown"]],
  ["cached_input_tokens", null, ["100", "75", "Unknown", "25"]],
  ["output_tokens", -1, ["100", "75", "25", "Unknown"]],
])("does not fabricate proportions when %s is invalid (%s)", (field, value, expected) => {
  const { legend, segments, accessibleName } = show({ [field as string]: value });
  expect(legend).toEqual(expected);
  expect(segments).toEqual(["0%", "0%", "0%"]);
  expect(accessibleName).toContain("Token proportions unavailable");
});

it("keeps correct percentages for a complete receipt, excluding the total-input legend from weights", () => {
  const { legend, segments } = show({});
  expect(legend).toEqual(["100", "75", "25", "25"]);
  expect(segments).toEqual(["60%", "20%", "20%"]);
});
