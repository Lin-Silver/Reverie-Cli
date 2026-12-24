import assert from "node:assert/strict";
import { test } from "node:test";
import { sessionSearchSnippet } from "../src/session-search-snippet.ts";

const synthetic = "<synthetic> 示例";
for (const [name, row, expected] of [
  ["Python SQLite preview-only result", { preview: synthetic }, synthetic],
  ["Rust result with both aliases", { text: synthetic, preview: synthetic }, synthetic],
  ["older text-only result", { text: synthetic }, synthetic],
  ["prefer reported text when aliases differ", { text: "text", preview: "preview" }, "text"],
  ["an explicit empty text wins over preview", { text: "", preview: synthetic }, ""],
  ["preserve explicit text whitespace", { text: " \t\n ", preview: synthetic }, " \t\n "],
  ["preserve reported preview whitespace", { preview: " \t\n " }, " \t\n "],
  ["an explicit empty preview is present", { preview: "" }, ""],
  ["absent fields render nothing", {}, undefined],
  ["null text does not mask a valid preview", { text: null, preview: synthetic }, synthetic],
  ["a number does not mask valid preview", { text: 0, preview: synthetic }, synthetic],
  ["unknown values render nothing", { text: [synthetic], preview: { content: synthetic } }, undefined],
  ["never stringify untrusted non-string values", { text: { toString() { throw new Error("coercion"); } }, preview: false }, undefined],
]) {
  test(name, () => assert.equal(sessionSearchSnippet(row), expected));
}
