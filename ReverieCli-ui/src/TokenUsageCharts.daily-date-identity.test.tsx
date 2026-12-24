// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider } from "./i18n";
import { DailyTokenChart } from "./TokenUsageCharts";

afterEach(cleanup);
const show = (dates: string[], currency?: string) => render(<I18nProvider language="en-US"><DailyTokenChart label="Daily date identity" currency={currency} points={dates.map((date,i)=>({date,value:i+1}))}/></I18nProvider>);
const chart = () => screen.queryByRole("img",{name:"Daily date identity"});
const notice = "Daily date identities are invalid, duplicated, or out of order. The trend is unconfirmed; returned rows are shown for reference only.";

it.each(["2026-02-30","2026-2-01","2026-02-01T00:00:00Z","2026-04-31"])("does not turn %s into a valid UTC daily measurement", bad => {
  show(["2026-02-01",bad]);
  expect(chart()).toBeNull();
  expect(screen.getByText(notice)).toBeTruthy();
  expect(screen.getAllByRole("row")).toHaveLength(3);
  expect(screen.getByText("2026-02-01",{selector:"td"})).toBeTruthy();
});
it.each([
  {dates:["2026-02-03","2026-02-01"]},
  {dates:["2026-02-01","2026-02-01"]},
  {dates:["2026-02-01","2026-02-03","2026-02-02"]},
])("rejects inconsistent chronology: $dates", ({dates}) => {
  show(dates,"USD");
  expect(chart()).toBeNull();
  expect(screen.getByText(notice)).toBeTruthy();
  expect(screen.getAllByRole("row")).toHaveLength(dates.length+1);
});
it("keeps real leap days and gaps in an ordered UTC series", () => {
  show(["2028-02-28","2028-02-29","2028-03-02"]);
  expect(chart()?.querySelectorAll("circle")).toHaveLength(3);
  expect(screen.queryByText(notice)).toBeNull();
  expect(screen.getAllByRole("row")).toHaveLength(4);
});
