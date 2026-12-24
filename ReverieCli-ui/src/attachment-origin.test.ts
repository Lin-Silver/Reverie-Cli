import { describe, expect, it } from "vitest";
import { attachmentOriginHint, attachmentOriginLabel } from "./attachment-origin";
import { translate } from "./i18n";

describe("passive attachment origin descriptions", () => {
  const en = (key: string) => translate("en-US", key);
  it("does not infer copy or a retained import version when the import failed before reporting kind", () => {
    const item = { status: "failed", error: "synthetic import error", version: "some revision" };
    expect(en(attachmentOriginLabel(item))).toBe("Attachment type not confirmed");
    expect(en(attachmentOriginHint(item))).toBe("Attachment type not confirmed");
  });
  it.each(["pending", "failed", "cancelled", undefined])("does not promote a requested copy to a reported ready copy (%s)", status => {
    const item = { kind: "copy", status, version: "v1" };
    expect(en(attachmentOriginLabel(item))).toBe("Copy not confirmed");
    expect(en(attachmentOriginHint(item))).toBe("Imported version not confirmed");
  });
  it("separates reported kind from reported version and preview errors", () => {
    const ready = { kind: "copy", status: "ready", version: "opaque-v1" };
    expect(en(attachmentOriginLabel(ready))).toBe("Attachment copy");
    expect(en(attachmentOriginHint(ready))).toBe("Imported version recorded");
    expect(en(attachmentOriginHint({ ...ready, version: "  " }))).toBe("Imported version not confirmed");
    expect(en(attachmentOriginHint(ready, true))).toBe("Imported version not confirmed");
    expect(en(attachmentOriginLabel({ ...ready, error: "inconsistent" }))).toBe("Copy not confirmed");
  });
  it("retains declared reference semantics without promising a successful read for a failed record", () => {
    expect(en(attachmentOriginHint({ kind: "reference", status: "ready" }))).toBe("Reads the current file when sent");
    expect(en(attachmentOriginHint({ kind: "reference", status: "failed" }))).toBe("Workspace reference");
  });
});
