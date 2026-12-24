import { describe, expect, it } from "vitest";
import { formatAttachmentSize } from "./attachment-size";

describe("passive attachment byte-count formatting", () => {
  it.each([0, 1, 7, 511, 512, 1023])("preserves an exact sub-KiB response (%i bytes)", size => {
    expect(formatAttachmentSize(size)).toBe(size + " B");
  });
  it.each([[1024, "1 KB"], [1536, "2 KB"], [1048576, "1.0 MB"], [1572864, "1.5 MB"]])("keeps the established larger-size display (%i)", (size, label) => {
    expect(formatAttachmentSize(size as number)).toBe(label);
  });
  it.each([-1, 0.5, NaN, Infinity, Number.MAX_SAFE_INTEGER + 1, null, undefined, "42"])("does not invent a byte count for invalid size %s", size => {
    expect(formatAttachmentSize(size)).toBeNull();
  });
});