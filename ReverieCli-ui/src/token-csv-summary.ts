// Match the native token audit export, not an arbitrary spreadsheet or old schema.
// This reader counts complete logical records. It never stores field values.
const HEADER = "occurred_at,project_name,project_id,session_name,session_id,provider,model,model_display_name,calls,input_tokens,uncached_input_tokens,cached_input_tokens,output_tokens,reasoning_tokens,cache_creation_tokens,total_tokens,usage_source,input_source,output_source,total_source,currency,estimated_cost";
const MAX_ROWS = 20_000;
const CHUNK = 65_536;
export interface CsvDisplaySummary {
  rows: number | null;
  // Absence was not reported; null was reported but could not be verified.
  sampling?: { count: number; preview: number[] } | null;
}
async function nativeRows(text: string, current: () => boolean): Promise<number | null> {
  if (!text.startsWith(HEADER + "\r\n")) return null;
  let i = HEADER.length + 2, start = i, fields = 1, rows = 0;
  let state: "start" | "bare" | "quoted" | "endQuote" = "start";
  while (i < text.length) {
    const stop = Math.min(text.length, i + CHUNK);
    for (; i < stop; i++) {
      const c = text.charCodeAt(i);
      if (state === "quoted") {
        if (c === 34) state = "endQuote";
      } else if (c === 34) {
        if (state !== "start" && state !== "endQuote") return null;
        state = "quoted"; // doubled quote when immediately after an in-field quote
      } else if (c === 44) {
        if (++fields > 22) return null;
        state = "start";
      } else if (c === 13) {
        if (text.charCodeAt(i + 1) !== 10 || fields !== 22 || ++rows > MAX_ROWS) return null;
        start = ++i + 1;
        fields = 1;
        state = "start";
      } else {
        if (c === 10 || state === "endQuote") return null;
        state = "bare";
      }
    }
    // The file handoff happens first. Yield on longer texts so filtering/retrying
    // remains responsive, and stop inspecting an obsolete in-memory response.
    if (i < text.length) {
      await new Promise<void>(resolve => setTimeout(resolve, 0));
      if (!current()) return null;
    }
  }
  return start === text.length ? rows : null;
}
export async function summarizeTokenCsv(text: string, sampling: unknown, current: () => boolean): Promise<CsvDisplaySummary> {
  const rows = await nativeRows(text, current);
  if (sampling === undefined) return { rows };
  if (rows === null || !Array.isArray(sampling) || sampling.length > rows) return { rows, sampling: null };
  let previous = 0;
  for (const value of sampling) {
    if (!Number.isSafeInteger(value) || value <= previous || value > rows) return { rows, sampling: null };
    previous = value;
  }
  return { rows, sampling: { count: sampling.length, preview: sampling.slice(0, 12) } };
}
