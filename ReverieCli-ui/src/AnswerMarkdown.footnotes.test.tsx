// @vitest-environment jsdom
import { cleanup, render, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { I18nProvider } from "./i18n";

afterEach(cleanup);

const footnote = "First[^a], repeated[^a], second[^b].\n\n[^a]: First explanation.\n[^b]: Second explanation.";

it("presents actual GFM footnote references and backreferences as readable text without file or external actions", () => {
  const openExternal = vi.fn();
  window.reverie = { openExternal } as unknown as typeof window.reverie;
  const content = footnote + "\n\n[Local fixture](note.md#L3) and [ordinary fragment](#user-content-fn-a).";
  const { container } = render(<I18nProvider language="en-US"><AnswerMarkdown>{content}</AnswerMarkdown></I18nProvider>);
  const references = [...container.querySelectorAll<HTMLElement>("sup .answer-footnote-reference")];
  expect(references.map(ref => ref.textContent)).toEqual(["[1]", "[1]", "[2]"]);
  const definitions = [...container.querySelectorAll<HTMLElement>("section.footnotes li")];
  expect(definitions).toHaveLength(2);
  expect(definitions[0].textContent).toContain("First explanation.");
  expect(definitions[1].textContent).toContain("Second explanation.");
  expect(references.map(ref => ref.getAttribute("aria-describedby"))).toEqual([definitions[0].id, definitions[0].id, definitions[1].id]);
  const returns = [...container.querySelectorAll<HTMLElement>("section.footnotes .answer-footnote-backreference")];
  expect(returns).toHaveLength(3);
  expect(returns.every(ref => ref.getAttribute("aria-hidden") === "true" && ref.textContent?.includes("↩"))).toBe(true);
  expect(container.querySelector("sup a, section.footnotes a")).toBeNull();
  expect(references.every(ref => !ref.hasAttribute("href") && !ref.hasAttribute("tabindex") && ref.tagName === "SPAN")).toBe(true);
  // Other existing link rendering is unchanged; we do not activate any link.
  expect(within(container).getByRole("link", { name: "Local fixture" }).getAttribute("href")).toBe("note.md#L3");
  expect(within(container).getByRole("link", { name: "ordinary fragment" }).getAttribute("href")).toBe("#user-content-fn-a");
  expect(openExternal).not.toHaveBeenCalled();
});

it("binds references to their own message even when two messages reuse footnote names, retaining the visible source in both languages", () => {
  const contents = <><I18nProvider language="zh-CN"><AnswerMarkdown>{footnote}</AnswerMarkdown></I18nProvider>
    <I18nProvider language="en-US"><AnswerMarkdown>{footnote.replace("First explanation.", "Another explanation.")}</AnswerMarkdown></I18nProvider></>;
  const { container, rerender } = render(contents);
  const messages = [...container.querySelectorAll<HTMLElement>(".answer-markdown")];
  expect(messages).toHaveLength(2);
  const ids = [...container.querySelectorAll<HTMLElement>("[id]")].map(node => node.id);
  expect(new Set(ids).size).toBe(ids.length);
  expect(within(messages[0]).getByRole("heading", { name: "脚注" })).toBeTruthy();
  expect(within(messages[1]).getByRole("heading", { name: "Footnotes" })).toBeTruthy();
  const refs = messages.map(message => message.querySelector<HTMLElement>(".answer-footnote-reference")!);
  const destinations = refs.map(ref => ref.getAttribute("aria-describedby")!);
  for (const [index, message] of messages.entries()) {
    const target = document.getElementById(destinations[index]);
    expect(target && message.contains(target)).toBe(true);
    expect(target?.textContent).toContain(index === 0 ? "First explanation." : "Another explanation.");
  }
  expect(destinations[0]).not.toBe(destinations[1]);
  rerender(<><I18nProvider language="zh-CN"><AnswerMarkdown streaming>{footnote}</AnswerMarkdown></I18nProvider>
    <I18nProvider language="en-US"><AnswerMarkdown>{footnote.replace("First explanation.", "Another explanation.")}</AnswerMarkdown></I18nProvider></>);
  expect([...container.querySelectorAll(".answer-markdown")].map(message => message.querySelector(".answer-footnote-reference")?.getAttribute("aria-describedby"))).toEqual(destinations);
});
