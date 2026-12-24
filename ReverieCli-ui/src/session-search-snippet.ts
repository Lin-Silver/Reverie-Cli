/** Select an already returned search snippet, not the full message body. */
export function sessionSearchSnippet(row: { readonly text?: unknown; readonly preview?: unknown }): string | undefined {
  const text = row.text;
  if (typeof text === "string") return text;
  const preview = row.preview;
  return typeof preview === "string" ? preview : undefined;
}
