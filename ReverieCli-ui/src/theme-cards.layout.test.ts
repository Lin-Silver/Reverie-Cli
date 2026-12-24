import { readFileSync } from "node:fs";
import { parse, type Declaration, type Rule } from "postcss";
import { describe, expect, it } from "vitest";

const load = (name: string) => parse(readFileSync(new URL(name, import.meta.url), "utf8"));
const base = load("./styles.css");
const rule = (selector: string) => base.nodes.find((node): node is Rule => node.type === "rule" && node.selector === selector);
const prop = (selector: string, name: string) =>
  rule(selector)?.nodes.filter((node): node is Declaration => node.type === "decl" && node.prop === name).at(-1)?.value;
const px = (value: string | undefined) => Number.parseInt(value ?? "", 10);

describe("shared appearance theme-card stylesheet", () => {
  it("fits the three theme choices to available settings content, not the viewport", () => {
    const cols = prop(".theme-grid", "grid-template-columns");
    const width = Number(cols?.match(/^repeat\(auto-fit,\s*minmax\(min\((\d+)px,\s*100%\),\s*1fr\)\)$/)?.[1]);
    const gap = px(prop(".theme-grid", "gap"));
    expect(width).toBe(200);
    const tracks = (available: number) =>
      Math.min(3, Math.max(1, Math.floor((available + gap) / (Math.min(width, available) + gap))));
    // Content-box geometry for the three actual choices (system/dark/light),
    // not measurements from a real browser or physical DPI.
    expect([300, 400, 410, 619, 620, 900].map(tracks)).toEqual([1, 1, 2, 2, 3, 3]);
    const pad = px(prop(".theme-card", "padding"));
    const border = px(prop(".theme-card", "border"));
    const innerGap = px(prop(".theme-card-copy", "gap"));
    const fixedColumns = prop(".theme-card-copy", "grid-template-columns")?.match(/^(\d+)px\s+minmax\(0,\s*1fr\)\s+(\d+)px$/);
    expect(fixedColumns).not.toBeUndefined();
    const fixed = Number(fixedColumns?.[1]) + Number(fixedColumns?.[2]) + 2 * (pad + border + innerGap);
    const textWidth = (available: number) => (available - gap * (tracks(available) - 1)) / tracks(available) - fixed;
    expect(textWidth(410)).toBeGreaterThanOrEqual(98);
    expect(textWidth(620)).toBeGreaterThanOrEqual(98);
  });

  it("keeps labels wrap-safe in both Classic and Glass without changing their visual state", () => {
    expect(prop(".theme-card", "min-width")).toBe("0");
    expect(prop(".theme-card-copy > div", "min-width")).toBe("0");
    expect(prop(".theme-card-copy > div", "white-space")).toBe("normal");
    expect(prop(".theme-card-copy > div", "overflow-wrap")).toBe("anywhere");
    // Every later theme stylesheet uses the same shared track/wrap layout.
    for (const file of ["./desktop.css", "./liquid-glass.css", "./classic-light.css", "./ui-density.css"]) {
      load(file).walkRules(node => {
        if (node.selector.includes(".theme-grid")) {
          expect(node.nodes.some(decl => decl.type === "decl" && decl.prop === "grid-template-columns")).toBe(false);
        }
        if (node.selector.includes(".theme-card-copy > div")) {
          expect(node.nodes.some(decl => decl.type === "decl" && ["white-space", "overflow-wrap"].includes(decl.prop))).toBe(false);
        }
      });
    }
    expect(prop(".theme-card.active", "border-color")).toBe("var(--accent-2)");
  });
});
