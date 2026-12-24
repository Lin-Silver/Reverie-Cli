// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";

afterEach(cleanup);

it("preserves literal inline spacing and permits long inline tokens to wrap, without restyling blocks", () => {
  const selector = ".answer-markdown code:not(pre code)";
  const css = readFileSync("src/answer-markdown.css", "utf8");
  const declaration = css.match(/\.answer-markdown code:not\(pre code\)\s*\{([^}]+)\}/)?.[1];
  expect(declaration).toMatch(/white-space:\s*break-spaces\s*;/);
  expect(declaration).toMatch(/overflow-wrap:\s*anywhere\s*;/);
  const ticks = String.fromCharCode(96);
  const long = "x".repeat(180);
  const source = ["A " + ticks + "x  y" + ticks + " B.", "", "- " + ticks + long + ticks,
    "", ticks.repeat(3) + "text", "block  spacing", ticks.repeat(3)].join("\n");
  const {container} = render(<AnswerMarkdown>{source}</AnswerMarkdown>);
  expect([...container.querySelectorAll(selector)].map(node => node.textContent)).toEqual(["x  y", long]);
  expect(container.querySelector("pre code")?.matches(selector)).toBe(false);
  expect(container.querySelector("pre code")?.textContent).toContain("block  spacing");
});
