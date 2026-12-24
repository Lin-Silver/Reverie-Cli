// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { AnswerBlock } from "./answer-blocks";
import { I18nProvider } from "./i18n";
import { RichAnswer } from "./RichAnswer";

afterEach(cleanup);

type Table = Extract<AnswerBlock, {type:"table"}>;
const table = (options: Partial<Table> = {}): Table => ({type:"table", columns:["Item"], rows:[["Sample"]], ...options});

it("gives caption-only scroll regions distinct accessible names without inventing headings", () => {
  render(<I18nProvider language="en-US">
    <RichAnswer block={table({caption:"January results"})} />
    <RichAnswer block={table({caption:"February results"})} />
  </I18nProvider>);
  const january = screen.getByRole("region",{name:"January results"});
  const february = screen.getByRole("region",{name:"February results"});
  expect(january).not.toBe(february);
  for (const region of [january, february]) {
    const caption = within(region).getByText(region === january ? "January results" : "February results");
    expect(caption.tagName).toBe("CAPTION");
    expect(region.getAttribute("aria-labelledby")).toBe(caption.id);
    expect(region.tabIndex).toBe(0);
    expect(within(region).getByRole("table")).toBeTruthy();
    expect(within(region).getAllByRole("row")).toHaveLength(2);
    expect(region.hasAttribute("aria-describedby")).toBe(false);
  }
  expect(screen.queryAllByRole("heading")).toHaveLength(0);
});

it("keeps the title as the region label and associates the real empty state without fake rows", () => {
  render(<I18nProvider language="en-US"><RichAnswer block={table({title:"Overview",caption:"Whole year",rows:[],columns:[]})} /></I18nProvider>);
  const region = screen.getByRole("region",{name:"Overview",description:"No data"});
  const heading = screen.getByRole("heading",{name:"Overview"});
  const empty = within(region).getByText("No data");
  expect(region.getAttribute("aria-labelledby")).toBe(heading.id);
  expect(region.getAttribute("aria-describedby")).toBe(empty.id);
  expect(within(region).getByText("Whole year").tagName).toBe("CAPTION");
  expect(within(region).queryAllByRole("row")).toHaveLength(0);
  expect(within(region).queryAllByRole("columnheader")).toHaveLength(0);
});

it("updates the localized empty description and removes it when data arrives while keeping region focus", () => {
  const display = (language:"en-US"|"zh-CN", rows:Table["rows"]) => <I18nProvider language={language}><RichAnswer block={table({rows})} /></I18nProvider>;
  const {rerender} = render(display("en-US",[]));
  const region = screen.getByRole("region",{name:"Table",description:"No data"});
  region.focus();
  expect(region.getAttribute("aria-describedby")).toBe(within(region).getByText("No data").id);
  rerender(display("zh-CN",[]));
  expect(screen.getByRole("region",{name:"表格",description:"暂无数据"})).toBe(region);
  expect(document.activeElement).toBe(region);
  rerender(display("zh-CN",[["Sample"]]));
  expect(screen.getByRole("region",{name:"表格"})).toBe(region);
  expect(document.activeElement).toBe(region);
  expect(region.hasAttribute("aria-describedby")).toBe(false);
  expect(within(region).queryByText("暂无数据")).toBeNull();
  expect(within(region).getByRole("cell",{name:"Sample"})).toBeTruthy();
});
