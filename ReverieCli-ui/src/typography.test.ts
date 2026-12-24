/// <reference types="node" />

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("desktop typography", () => {
  it("uses one Windows-aware UI and monospace font stack", () => {
    expect(styles).toContain('"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei"');
    expect(styles).toContain('--font-mono: "Cascadia Mono", "Cascadia Code"');
  });

  it("keeps captions readable and avoids fractional type scaling", () => {
    expect(styles).toContain("--font-caption: 11px");
    expect(styles).toContain(':root[data-font-size="compact"]');
    expect(styles).toContain(':root[data-font-size="large"]');
    expect(styles).not.toContain("--type-scale");

    const fixedSizes = [...styles.matchAll(/font-size:\s*([0-9]+(?:\.[0-9]+)?)px/g)]
      .map((match) => Number(match[1]));
    expect(fixedSizes.every((size) => size >= 11)).toBe(true);
    expect(fixedSizes.every(Number.isInteger)).toBe(true);
  });
});

const liquidGlassStyles=readFileSync(new URL("./liquid-glass.css",import.meta.url),"utf8");
const sizes=["compact","comfortable","large"] as const;

function fontToken(css:string,selector:string,token:"ui"|"body"):number|undefined {
  // These typography blocks contain declarations only. Use the last matching
  // declaration, like the later shared density overrides in styles.css.
  const rule=css.replace(/\r\n/g,"\n").split(selector+" {").slice(1).at(-1)?.split("}")[0];
  const raw=rule?.match(new RegExp("--font-"+token+":\\s*(\\d+)px"))?.[1];
  return raw ? Number(raw) : undefined;
}

it("preserves the Classic interface and body typography progression",()=>{
  const defaults=':root,\n:root[data-theme="dark"]';
  const values=(token:"ui"|"body")=>sizes.map(size=>fontToken(styles,':root[data-font-size="'+size+'"]',token)??fontToken(styles,defaults,token));
  expect(values("ui")).toEqual([12,13,14]);
  expect(values("body")).toEqual([13,14,16]);
});

it("makes Liquid Glass Large visibly larger than Comfortable for interface text, not only message bodies",()=>{
  const defaults=':root,\n:root[data-theme="dark"]';
  const values=(token:"ui"|"body")=>sizes.map(size=>
    fontToken(liquidGlassStyles,'&[data-font-size="'+size+'"]',token)??
    fontToken(styles,':root[data-font-size="'+size+'"]',token)??
    fontToken(styles,defaults,token)
  );
  expect(values("ui")).toEqual([12,14,15]);
  expect(values("body")).toEqual([13,15,16]);
});
