/** A local display name is optional text, not a stringified preference value. */
export function normalizeDisplayNamePreference(value: unknown): string {
  return typeof value === "string" ? value.trim().slice(0, 32) : "";
}
