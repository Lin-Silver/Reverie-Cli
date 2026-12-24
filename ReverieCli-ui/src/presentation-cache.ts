import { useEffect, useRef } from "react";
import type { SIDEBAR_COLLAPSED_STORAGE_KEY } from "./layout";
import type { THEME_STORAGE_KEY } from "./theme";

type DisplayKey = typeof THEME_STORAGE_KEY | typeof SIDEBAR_COLLAPSED_STORAGE_KEY;

/** UI hints only: never use this fallback for durable application data. */
export function readPresentationCache(key: DisplayKey): string | null {
  try {
    // The getter itself can fail, even before getItem() is called.
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** A cache failure must not undo a visible choice or claim a durable save. */
export function usePresentationCacheMirror(key: DisplayKey, value: string): void {
  const previous = useRef({ key, value });
  useEffect(() => {
    const old = previous.current;
    previous.current = { key, value };
    // Don't write on mount/StrictMode replay. The initial value may only be a
    // fallback for an inaccessible cache, not an intended change.
    if (old.key !== key || old.value === value) return;
    try {
      window.localStorage.setItem(key, value);
    } catch {
      // The in-memory state and the independent native theme writer still work.
    }
  }, [key, value]);
}
