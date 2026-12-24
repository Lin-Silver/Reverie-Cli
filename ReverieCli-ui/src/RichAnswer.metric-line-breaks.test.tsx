// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { parseAnswerBlock } from "./answer-blocks";
import { RichAnswer } from "./RichAnswer";
import { I18nProvider } from "./i18n";

afterEach(cleanup);

function show(raw: string) {
  const block = parseAnswerBlock(raw);
  if (!block || block.type !== "metrics") throw new Error("Expected a valid metric block");
  const { container } = render(<I18nProvider language="en-US"><RichAnswer block={block} /></I18nProvider>);
  return { grid: container.querySelector("dl"), values: [...container.querySelectorAll("dd")] };
}

it.each(["\n", "\r\n", "\r"])("keeps explicit %j in normal wrapping metric values", lineBreak => {
  const value = "Ready for review" + lineBreak + "Awaiting the second confirmation";
  const { grid, values: [description] } = show(JSON.stringify({ type: "metrics", items: [{ label: "Status", value }] }));
  expect(description.textContent).toBe(value);
  expect(description.classList.contains("answer-metric-value-long")).toBe(false);
  expect(description.hasAttribute("tabindex")).toBe(false);
  expect(grid?.classList.contains("answer-metrics-has-long-values")).toBe(false);
});

it("retains the long-number layout for an exact numeric token without forcing multiline neighbors into it", () => {
  const description = "Status update\n\nAwaiting the second confirmation";
  const raw = '{"type":"metrics","items":[{"label":"Status","value":' + JSON.stringify(description) +
    '},{"label":"Recorded total","value":9007199254740993}]}';
  const { grid, values: [text, number] } = show(raw);
  expect(text.textContent).toBe(description);
  expect(text.classList.contains("answer-metric-value-long")).toBe(false);
  expect(text.hasAttribute("tabindex")).toBe(false);
  expect(number.textContent).toBe("9007199254740993");
  expect(number.classList.contains("answer-metric-value-long")).toBe(true);
  expect(number.getAttribute("tabindex")).toBe("0");
  expect(grid?.classList.contains("answer-metrics-has-long-values")).toBe(true);
});

it("preserves scrollable display for existing long single-line string values", () => {
  const value = "0000123456789012345";
  const { grid, values: [identifier] } = show(JSON.stringify({ type: "metrics", items: [{ label: "Identifier", value }] }));
  expect(identifier.textContent).toBe(value);
  expect(identifier.classList.contains("answer-metric-value-long")).toBe(true);
  expect(identifier.getAttribute("tabindex")).toBe("0");
  expect(grid?.classList.contains("answer-metrics-has-long-values")).toBe(true);
});
