import assert from "node:assert/strict";
import { test } from "node:test";
import { normalizeDisplayNamePreference } from "../electron/display-name-preference.ts";

test("preserves trimmed saved text and explicit empty names", () => {
  for (const [value, expected] of [["  Silver  ", "Silver"], ["", ""], [" \r\t ", ""], ["  示例🙂  ", "示例🙂"], ["001", "001"], ["false", "false"]]) {
    assert.equal(normalizeDisplayNamePreference(value), expected);
  }
});

test("keeps the existing 32 UTF-16 code-unit limit without changing Unicode truncation", () => {
  for (const value of ["x".repeat(40), "🙂".repeat(19), "x".repeat(31) + "🙂", "  字".repeat(30)]) {
    assert.equal(normalizeDisplayNamePreference(value), value.trim().slice(0, 32));
  }
});

test("uses the empty fallback for absent and malformed saved names without coercion", () => {
  for (const value of [undefined, null, 0, 11, true, false, ["sample"], {}, JSON.parse('{"toString":null}')]) {
    assert.equal(normalizeDisplayNamePreference(value), "");
  }
});

test("does not touch an arbitrary conversion callback", () => {
  let called = false;
  const invalid = { toString() { called = true; throw new Error("must not call"); } };
  assert.equal(normalizeDisplayNamePreference(invalid), "");
  assert.equal(called, false);
});
