import { readFileSync } from "node:fs";
import { parse, type AtRule, type Declaration, type Rule } from "postcss";
import { describe, expect, it } from "vitest";

const source = (name: string) => parse(readFileSync(new URL(name, import.meta.url), "utf8"));
const base = source("./styles.css");
const glass = source("./liquid-glass.css");
const narrow = glass.nodes
  .filter((node): node is Rule => node.type === "rule" && node.selector.includes('data-ui="liquid-glass"'))
  .flatMap(node => node.nodes)
  .find((node): node is AtRule => node.type === "atrule" && node.name === "media" && node.params === "(max-width: 900px)");

function declaration(rule: Rule | undefined, key: string): string | undefined {
  return rule?.nodes.filter((node): node is Declaration => node.type === "decl" && node.prop === key).at(-1)?.value;
}
function rule(selector: string): Rule | undefined {
  if (narrow?.type !== "atrule") return undefined;
  return narrow.nodes?.find((node): node is Rule => node.type === "rule" && node.selector === selector);
}

describe("Liquid Glass compact settings navigation stylesheet", () => {
  it("uses width-aware tracks rather than full-width flex rows for seven settings tabs", () => {
    const nav = rule(".settings-nav");
    expect(declaration(nav, "display")).toBe("grid");
    const columns = declaration(nav, "grid-template-columns");
    const minTrack = Number(columns?.match(/^repeat\(auto-fit,\s*minmax\(min\((\d+)px,\s*100%\),\s*1fr\)\)$/)?.[1]);
    const gap = Number.parseInt(declaration(nav, "gap") ?? "", 10);
    expect(minTrack).toBe(124);
    expect(gap).toBe(4);
    // Synthetic content-box widths, not a physical-window or screenshot claim.
    const rows = (available: number) =>
      Math.ceil(7 / Math.max(1, Math.floor((available + gap) / (Math.min(minTrack, available) + gap))));
    expect(rows(680)).toBe(2);
    expect(rows(260)).toBe(4);
    expect(rows(80)).toBe(7); // Single track can be narrower than its nominal minimum.
    expect(declaration(rule(".settings-nav > div"), "display")).toBe("none");
  });

  it("keeps wrapped labels and all tabs reachable without consuming the whole settings page", () => {
    const nav = rule(".settings-nav");
    const button = rule(".settings-nav button");
    expect(declaration(nav, "max-height")).toBe("min(40vh, 220px)");
    expect(declaration(nav, "overflow-y")).toBe("auto");
    expect(declaration(nav, "align-content")).toBe("start");
    expect(declaration(nav, "min-width")).toBe("0");
    expect(declaration(button, "min-width")).toBe("0");
    expect(declaration(button, "white-space")).toBe("normal");
    expect(declaration(button, "overflow-wrap")).toBe("anywhere");
    // The content retains a scrollable row, while wide/Classic navigation still
    // uses the ordinary full-width sidebar buttons rather than this compact grid.
    expect(declaration(rule(".settings-page"), "grid-template-rows")).toBe("auto minmax(0, 1fr)");
    const wideButton = base.nodes.find(node => node.type === "rule" && node.selector === ".settings-nav button") as Rule;
    expect(declaration(wideButton, "width")).toBe("100%");
  });
});
