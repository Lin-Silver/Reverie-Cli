// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { I18nProvider } from "./i18n";

afterEach(cleanup);

it("preserves source text for surplus GFM table cells without turning new content into links or code actions", () => {
  const openExternal = vi.fn();
  window.reverie = { openExternal } as unknown as typeof window.reverie;
  const first = "| One | Two | Third value | [additional text](extra.md) |";
  const second = "| Alpha | Beta | 额外\\|字段 |";
  const content = ["| Heading A | Heading B |", "| --- | --- |", first, "| Complete | row |", second].join("\n");
  const { container } = render(<I18nProvider language="en-US"><AnswerMarkdown>{content}</AnswerMarkdown></I18nProvider>);
  const table = screen.getByRole("table");
  expect(within(table).getAllByRole("columnheader")).toHaveLength(2);
  expect(within(table).getByText("Complete")).toBeTruthy();
  expect(within(table).queryByText("Third value")).toBeNull(); // Standard aligned table unchanged.
  expect(screen.getByText(/Some rows have more cells than the header/)).toBeTruthy();
  expect(screen.getByRole("note")).toBeTruthy();
  const source = container.querySelector("pre");
  expect(source?.textContent).toBe(first + "\n" + second);
  expect(container.querySelector("pre a, pre button, pre code")).toBeNull();
  expect(screen.queryByRole("link", { name: "additional text" })).toBeNull();
  expect(openExternal).not.toHaveBeenCalled();
});

it("leaves proper and short GFM rows unchanged and updates the reading warning when a streamed table gains the missing header", () => {
  const short = "| A | B |\n| --- | --- |\n| one |";
  const over = short + "\n| two | three | four |";
  const grown = "| A | B | C |\n| --- | --- | --- |\n| one |\n| two | three | four |";
  const wrap = (source: string, streaming = false) => <I18nProvider language="zh-CN"><AnswerMarkdown streaming={streaming}>{source}</AnswerMarkdown></I18nProvider>;
  const { container, rerender } = render(wrap(short));
  expect(screen.getAllByRole("cell")).toHaveLength(2);
  expect(container.querySelector("pre")).toBeNull();
  rerender(wrap(over, true));
  expect(screen.getByText(/表格有超出表头的单元格/)).toBeTruthy();
  expect(container.querySelector("pre")?.textContent).toBe("| two | three | four |");
  rerender(wrap(grown));
  expect(screen.queryByRole("note")).toBeNull();
  expect(container.querySelector("pre")).toBeNull();
  expect(within(screen.getByRole("table")).getByText("four")).toBeTruthy();
});

it("keeps each surplus row attached to its own table, including nested quote tables", () => {
  const content = "> | A |\n> | --- |\n> | 1 | excess one |\n\n| B |\n| --- |\n| 2 | excess two |";
  const { container } = render(<AnswerMarkdown>{content}</AnswerMarkdown>);
  const quote = container.querySelector("blockquote");
  expect(quote?.querySelector("pre")?.textContent).toBe("| 1 | excess one |");
  const pre = [...container.querySelectorAll("pre")].map(node => node.textContent);
  expect(pre).toEqual(["| 1 | excess one |", "| 2 | excess two |"]);
  expect(screen.getAllByRole("note")).toHaveLength(2);
});
