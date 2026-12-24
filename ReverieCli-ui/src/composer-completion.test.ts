import { describe, expect, it } from "vitest";
import { composerToken, slashOptions } from "./composer-completion";
import type { CommandRecord, SkillRecord } from "./types";

const command: CommandRecord = { id: "compact", command: "/compact", section: "Session", summary: "Compact context", overview: "", detail: "", aliases: ["/compress"] };
const skill: SkillRecord = { key: "apple-design", name: "apple-design", description: "Typography and fluid interfaces", summary: "", path: "", scope: "Built-in", root: "builtin", plugin_id: "", pinned: false, shadowed: false, allow_implicit_invocation: true };

describe("composer token boundaries", () => {
  it("completes live WStyle IDs after multiple choices without replacing the existing order", () => {
    const cards=[{...command,id:"wstyle:a",command:"/wstyle use a",summary:"细腻文笔"},{...command,id:"wstyle:b",command:"/wstyle use b",summary:"叙事"}];
    const text="/wstyle use a b";
    const token=composerToken(text,text.length)!;
    expect(token).toEqual({kind:"wstyle",query:"b",start:14,end:15,selected:["a"]});
    expect(slashOptions(token,cards,[],false,k=>k).map(item=>item.value)).toEqual(["b "]);
    const empty=composerToken("/wstyle use a ",14)!;
    expect(slashOptions(empty,cards,[],false,k=>k).map(item=>item.value)).toEqual(["b "]);
  });
  it.each([
    "/wstyle use --n|",
    "/wstyle use --novel |",
    "/wstyle use --novel dra|ft a",
    "/wstyle use a --novel \"dra|ft two\"",
    "/wstyle use a --global --novel d |b",
    "/wstyle use a |b --novel",
    "/wstyle use a |b --unknown q",
    "/wstyle use a |b --novel d --novel e",
    "/wstyle use --novel '' |b",
    "/wstyle use --novel '.' |b",
    "/wstyle use a |b\nnot a WStyle command",
  ])("does not offer WStyle cards in a scope value or ambiguous option sequence: %s", marked => {
    expect(composerToken(marked.replace("|", ""), marked.indexOf("|"))).toBeNull();
  });
  it.each([
    ["/wstyle use a be|ta c --novel \"draft two\"", "/wstyle use a better c --novel \"draft two\"", ["a", "c"]],
    ["/wstyle use --novel \"draft two\" a be|ta", "/wstyle use --novel \"draft two\" a better ", ["a"]],
    ["/wstyle use --global a |beta c --global", "/wstyle use --global a better c --global", ["a", "c"]],
    ["/wstyle use a | c d --global", "/wstyle use a better c d --global", ["a", "c", "d"]],
  ] as const)("replaces the complete WStyle use token without changing card order or scope: %s", (marked, expected, selected) => {
    const text = marked.replace("|", "");
    const token = composerToken(text, marked.indexOf("|"))!;
    expect(token).toMatchObject({ kind: "wstyle", selected });
    expect(text.slice(0, token.start) + "better " + text.slice(token.end)).toBe(expected);
  });
  it("excludes selected cards on both sides of the caret but not the novel's ID", () => {
    const cards = ["alpha", "beta", "gamma", "delta"].map(id => ({
      ...command, id: "wstyle:" + id, command: "/wstyle use " + id, summary: id,
    }));
    const marked = "/wstyle use \"alpha\" | gamma --novel beta";
    const token = composerToken(marked.replace("|", ""), marked.indexOf("|"))!;
    expect(token.selected).toEqual(["alpha", "gamma"]);
    expect(slashOptions(token, cards, [], false, k => k).map(item => item.value)).toEqual(["beta ", "delta "]);
  });
  it.each(["show", "add", "remove"])("stops single-card WStyle %s suggestions after one ID", action => {
    const begin = "/wstyle " + action + " ";
    const cards = [{ ...command, id: "wstyle:b", command: "/wstyle use b", summary: "Second style" }];
    const first = composerToken(begin + "b", begin.length + 1)!;
    expect(slashOptions(first, cards, [], false, key => key).map(item => item.value)).toEqual(["b "]);
    const done = begin + "a ";
    expect(composerToken(done, done.length)).toBe(null);
    expect(composerToken(done + "b", done.length + 1)).toBe(null);
  });
  it("distinguishes a single-card WStyle scope option value from a card ID", () => {
    const awaitingNovel = "/wstyle add --novel draft";
    expect(composerToken(awaitingNovel, awaitingNovel.length)).toBe(null);
    const partialOption = "/wstyle add --n";
    expect(composerToken(partialOption, partialOption.length)).toBe(null);
    for (const text of ["/wstyle add --novel draft b", "/wstyle remove --global b"]) {
      expect(composerToken(text, text.length)).toMatchObject({kind:"wstyle", query:"b", selected: []});
    }
    const finished = "/wstyle add --novel draft b ";
    expect(composerToken(finished, finished.length)).toBe(null);
  });
  it.each([
    ["/wstyle add |a --global", "/wstyle add b --global"],
    ["/wstyle remove al|pha --novel draft", "/wstyle remove b --novel draft"],
    ["/wstyle show |alpha", "/wstyle show b "],
    ["/wstyle add --novel \"draft two\" a|lpha", "/wstyle add --novel \"draft two\" b "],
    ["/wstyle add --global a|lpha --global", "/wstyle add --global b --global"],
    ["/wstyle add a|lpha --novel -draft", "/wstyle add b --novel -draft"],
    ["/wstyle add --novel -draft a|lpha", "/wstyle add --novel -draft b "],
    ["/wstyle add a|lpha --novel \"draft two\"", "/wstyle add b --novel \"draft two\""],
  ])("replaces only the single WStyle card token from %s", (marked, expected) => {
    const caret = marked.indexOf("|");
    const text = marked.replace("|", "");
    const token = composerToken(text, caret)!;
    expect(token.kind).toBe("wstyle");
    expect(text.slice(0, token.start) + "b " + text.slice(token.end)).toBe(expected);
  });
  it.each([
    "/wstyle add | a --global",
    "/wstyle add |--global",
    "/wstyle add a|lpha unrelated",
    "/wstyle add |a\nunrelated",
    "/wstyle add |a --novel",
    "/wstyle add --global a|lpha --novel \"draft two\"",
    "/wstyle add --novel --global |alpha",
    "/wstyle add |alpha --novel \"--global\"",
    "/wstyle add --novel draft |alpha --novel other",
    "/wstyle add |alpha --novel '.'",
    "/wstyle add --novel '' |alpha",
  ])("does not suggest a card into an ambiguous WStyle suffix at %s", marked => {
    expect(composerToken(marked.replace("|", ""), marked.indexOf("|"))).toBe(null);
  });
  it("finds the token at the caret without consuming the rest of a draft", () => {
    expect(composerToken("Compare @read and explain", 13)).toEqual({ kind: "mention", query: "read", start: 8, end: 13 });
    expect(composerToken("Compare @read and explain", 24)).toBeNull();
    expect(composerToken("dev@example.com", 15)).toBeNull();
    expect(composerToken("https://example.com/", 20)).toBeNull();
    expect(composerToken("\n/skill apple", 13)?.kind).toBe("skill");
    expect(composerToken("/skill pin $apple", 17)?.query).toBe("apple");
    expect(composerToken("/compact keep code", 18)).toBeNull();
    expect(composerToken("请读 @中文", 6)?.query).toBe("中文");
  });
  it("offers commands, aliases and directly searchable required skills", () => {
    expect(slashOptions(composerToken("/", 1)!, [command], [skill], false, k => k).map(v => v.id)).toEqual(["skills", "command:compact"]);
    expect(slashOptions(composerToken("/compress", 9)!, [command], [], false, k => k)[0].label).toBe("/compact");
    expect(slashOptions(composerToken("/apple", 6)!, [command], [skill], false, k => k)[0].value).toBe("apple-design");
  });
  it("marks full and already pinned skills, excludes shadowed definitions, and handles empty catalogs", () => {
    const token = composerToken("/skill ", 7)!;
    expect(slashOptions(token, [], [], false, k => k)).toEqual([]);
    expect(slashOptions(token, [], [{ ...skill, shadowed: true }], false, k => k)).toEqual([]);
    expect(slashOptions(token, [], [{ ...skill, pinned: true }], false, k => k)[0].disabled).toBe(true);
    expect(slashOptions(token, [], [skill], true, k => k)[0].badge).toBe("固定数量已满");
  });
});
