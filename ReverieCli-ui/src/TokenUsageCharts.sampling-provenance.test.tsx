// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider } from "./i18n";
import { TokenProvenance } from "./TokenUsageCharts";
import type { TokenTotals } from "./types";

const base: TokenTotals = {calls:5, input_tokens:5,uncached_input_tokens:5,cached_input_tokens:0,
  output_tokens:5,total_tokens:10,api_calls:4,mixed_calls:1,local_calls:0,historical_calls:0,
  unknown_cache_calls:0,unpriced_calls:0,costs:{}};
const heading = "MCP sampling (included in API-reported requests)";
function show(value?:unknown, present=true, totals=base) {
  render(<I18nProvider language="en-US"><TokenProvenance totals={{...totals,...present?{mcp_sampling_calls:value}:{}} as TokenTotals}/></I18nProvider>);
}
afterEach(cleanup);
function read(label:string) {
  return screen.getByText(label,{selector:"dt"}).parentElement?.querySelector("dd")?.textContent;
}

it("shows the recorded MCP sampling subset without adding it to API or mixed counts",()=>{
  show(2);
  expect(read(heading)).toBe("2 requests");
  expect(read("API reported")).toBe("4 requests");
  expect(read("Mixed counts")).toBe("1 requests");
});

it("shows an explicit zero but does not invent one for a legacy missing field",()=>{
  show(0);
  expect(read(heading)).toBe("0 requests");
  cleanup();
  show(undefined,false);
  expect(screen.queryByText(heading)).toBeNull();
});

it.each([-1,1.2,NaN,null,"2",5])("does not present a malformed or inconsistent MCP subtotal (%s)", value=>{
  show(value);
  expect(read(heading)).toBe("Unknown");
  expect(read("API reported")).toBe("4 requests");
});

it("rejects a subset when the encompassing report has inconsistent total requests",()=>{
  show(2,true,{...base,calls:3});
  expect(read(heading)).toBe("Unknown");
  expect(read("API reported")).toBe("Unknown");
  expect(read("Mixed counts")).toBe("1 requests");
});
it("marks just the contradictory source subtotals unknown; keeps exact zeros",()=>{
  show(undefined,false,{...base,calls:2,api_calls:2,mixed_calls:3,local_calls:0,historical_calls:4});
  const rows=screen.getByText("API reported",{selector:"dt"}).closest("dl")!;
  expect(Array.from(rows.querySelectorAll("dd"),cell=>cell.textContent)).toEqual(["2 requests","Unknown","0 requests","Unknown"]);
});

it("keeps independently reported source counts when the overall count is unavailable",()=>{
  show(0,true,{...base,calls:NaN});
  expect(read("API reported")).toBe("4 requests");
  expect(read("Mixed counts")).toBe("1 requests");
  expect(read(heading)).toBe("Unknown");
});
