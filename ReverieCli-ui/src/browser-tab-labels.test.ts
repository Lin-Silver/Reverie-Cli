import { it } from "vitest";
import assert from "node:assert/strict";
import { browserTabLabels } from "./browser-tab-labels";

it("makes disruptive title and fallback summary characters visible without mutating the receipt", () => {
  const tabs = [
    { title: "Report\u202Egpj.exe\u202C", url: "unchanged summary" },
    { title: " \t ", url: "fixture\u2066 label\u2069" },
    { title: "A\u0000B\u009FC", url: "unchanged" },
  ];
  const before = JSON.stringify(tabs);
  assert.deepEqual(browserTabLabels(tabs, "Untitled"), [
    "Report\uFFFDgpj.exe\uFFFD",
    "fixture\uFFFD label\uFFFD",
    "A\uFFFDB\uFFFDC",
  ]);
  assert.equal(JSON.stringify(tabs), before);
});

it("retains normal mixed script, emoji joiners, and prior whitespace and fallback behavior", () => {
  const title = "中文 العربية עברית 👩\u200D💻";
  assert.deepEqual(browserTabLabels([
    { title: " \t" + title + "\n ", url: "other" },
    { title: " ", url: "fixture summary" },
    { title: " ", url: " " },
  ], "Untitled"), [title, "fixture summary", "Untitled"]);
});

it("disambiguates labels after their display-only normalization", () => {
  assert.deepEqual(browserTabLabels([
    { title: "Report\u202E", url: "one" },
    { title: "Report\uFFFD", url: "two" },
    { title: "Report\uFFFD · 1", url: "three" },
  ], "Untitled"), ["Report\uFFFD · 2", "Report\uFFFD · 3", "Report\uFFFD · 1"]);
});
