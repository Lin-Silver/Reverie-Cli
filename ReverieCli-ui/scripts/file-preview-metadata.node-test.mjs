import assert from "node:assert/strict";
import { test } from "node:test";
import { formatFilePreviewMetadata } from "../src/file-preview-metadata.ts";

test("uses a user-facing preview kind in both supported languages", () => {
  for (const [kind, en, zh] of [
    ["text", "Text", "文本"],
    ["markdown", "Markdown", "Markdown"],
    ["image", "Image", "图片"],
    ["pdf", "PDF", "PDF"],
    ["html", "HTML", "HTML"],
    ["unsupported", "No preview", "无法预览"],
  ]) {
    assert.equal(formatFilePreviewMetadata({ kind, size: 12 }, "en-US"), en + " · 12 B");
    assert.equal(formatFilePreviewMetadata({ kind, size: 12 }, "zh-CN"), zh + " · 12 B");
  }
});

test("retains exact known byte counts, including true zero and large integers", () => {
  for (const value of [0, 1, 1023, 1024, 20971520, Number.MAX_SAFE_INTEGER]) {
    assert.equal(formatFilePreviewMetadata({ kind: "pdf", size: value }, "en-US").split(" · ")[1], `${value} B`);
  }
});

test("does not turn absent or invalid sizes into byte measurements", () => {
  for (const size of [undefined, null, "0", false, -1, 1.5, Infinity, NaN, Number.MAX_SAFE_INTEGER+1]) {
    assert.equal(formatFilePreviewMetadata({ kind: "image", size }, "zh-CN"), "图片 · 大小未知");
  }
});

test("omits unrecognized kind tokens from presentation without hiding confirmed sizes", () => {
  for (const kind of [undefined, null, 4, "unknown-protocol-kind", "constructor", "__proto__"]) {
    assert.equal(formatFilePreviewMetadata({ kind, size: 17 }, "en-US"), "Unknown type · 17 B");
  }
});

test("keeps the unsupported preview state distinct from missing type information", () => {
  assert.equal(formatFilePreviewMetadata({ kind: "unsupported", size: undefined }, "en-US"), "No preview · Size unknown");
  assert.equal(formatFilePreviewMetadata({ kind: undefined, size: undefined }, "zh-CN"), "类型未知 · 大小未知");
});
