const OWNED_READ_COMMANDS: ReadonlyMap<string, string> = new Map([
  ['computer_snapshot', 'snapshot'],
  ['computer_find', 'find'],
  ['computer_wait', 'wait'],
  ['computer_get', 'get'],
  ['computer_is', 'is'],
]);

function object(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown> : null;
}

function jsonObject(value: unknown): Record<string, unknown> | null {
  if (typeof value !== 'string' || value.length > 8192) return null;
  try { return object(JSON.parse(value)); } catch { return null; }
}

/** Read only the canonical saved failure envelope; do not interpret its data or upstream text. */
export function parseSavedWindowObservationRejection(toolName: unknown, content: unknown): string | null {
  const expected = typeof toolName === 'string' ? OWNED_READ_COMMANDS.get(toolName) : undefined;
  if (!expected) return null;
  const saved = jsonObject(content);
  if (!saved || saved.success !== false || saved.status !== 'error' || saved.output !== '') return null;
  const envelope = jsonObject(saved.error);
  if (!envelope || envelope.version !== '2.6' || envelope.ok !== false) return null;
  const error = object(envelope.error);
  const disposition = object(error?.disposition);
  if (disposition?.delivery !== 'not_delivered' || disposition.retry !== 'safe') return null;

  const acceptsWindowId = expected === 'snapshot' || expected === 'find' || expected === 'wait';
  const command = envelope.command;
  const code = error?.code;
  const isKnown = code === 'STALE_WINDOW'
    ? command === 'list-windows' || acceptsWindowId && command === expected
    : (code === 'STALE_REF' && !acceptsWindowId || code === 'UNKNOWN_WINDOW' && acceptsWindowId) && command === expected;
  if (!isKnown) return null;

  // Fixed display metadata only. Preserve the original stored content on its existing path.
  return JSON.stringify({ version: '2.6', command, ok: false, error: { code,
    disposition: { delivery: 'not_delivered', retry: 'safe' } } });
}
