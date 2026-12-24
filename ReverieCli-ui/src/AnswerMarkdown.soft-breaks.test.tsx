// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";

afterEach(cleanup);

it.each(["\r", "\r\n", "\n"])("renders ordinary soft breaks for %j in streamed and final replies", eol => {
  const source = ["First line", "**Second line", "Third line**", "", "- Item", "  Continuation"].join(eol);
  const { container, rerender } = render(<AnswerMarkdown>{source}</AnswerMarkdown>);
  expect(container.querySelectorAll("p > br")).toHaveLength(1);
  expect(container.querySelectorAll("p strong br")).toHaveLength(1);
  expect(container.querySelectorAll("li br")).toHaveLength(1);
  expect(container.querySelector("p")?.textContent).not.toContain("\r");
  const final = container.innerHTML;
  rerender(<AnswerMarkdown streaming>{source}</AnswerMarkdown>);
  expect(container.innerHTML).toBe(final);
});

it("renders one break per mixed separator instead of collapsing CR or doubling CRLF", () => {
  const { container } = render(<AnswerMarkdown>{"First\rSecond\r\nThird\nFourth"}</AnswerMarkdown>);
  expect(container.querySelectorAll("p br")).toHaveLength(3);
  expect(container.querySelector("p")?.textContent?.replace(/\s+/g, "")).toBe("FirstSecondThirdFourth");
});

it("does not add a second hard break or turn fenced code newlines into break elements", () => {
  const source = "First\\\rSecond\r\r" + "\x60\x60\x60text\rA\rB\r\x60\x60\x60";
  const { container } = render(<AnswerMarkdown>{source}</AnswerMarkdown>);
  expect(container.querySelectorAll("p br")).toHaveLength(1);
  const code = container.querySelector("pre code");
  expect(code).not.toBeNull();
  expect(code?.querySelector("br")).toBeNull();
  expect(code?.textContent?.replace(/\r\n?/g, "\n").trimEnd()).toBe("A\nB");
});
