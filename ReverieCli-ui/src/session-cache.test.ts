import { describe, expect, it } from "vitest";

import { SESSION_CACHE_LIMIT, SessionCache } from "./session-cache";
import type { SessionState } from "./types";

function session(id: string, name = id): SessionState {
  return {
    id,
    name,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    messages: [{ role: "user", content: name }],
  } as unknown as SessionState;
}

describe("session cache", () => {
  it("returns a stored transcript by id and nothing for an unknown one", () => {
    const cache = new SessionCache();
    const stored = session("a");
    cache.set(stored);

    expect(cache.get("a")).toBe(stored);
    expect(cache.get("b")).toBeUndefined();
  });

  it("ignores sessions without an id instead of caching an empty key", () => {
    const cache = new SessionCache();
    cache.set(null);
    cache.set(undefined);
    cache.set({ ...session(""), id: "" });

    expect(cache.size).toBe(0);
    expect(cache.get("")).toBeUndefined();
  });

  it("keeps the newest write for a session", () => {
    const cache = new SessionCache();
    cache.set(session("a", "first"));
    const second = session("a", "second");
    cache.set(second);

    expect(cache.size).toBe(1);
    expect(cache.get("a")).toBe(second);
  });

  it("evicts the least recently used entry once full", () => {
    const cache = new SessionCache(3);
    cache.set(session("a"));
    cache.set(session("b"));
    cache.set(session("c"));
    cache.set(session("d"));

    expect(cache.size).toBe(3);
    expect(cache.get("a")).toBeUndefined();
    expect(cache.get("d")).toBeDefined();
  });

  it("treats a read as use, so the session being cycled back to survives", () => {
    const cache = new SessionCache(2);
    cache.set(session("a"));
    cache.set(session("b"));
    // `a` is now the oldest write, but the user just looked at it again.
    expect(cache.get("a")).toBeDefined();
    cache.set(session("c"));

    expect(cache.get("a")).toBeDefined();
    expect(cache.get("b")).toBeUndefined();
  });

  it("forgets a deleted session and can be emptied wholesale", () => {
    const cache = new SessionCache();
    cache.set(session("a"));
    cache.set(session("b"));
    cache.delete("a");

    expect(cache.get("a")).toBeUndefined();
    expect(cache.size).toBe(1);

    cache.clear();
    expect(cache.size).toBe(0);
    expect(cache.get("b")).toBeUndefined();
  });

  it("keeps two case-distinct POSIX project transcripts and eviction owners independent", () => {
    const cache = new SessionCache();
    const upper = session("shared-id", "Upper project");
    const lower = session("shared-id", "Lower project");
    cache.set(upper, "/work/Alpha");
    cache.set(lower, "/work/alpha");

    expect(cache.get("shared-id", "/work/Alpha")).toBe(upper);
    expect(cache.get("shared-id", "/work/alpha")).toBe(lower);
    expect(cache.get("shared-id", "/work/ALPHA")).toBeUndefined();
    expect(cache.size).toBe(2);
    expect(cache.get("shared-id")).toBeUndefined();

    // Removing one cached projection must never remove the other owner.
    cache.delete("shared-id", "/work/Alpha");
    expect(cache.get("shared-id", "/work/Alpha")).toBeUndefined();
    expect(cache.get("shared-id", "/work/alpha")).toBe(lower);
    expect(cache.size).toBe(1);
  });

  it("preserves case for opaque workspace metadata identifiers", () => {
    const cache = new SessionCache();
    const upper = { ...session("same", "First"), metadata: { workspace_id: "ScopeA" } };
    const lower = { ...session("same", "Second"), metadata: { workspace_id: "scopea" } };
    cache.set(upper);
    cache.set(lower);
    expect(cache.get("same", "ScopeA")).toBe(upper);
    expect(cache.get("same", "scopea")).toBe(lower);
    expect(cache.get("same")).toBeUndefined();
  });

  it("retains existing case-insensitive behavior for explicit Windows path spellings", () => {
    const cache = new SessionCache();
    const win = session("win", "Drive path");
    const unc = session("unc", "Network-path spelling"); // Strings only; no filesystem access.
    cache.set(win, "C:\\Work\\Alpha");
    cache.set(unc, "\\\\Server\\Share\\Alpha");
    expect(cache.get("win", "c:\\work\\alpha")).toBe(win);
    expect(cache.get("unc", "\\\\server\\share\\alpha")).toBe(unc);
    cache.delete("win", "c:\\WORK\\ALPHA");
    expect(cache.get("win", "C:\\Work\\Alpha")).toBeUndefined();
    expect(cache.get("unc", "\\\\Server\\Share\\Alpha")).toBe(unc);
  });

  it("holds enough transcripts for a realistic switching pattern by default", () => {
    const cache = new SessionCache();
    for (let index = 0; index < SESSION_CACHE_LIMIT; index += 1) cache.set(session(`s${index}`));

    expect(cache.size).toBe(SESSION_CACHE_LIMIT);
    expect(cache.get("s0")).toBeDefined();
  });
});
