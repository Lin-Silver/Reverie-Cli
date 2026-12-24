// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { applyUiPreferences, DEFAULT_UI_PREFERENCES, normalizeUiPreferences } from "./preferences";
import { DEFAULT_UI_PREFERENCES as STORED_DEFAULTS, normalizeUiPreferences as normalizeStored } from "../electron/preferences";

afterEach(() => {
  document.documentElement.removeAttribute("style");
  document.documentElement.className = "";
});

const numerical = (value: unknown) => ({
  backgroundOpacity: value, backgroundBlur: value, backgroundDim: value,
  sidebarWidth: value, inspectorWidth: value,
});
const defaults = {
  backgroundOpacity: DEFAULT_UI_PREFERENCES.backgroundOpacity,
  backgroundBlur: DEFAULT_UI_PREFERENCES.backgroundBlur,
  backgroundDim: DEFAULT_UI_PREFERENCES.backgroundDim,
  sidebarWidth: DEFAULT_UI_PREFERENCES.sidebarWidth,
  inspectorWidth: DEFAULT_UI_PREFERENCES.inspectorWidth,
};

describe("ordinary appearance numeric preferences", () => {
  it.each([
    ["null", null], ["empty", ""], ["whitespace", " \t "], ["false", false], ["true", true],
    ["array", []], ["numeric array", [0]], ["object", {}], ["invalid text", "not a number"],
  ])("treats %s as no valid appearance value instead of a zero/minimum", (_, invalid) => {
    const draft = { backgroundPreset:"moss-library", ...numerical(invalid) };
    const renderer = normalizeUiPreferences(draft);
    const stored = normalizeStored({ ...draft, liquidGlassAppearance: numerical(invalid) });
    expect(renderer).toMatchObject(defaults);
    expect(stored).toMatchObject(defaults);
    expect(stored.liquidGlassAppearance).toMatchObject({
      backgroundOpacity: STORED_DEFAULTS.liquidGlassAppearance.backgroundOpacity,
      backgroundBlur: STORED_DEFAULTS.liquidGlassAppearance.backgroundBlur,
      backgroundDim: STORED_DEFAULTS.liquidGlassAppearance.backgroundDim,
    });
    applyUiPreferences(renderer);
    // Synthetic document only: the missing field must not hide its selected background.
    expect(document.documentElement.style.getPropertyValue("--background-opacity")).toBe("0.9");
    expect(document.documentElement.style.getPropertyValue("--background-blur")).toBe("0px");
    expect(document.documentElement.style.getPropertyValue("--background-dim")).toBe("0.12");
    expect(document.documentElement.classList.contains("has-workspace-background")).toBe(true);
  });

  it.each([0, "0"])("preserves intentional transparent/zero appearance values and existing width bounds: %s", value => {
    const draft = numerical(value);
    const renderer = normalizeUiPreferences(draft);
    const stored = normalizeStored({ ...draft, liquidGlassAppearance: draft });
    const expected = { backgroundOpacity: 0, backgroundBlur: 0, backgroundDim: 0, sidebarWidth: 208, inspectorWidth: 380 };
    expect(renderer).toMatchObject(expected);
    expect(stored).toMatchObject(expected);
    expect(stored.liquidGlassAppearance).toMatchObject({ backgroundOpacity: 0, backgroundBlur: 0, backgroundDim: 0 });
    applyUiPreferences(renderer);
    expect(document.documentElement.style.getPropertyValue("--background-opacity")).toBe("0");
  });

  it("keeps legitimate old numeric strings, finite range clamping and independent Glass appearance data", () => {
    const draft = { backgroundOpacity:" 0.35 ", backgroundBlur:"8.5", backgroundDim:"1", sidebarWidth:"340.4", inspectorWidth:"9000", accent:"blue", fontSize:"large" };
    const renderer = normalizeUiPreferences(draft);
    const stored = normalizeStored({
      ...draft, uiVariant:"liquid-glass",
      liquidGlassAppearance:{ backgroundOpacity:null, backgroundBlur:"-1", backgroundDim:"0.25", accent:"rose" },
    });
    for (const result of [renderer,stored]) expect(result).toMatchObject({
      backgroundOpacity:0.35, backgroundBlur:8.5, backgroundDim:0.8, sidebarWidth:340, inspectorWidth:1100, accent:"blue", fontSize:"large",
    });
    expect(stored.liquidGlassAppearance).toMatchObject({ backgroundOpacity:1, backgroundBlur:0, backgroundDim:0.25, accent:"rose" });
    expect(normalizeStored({liquidGlassAppearance:{backgroundOpacity:"0"}}).liquidGlassAppearance.backgroundOpacity).toBe(0);
  });
});
