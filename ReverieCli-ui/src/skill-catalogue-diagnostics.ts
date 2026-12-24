const MAX_SHOWN = 12;
const MAX_SCANNED = 64;
const SAFE_SCOPES = new Set(["Built-in", "User", "App", "Workspace", "Plugin"] as const);
type Scope = "Built-in" | "User" | "App" | "Workspace" | "Plugin";
const SAFE_REASONS = new Map([
  ["Skill root must be a directory.", "root"],
  ["Skill frontmatter must be a mapping.", "metadataShape"],
  ["Skill frontmatter is missing its closing --- delimiter.", "metadataEnd"],
  ["Skill file leaves its registered root.", "fileScope"],
  ["Skill package has no directory.", "packageDirectory"],
  ["Skill policy leaves its package.", "policyScope"],
  ["Builtin Skill ZIP differs from its registered content or members.", "archiveRegistration"],
  ["Skill ZIP contains no registered SKILL.md package.", "archiveEmpty"],
] as const);
type Reason = NonNullable<ReturnType<typeof SAFE_REASONS.get>> | "extensionCatalogue" | "unknown";
export type SkillCatalogueDiagnostic = { name: string | null; scope: Scope | null; reason: Reason };

function shortName(value: unknown): string | null {
  // Native reports a directory basename, not a path. Do not pass through a
  // malformed path-like label, control/bidi marks or a raw technical message.
  if (typeof value !== "string" || value.length > 512 || /[\\\/:\p{Cc}\p{Cf}]/u.test(value)) return null;
  const name = value.trim().replace(/\s+/gu, " ");
  if (!name || name === "." || name === "..") return null;
  const chars = Array.from(name);
  return chars.length > 64 ? chars.slice(0, 63).join("").trimEnd() + "…" : name;
}

/** Read-only projection: path, root and arbitrary native diagnostics are never rendered. */
export function skillCatalogueDiagnostics(value: unknown): { rows: SkillCatalogueDiagnostic[]; truncated: boolean } {
  const rows: SkillCatalogueDiagnostic[] = [];
  if (!Array.isArray(value)) return { rows, truncated: false };
  const max = Math.min(value.length, MAX_SCANNED);
  let index = 0;
  for (; index < max && rows.length < MAX_SHOWN; index++) {
    const input: unknown = value[index];
    if (!input || typeof input !== "object" || Array.isArray(input)) continue;
    const issue = input as Record<string, unknown>;
    const name = shortName(issue.name);
    const scope = typeof issue.scope === "string" && SAFE_SCOPES.has(issue.scope as Scope) ? issue.scope as Scope : null;
    const message = typeof issue.message === "string" && issue.message.length <= 256 ? issue.message.trim() : null;
    if (name === null && scope === null && (typeof issue.message !== "string" || !issue.message)) continue;
    // The core sends this specifically when plugin catalogue discovery failed
    // and ordinary local discovery is returned instead. Never display its root.
    const extensionCatalogue = name === "Extensions" && scope === "Plugin" && issue.root === ".reverie/extensions/installations";
    const known = message ? SAFE_REASONS.get(message as Parameters<typeof SAFE_REASONS.get>[0]) : undefined;
    rows.push({ name, scope, reason: extensionCatalogue ? "extensionCatalogue" : known ?? "unknown" });
  }
  return { rows, truncated: index < value.length };
}