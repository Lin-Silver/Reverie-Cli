// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider } from "./i18n";
import { RichAnswer } from "./RichAnswer";
import { parseAnswerBlock } from "./answer-blocks";

afterEach(cleanup);

function cards(numbered: boolean) {
  const block = parseAnswerBlock(JSON.stringify({ type: "cards", numbered, items: [
    { title: " \t\u3000\u00a0", description: "Keeps its body", details: ["A useful detail"] },
    { title: "", description: "Only the heading is absent", badge: { text: "Verified" } },
    { title: "  0\nitems ", description: "A named card" },
  ] }));
  if (!block) throw new Error("Expected valid declarative cards");
  return <I18nProvider language="en-US"><RichAnswer block={block}/></I18nProvider>;
}

it("does not give unnamed cards phantom headings or promote their body and badge to titles", () => {
  render(cards(false));
  const [first, second, third] = screen.getAllByRole("article");
  expect(within(first).queryByRole("heading")).toBeNull();
  expect(first.querySelector(".answer-card-heading")).toBeNull();
  expect(within(first).getByText("Keeps its body")).toBeTruthy();
  expect(within(first).getByText("A useful detail")).toBeTruthy();
  expect(within(second).queryByRole("heading")).toBeNull();
  expect(within(second).getByText("Verified")).toBeTruthy();
  expect(within(second).getByText("Only the heading is absent")).toBeTruthy();
  expect(within(third).getByRole("heading", { level: 3 }).textContent).toBe("  0\nitems ");
});

it("preserves every ordinal without announcing a bare number as a heading", () => {
  render(cards(true));
  const [first, second, third] = screen.getAllByRole("article");
  expect(within(first).getByText("1.")).toBeTruthy();
  expect(within(second).getByText("2.")).toBeTruthy();
  expect(within(first).queryByRole("heading")).toBeNull();
  expect(within(second).queryByRole("heading")).toBeNull();
  expect(within(second).getByText("Verified")).toBeTruthy();
  expect(within(third).getByRole("heading", { level: 3 }).textContent).toBe("3.   0\nitems ");
});

it.each([false, true])("keeps zero-width wrap hints out of heading navigation, without editing named titles (numbered %s)", numbered => {
  const visibleTitle = "  ชื่อ\u200Bหน้า 👩‍🔬  ";
  const block = parseAnswerBlock(JSON.stringify({ type: "cards", numbered, items: [
    { title: "\u200B", description: "Body one" },
    { title: " \t\u200B　\u200B\n", description: "Body two", badge: { text: "Legend", tone: "info" }, details: ["Extra detail"] },
    { title: visibleTitle, description: "Body three" },
  ] }));
  if (!block) throw new Error("Expected legal declarative cards");
  render(<I18nProvider language="en-US"><RichAnswer block={block}/></I18nProvider>);
  const [first, second, third] = screen.getAllByRole("article");
  expect(within(first).queryByRole("heading")).toBeNull();
  expect(within(second).queryByRole("heading")).toBeNull();
  expect(first.querySelector(".answer-card-number")?.textContent ?? null).toBe(numbered ? "1." : null);
  expect(second.querySelector(".answer-card-number")?.textContent ?? null).toBe(numbered ? "2." : null);
  expect(within(first).getByText("Body one")).toBeTruthy();
  expect(within(second).getByText("Legend")).toBeTruthy();
  expect(within(second).getByText("Extra detail")).toBeTruthy();
  expect(within(third).getByRole("heading", { level: 3 }).textContent).toBe(numbered ? `3. ${visibleTitle}` : visibleTitle);
});
