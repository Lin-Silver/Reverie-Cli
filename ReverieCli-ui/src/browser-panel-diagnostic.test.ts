import { it } from "vitest";
import assert from "node:assert/strict";
import { formatBrowserActionFailure } from "./browser-panel-diagnostic";

it("does not hide an existing action rejection when its host detail is blank", () => {
  for (const operation of ["back", "forward", "close"]) {
    for (const message of ["", " \t\n "]) {
      assert.equal(formatBrowserActionFailure({ operation, message }, "Failed", "Reload"), "Failed");
    }
  }
});

it("keeps reload failure explicit without appending a blank detail suffix", () => {
  assert.equal(formatBrowserActionFailure({ operation: "reload", message: "" }, "Failed", "Reload"), "Reload · Failed");
  assert.equal(formatBrowserActionFailure({ operation: "reload", message: " \t\n" }, "Failed", "Reload"), "Reload · Failed");
});

it("keeps all nonblank host errors verbatim and does not report an absent rejection", () => {
  const detail = "  原始错误: timeout\nline 2  ";
  for (const operation of ["back", "forward", "close"]) {
    assert.equal(formatBrowserActionFailure({ operation, message: detail }, "Failed", "Reload"), detail);
  }
  assert.equal(formatBrowserActionFailure({ operation: "reload", message: detail }, "Failed", "Reload"), "Reload · Failed: " + detail);
  assert.equal(formatBrowserActionFailure(undefined, "Failed", "Reload"), "");
});
