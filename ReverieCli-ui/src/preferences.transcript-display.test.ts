import { describe, expect, it } from "vitest";
import { normalizeUiPreferences as renderer, DEFAULT_UI_PREFERENCES as defaults } from "./preferences";
import { normalizeUiPreferences as desktop, mergeUiPreferences as merge } from "../electron/preferences";

const keys = ["showReasoning", "expandReasoning", "showToolCalls", "showToolResults", "expandToolResults", "showLiveActivity"] as const;
const all = (value: unknown) => Object.fromEntries(keys.map(key => [key, value]));
const selected = (o: Record<typeof keys[number], boolean>) => Object.fromEntries(keys.map(key => [key, o[key]]));

describe("saved transcript display switches", () => {
  for (const [kind,normalize] of [["desktop",desktop],["renderer",renderer]] as const) {
    it.each([[true,true],[false,false],["false",false],["  FaLsE  ",false],["TRUE",true],[0,false],[1,true],["0",false],["1",true]])(
      kind + " decodes a saved %j flag as %j", (input, expected) => {
        expect(selected(normalize(all(input)))).toEqual(all(expected));
      });
    it.each([[null],[undefined],["unreadable"],[[]],[{}],[-1],[2],[""]])(
      kind + " uses the field-specific factory choice for unrecognized %j", (input) => {
        expect(selected(normalize(all(input)))).toEqual(selected(defaults));
      });
  }
  it("keeps mixed explicit choices through an unrelated desktop preference save and renderer read", () => {
    const raw = {showReasoning:"false",expandReasoning:"TRUE",showToolCalls:false,
      showToolResults:"0",expandToolResults:"1",showLiveActivity:0};
    const expected = {showReasoning:false,expandReasoning:true,showToolCalls:false,
      showToolResults:false,expandToolResults:true,showLiveActivity:false};
    const initial = desktop(raw);
    const saved = merge(initial, {accent:"blue"});
    expect(selected(initial)).toEqual(expected);
    expect(selected(saved)).toEqual(expected);
    expect(selected(renderer(saved))).toEqual(expected);
    expect(raw.showReasoning).toBe("false");
    expect(saved.accent).toBe("blue");
  });
});
