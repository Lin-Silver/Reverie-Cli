/** Format an existing session-list timestamp without inferring missing dates or
 * changing the store's naive-local timestamp convention. */
export function formatSessionListTime(value: unknown, language: string, now = new Date()): string | null {
  if (typeof value !== 'string') return null;
  // Current Rust and preserved Python sessions use ISO local date-times.
  // An explicit offset is also accepted; Date retains the existing local-display conversion.
  const match = /^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})?$/.exec(value);
  if (!match) return null;
  const [,ys,ms,ds,hs,mins,ss] = match;
  const [year,month,day,hour,minute,second] = [ys,ms,ds,hs,mins,ss].map(Number);
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const monthDays = [31,leap ? 29 : 28,31,30,31,30,31,31,30,31,30,31];
  if (month < 1 || month > 12 || day < 1 || day > monthDays[month-1]
    || hour > 23 || minute > 59 || second > 59) return null;
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return null;
  if (date.toDateString() === now.toDateString()) {
    return date.toLocaleTimeString(language,{hour:'2-digit',minute:'2-digit'});
  }
  return date.toLocaleDateString(language,{
    ...(date.getFullYear() !== now.getFullYear() ? {year:'numeric'} : {}),
    month:'short',day:'numeric',
  });
}