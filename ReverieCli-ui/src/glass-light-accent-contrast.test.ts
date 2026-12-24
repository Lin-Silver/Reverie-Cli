import { readFileSync } from "node:fs";
import { parse, type ChildNode, type Declaration, type Rule } from "postcss";
import { describe, expect, it } from "vitest";

const load = (name: string) => parse(readFileSync(new URL(name, import.meta.url), "utf8"));
const base = load("./styles.css");
const desktop = load("./desktop.css");
const glass = load("./liquid-glass.css");
const classic = load("./classic-light.css");
const rule = (nodes: ChildNode[] | undefined, selector: string) =>
  nodes?.find((node): node is Rule => node.type === "rule" && node.selector === selector);
const prop = (target: Rule | undefined, name: string) =>
  target?.nodes.filter((node): node is Declaration => node.type === "decl" && node.prop === name).at(-1)?.value;
const glassRoot = rule(glass.nodes, ':root[data-ui="liquid-glass"][data-theme]');
const light = rule(glassRoot?.nodes, '&[data-theme="light"]');

type Color = { rgb: [number, number, number]; alpha: number };
function color(value: string | undefined): Color {
  const hex = value?.match(/^#([\da-f]{6})([\da-f]{2})?$/i);
  if (hex) return { rgb: [0, 2, 4].map(index => parseInt(hex[1].slice(index, index + 2), 16)) as Color["rgb"], alpha: hex[2] ? parseInt(hex[2], 16) / 255 : 1 };
  const rgba = value?.match(/^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([\d.]+)\s*\)$/);
  if (rgba) return { rgb: [Number(rgba[1]), Number(rgba[2]), Number(rgba[3])], alpha: Number(rgba[4]) };
  throw new Error("Unsupported color token " + value);
}
function luminance(rgb: Color["rgb"]): number {
  const linear = rgb.map(channel => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
}
function contrast(a: Color["rgb"], b: Color["rgb"]): number {
  const l = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (l[0] + 0.05) / (l[1] + 0.05);
}
function over(foreground: Color, background: Color["rgb"]): Color["rgb"] {
  return foreground.rgb.map((channel, index) => channel * foreground.alpha + background[index] * (1 - foreground.alpha)) as Color["rgb"];
}

describe("Liquid Glass light ordinary accent text contrast on declared default surfaces", () => {
  it.each(["violet", "blue", "teal", "rose", "amber"])("keeps %s readable on base and tinted surfaces and primary-label background", accent => {
    const scoped = rule(light?.nodes, '&[data-accent="' + accent + '"]');
    const genericDark = rule(base.nodes, ':root[data-accent="' + accent + '"]');
    const genericLight = rule(base.nodes, ':root[data-theme="light"][data-accent="' + accent + '"]');
    const fg = color(prop(scoped, "--accent") ?? prop(genericLight, "--accent"));
    const background = color(prop(light, "--bg"));
    const tint = color(prop(scoped, "--accent-bg") ?? prop(genericDark, "--accent-bg"));
    expect(background.alpha).toBe(1);
    expect(fg.alpha).toBe(1);
    // Base opaque token and its declared accent overlay. Custom wallpapers
    // and actual translucent compositing require a real Electron screenshot.
    expect(contrast(fg.rgb, background.rgb)).toBeGreaterThanOrEqual(4.5);
    expect(contrast(fg.rgb, over(tint, background.rgb))).toBeGreaterThanOrEqual(4.5);
    const primary = prop(scoped, "--button-primary") ?? prop(rule(desktop.nodes, ':root[data-theme="light"]'), "--button-primary");
    const primaryBg = primary === "var(--accent)" ? fg : color(primary);
    const primaryText = color(prop(light, "--button-primary-text"));
    expect(contrast(primaryBg.rgb, primaryText.rgb)).toBeGreaterThanOrEqual(4.5);
  });

  it("validates the actual ordinary text selector and preserves Classic and dark accent variants", () => {
    expect(prop(rule(base.nodes, ".message.assistant .message-label"), "color")).toBe("var(--accent)");
    expect(prop(rule(desktop.nodes, ".about-repository"), "color")).toBe("var(--accent)");
    const classicLight = rule(classic.nodes, ':root[data-ui="classic"][data-theme="light"]');
    for (const [accent, classicColor, darkColor] of [
      ["blue", "#2866ac", "#82b8ff"],
      ["teal", "#197064", "#6bd7c8"],
      ["rose", "#a73d61", "#f0a0b7"],
      ["amber", "#80551a", "#e8bd74"],
    ]) {
      expect(prop(rule(classicLight?.nodes, '&[data-accent="' + accent + '"]'), "--accent")).toBe(classicColor);
      expect(prop(rule(base.nodes, ':root[data-accent="' + accent + '"]'), "--accent")).toBe(darkColor);
      expect(prop(rule(glassRoot?.nodes, '&[data-accent="' + accent + '"]'), "--accent")).toBeUndefined();
    }
    expect(prop(rule(glassRoot?.nodes, '&[data-accent="violet"]'), "--accent")).toBe("#efbae7");
  });
});
