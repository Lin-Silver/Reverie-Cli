/** Format only an already reported byte count. An absent or invalid count is unknown. */
export function formatAttachmentSize(value: unknown): string | null {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) return null;
  if (value < 1024) return `${value} B`;
  if (value >= 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(value / 1024))} KB`;
}

/** Composer placeholders use zero before a file has ever been measured. */
export function formatComposerAttachmentSize(item: { size: unknown; status?: unknown; version?: unknown; error?: unknown }): string | null {
  const { size } = item;
  if (size === 0 && (item.status !== "ready" || (item.error != null && item.error !== "") || typeof item.version !== "string" || !item.version.trim())) return null;
  // Keep the composer's established precision for larger values.
  if (typeof size === "number" && Number.isSafeInteger(size) && size >= 1024) return `${(size / 1024).toFixed(1)} KiB`;
  return formatAttachmentSize(size);
}
