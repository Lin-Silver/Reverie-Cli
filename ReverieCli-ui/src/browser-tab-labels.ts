type TabLabel = { title: string; url: string };

// These strings are already-returned display summaries, not navigation inputs.
// Show disruptive formatting controls visibly while preserving real RTL scripts,
// normal whitespace normalization, and emoji joiners.
function visibleTabText(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/gu, "\uFFFD");
}

export function browserTabLabels(tabs: readonly TabLabel[], untitled: string): string[] {
  // The fallback URL is already the host's display summary, not a navigation input.
  const names = tabs.map(tab => visibleTabText(tab.title.replace(/\s+/gu, " ").trim()) || visibleTabText(tab.url.trim()) || untitled);
  const used = new Set(names);
  const count = new Map<string, number>();
  const ranks = new Map<string, number>();
  for (const name of names) count.set(name, (count.get(name) ?? 0) + 1);
  return names.map(name => {
    if (count.get(name) === 1) return name;
    let rank = ranks.get(name) ?? 1;
    let distinct = name + " · " + rank;
    while (used.has(distinct)) distinct = name + " · " + ++rank;
    used.add(distinct);
    ranks.set(name, rank + 1);
    return distinct;
  });
}
