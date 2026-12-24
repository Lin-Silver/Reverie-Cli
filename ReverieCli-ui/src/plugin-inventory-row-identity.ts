// Native inventory identity is distinct from the package's public display name.
// Keep the full returned digest (even if two share a long prefix). Do not
// promote arbitrary legacy identifiers such as paths into the list of names.
export function pluginInventoryRowIdentities<T extends { name: string; id: string }>(
  records: readonly T[],
): ReadonlyMap<T, string | number> {
  const names = records.map(record =>
    typeof record.name === "string" ? record.name.normalize("NFC").trim().replace(/\s+/gu, " ") : "",
  );
  const counts = new Map<string, number>();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  const result = new Map<T, string | number>();
  records.forEach((record, index) => {
    const name = names[index];
    if (name && counts.get(name) === 1) return;
    const id = record.id;
    result.set(record, typeof id === "string" && id.length === 64 && !/[^0-9a-f]/u.test(id) ? id : index + 1);
  });
  return result;
}
