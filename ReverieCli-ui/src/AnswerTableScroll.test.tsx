// @vitest-environment jsdom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { RichAnswer } from "./RichAnswer";
import { I18nProvider } from "./i18n";
import type { AnswerBlock } from "./answer-blocks";

type Width = { visible: number; scroll: number };
let widths: Map<string, Width>;
let callbacks: Set<() => void>;
const notify = () => act(() => { [...callbacks].forEach(callback => callback()); });
const markdown = (header: string) => "| " + header + " | Second |\n| --- | --- |\n| First value | The other value |";
const EnglishHint = "The table extends beyond the available width. Scroll horizontally to read its full contents.";
const ChineseHint = "表格超出当前显示宽度，可横向滚动查看完整内容。";

beforeEach(() => {
  widths = new Map();
  callbacks = new Set();
  vi.stubGlobal("ResizeObserver", class {
    private callback: () => void;
    constructor(callback: () => void) { this.callback = callback; callbacks.add(callback); }
    observe() {}
    disconnect() { callbacks.delete(this.callback); }
  });
  const box = (node: HTMLElement) => widths.get(node.querySelector("th")?.textContent ?? "");
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
    return this.classList.contains("answer-table-scroll") ? box(this)?.visible ?? 0 : 0;
  });
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
    return this.classList.contains("answer-table-scroll") ? box(this)?.scroll ?? 0 : 0;
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("discloses actual ordinary Markdown table overflow and removes the hint when resized without changing focus or scroll", () => {
  widths.set("Header", { visible: 320, scroll: 650 });
  render(<I18nProvider language="en-US"><AnswerMarkdown>{markdown("Header")}</AnswerMarkdown></I18nProvider>);
  const region = screen.getByRole("region", { name: "Table", description: EnglishHint });
  const hint = screen.getByText(EnglishHint);
  expect(region.getAttribute("aria-describedby")).toBe(hint.id);
  expect(region.contains(hint)).toBe(false); // Remains visible outside the scroller.
  expect(within(region).getByText("The other value")).toBeTruthy();
  expect(region.tabIndex).toBe(0);
  act(() => region.focus());
  region.scrollLeft = 20;
  widths.set("Header", { visible: 700, scroll: 700 });
  notify();
  expect(screen.getByRole("region", { name: "Table" })).toBe(region);
  expect(screen.queryByText(EnglishHint)).toBeNull();
  expect(region.hasAttribute("aria-describedby")).toBe(false);
  expect(document.activeElement).toBe(region);
  expect(region.scrollLeft).toBe(20); // No programmatic scrolling.
});

it("preserves a rich table's real title and empty-state description while adding a localized overflow description", () => {
  widths.set("Long Header", { visible: 220, scroll: 490 });
  const block: Extract<AnswerBlock, {type:"table"}> = { type:"table", title:"Overview", caption:"Actual caption", columns:["Long Header"], rows:[] };
  const make=(rows: typeof block.rows) => <I18nProvider language="zh-CN"><RichAnswer block={{...block,rows}} /></I18nProvider>;
  const view = render(make([]));
  const region = screen.getByRole("region",{name:"Overview",description:"暂无数据 " + ChineseHint});
  expect(within(region).getByText("Actual caption").tagName).toBe("CAPTION");
  expect(region.getAttribute("aria-describedby")?.split(" ")).toEqual([within(region).getByText("暂无数据").id,screen.getByText(ChineseHint).id]);
  act(() => region.focus());
  view.rerender(make([["visible row"]]));
  expect(screen.getByRole("region",{name:"Overview",description:ChineseHint})).toBe(region);
  expect(within(region).getByText("visible row")).toBeTruthy();
  expect(document.activeElement).toBe(region);
});

it("keeps independent table hints accurate after live content changes and does not claim overflow while unmeasured", () => {
  widths.set("Unmeasured", { visible: 0, scroll: 500 });
  widths.set("Wide", { visible: 300, scroll: 600 });
  widths.set("Narrow", { visible: 400, scroll: 400 });
  const make=(first: string) => <I18nProvider language="en-US"><AnswerMarkdown streaming>{markdown(first)+"\n\n"+markdown("Wide")}</AnswerMarkdown></I18nProvider>;
  const view=render(make("Unmeasured"));
  let regions=screen.getAllByRole("region",{name:"Table"});
  expect(regions[0].hasAttribute("aria-describedby")).toBe(false);
  expect(regions[1].hasAttribute("aria-describedby")).toBe(true);
  expect(screen.getAllByText(EnglishHint)).toHaveLength(1);
  widths.set("Unmeasured", { visible: 250, scroll: 500 });
  notify();
  regions=screen.getAllByRole("region",{name:"Table"});
  expect(screen.getAllByText(EnglishHint)).toHaveLength(2);
  expect(regions[0].getAttribute("aria-describedby")).not.toBe(regions[1].getAttribute("aria-describedby"));
  view.rerender(make("Narrow"));
  regions=screen.getAllByRole("region",{name:"Table"});
  expect(regions[0].hasAttribute("aria-describedby")).toBe(false);
  expect(regions[1].hasAttribute("aria-describedby")).toBe(true);
  expect(screen.getAllByText(EnglishHint)).toHaveLength(1);
  view.unmount();
  expect(callbacks.size).toBe(0);
});
