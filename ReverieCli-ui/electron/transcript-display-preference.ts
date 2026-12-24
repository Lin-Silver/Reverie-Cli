/** Only for ordinary saved transcript presentation; never use this for capabilities or permissions. */
export function transcriptDisplayFlag(value: unknown, fallback: boolean): boolean {
  if (typeof value === "boolean") return value;
  const flag = typeof value === "string" ? value.trim().toLowerCase() : value;
  if (flag === "true" || flag === "1" || flag === 1) return true;
  if (flag === "false" || flag === "0" || flag === 0) return false;
  return fallback;
}
