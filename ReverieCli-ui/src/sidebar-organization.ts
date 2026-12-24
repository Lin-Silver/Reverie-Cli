import { useState } from "react";
import { ownerKey } from "./execution-state";

interface Organization { projects: string[]; sessions: string[]; order: Record<string, string[]> }

function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : {};
}

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];
}

function normalizeOrganization(value: unknown): Organization {
  const source = asRecord(value);
  return {
    ...source,
    projects: strings(source.projects),
    sessions: strings(source.sessions),
    order: Object.fromEntries(Object.entries(asRecord(source.order))
      .filter(([, entries]) => Array.isArray(entries))
      .map(([key, entries]) => [key, strings(entries)])),
  };
}

export function useSidebarOrganization() {
  const [value, setValue] = useState<Organization>(() => {
    try { return normalizeOrganization(JSON.parse(localStorage.getItem("reverie.sidebar.v1") ?? "{}")); }
    catch { return { projects: [], sessions: [], order: {} }; }
  });
  const [error, setError] = useState("");
  function save(next: Organization) {
    try { localStorage.setItem("reverie.sidebar.v1", JSON.stringify(next)); setValue(next); setError(""); }
    catch (reason) { setError(String(reason)); }
  }
  return {
    value, error,
    pinProject(root: string) { save({ ...value, projects: value.projects.includes(root) ? value.projects.filter(item => item !== root) : [...value.projects, root] }); },
    pinSession(root: string, id: string) { const key = ownerKey(root, id); save({ ...value, sessions: value.sessions.includes(key) ? value.sessions.filter(item => item !== key) : [...value.sessions, key] }); },
  };
}
