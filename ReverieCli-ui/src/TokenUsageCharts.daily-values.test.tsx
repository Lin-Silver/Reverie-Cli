// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider } from "./i18n";
import { DailyTokenChart, tokenMoney } from "./TokenUsageCharts";

afterEach(cleanup);
const point = (day: number, value: number) => ({date:"2028-02-" + day.toString().padStart(2, "0"), value});
const rows = () => screen.getAllByRole("row").slice(1).map(row => [...row.querySelectorAll("td")].map(cell => cell.textContent));
const show = (points: Array<{date:string;value:number}>, currency?: string) => render(<I18nProvider language="en-US"><DailyTokenChart label="Synthetic chart" points={points} currency={currency}/></I18nProvider>);
const chart = () => screen.getByRole("img", {name:"Synthetic chart"});
const chartY = () => [...chart().querySelectorAll("circle")].map(marker=>Number(marker.getAttribute("cy")));

it.each(["USD","CNY"])("uses the positive %s daily maximum rather than a fixed one-unit axis", currency => {
  show([point(1,0),point(2,0.002),point(3,0.008)], currency);
  expect(chartY()).toEqual([150,120,30]);
  expect(chart().querySelectorAll("g text")[2]?.textContent).toBe(tokenMoney(0.008,currency));
  expect(rows().map(row=>row[1])).toEqual([0,0.002,0.008].map(value=>tokenMoney(value,currency)));
});

it("keeps explicit zero and the correct dates but omits unavailable costs from geometry and leaves gaps", () => {
  show([point(1,0),point(2,0.002),point(3,null as unknown as number),point(4,0.008),point(5,0.004),point(6,NaN)],"USD");
  expect(chartY()).toEqual([150,120,30,90]);
  expect(chart().querySelectorAll("circle title")[0]?.textContent).toContain("2028-02-01");
  expect(chart().querySelectorAll("polyline")).toHaveLength(2);
  expect(rows().map(row=>row[1])).toEqual([tokenMoney(0,"USD"),tokenMoney(0.002,"USD"),"Unknown",tokenMoney(0.008,"USD"),tokenMoney(0.004,"USD"),"Unknown"]);
});

it("does not turn invalid token counts into measured zero or connect across an explicitly unknown day", () => {
  show([point(1,0),point(2,7),point(3,null as unknown as number),point(4,10),point(5,2),point(6,-3)]);
  expect(chartY()).toEqual([150,66,30,126]);
  expect(chart().querySelectorAll("polyline")).toHaveLength(2);
  expect(rows().map(row=>row[1])).toEqual(["0","7","Unknown","10","2","Unknown"]);
});

it("retains rows when all daily data is unavailable without plotting fabricated points", () => {
  show([point(1,NaN),point(2,-1)],"USD");
  expect(screen.queryByRole("img",{name:"Synthetic chart"})).toBeNull();
  expect(rows()).toEqual([["2028-02-01","Unknown"],["2028-02-02","Unknown"]]);
  expect(screen.getByText("No measured daily values are available.")).toBeDefined();
});

it("retains a finite zero-only cost axis with measured zero points", () => {
  show([point(1,0),point(2,0)],"USD");
  expect(chartY()).toEqual([150,150]);
  expect(rows().map(row=>row[1])).toEqual([tokenMoney(0,"USD"),tokenMoney(0,"USD")]);
});