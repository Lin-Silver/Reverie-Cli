import { it } from "vitest";
import assert from "node:assert/strict";
import { formatBrowserPlacementFailure } from "./browser-panel-diagnostic";

const labels = [
  "The browser view could not be shown. No error details were returned.",
  "浏览器视图显示失败；未返回错误详情。",
];

it("distinguishes an acknowledged display failure without detail from no failure", () => {
  for (const label of labels) {
    assert.equal(formatBrowserPlacementFailure(null, undefined, label), "");
    for (const detail of ["", " \t\n", "\u3000\u00a0"]) {
      assert.equal(formatBrowserPlacementFailure(detail, undefined, label), label);
      // Two blank details are not identical, meaningful host diagnostics.
      assert.equal(formatBrowserPlacementFailure(detail, detail, label), label);
    }
  }
});

it("keeps a nonblank host detail verbatim, deduplicating only an exact match", () => {
  const detail = "  window unavailable\nsecond line  ";
  assert.equal(formatBrowserPlacementFailure(detail, undefined, labels[0]), detail);
  assert.equal(formatBrowserPlacementFailure(detail, detail.trim(), labels[0]), detail);
  assert.equal(formatBrowserPlacementFailure(detail, detail, labels[0]), "");
  assert.equal(formatBrowserPlacementFailure(null, detail, labels[0]), "");
});
