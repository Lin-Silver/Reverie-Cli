const FOCUSABLE = [
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "a[href]",
  "summary",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

export function focusableElements<T extends HTMLElement = HTMLElement>(root: HTMLElement, selector = FOCUSABLE): T[] {
  return Array.from(root.querySelectorAll<T>(selector)).filter(element => {
    if (element.tabIndex < 0 || element.matches(":disabled, [aria-disabled='true']") || element.closest("[hidden], [inert], [aria-hidden='true']")) return false;
    if (["hidden", "collapse"].includes(getComputedStyle(element).visibility)) return false;
    for (let parent: HTMLElement | null = element; parent; parent = parent.parentElement) {
      if (getComputedStyle(parent).display === "none") return false;
      if (parent instanceof HTMLDetailsElement && !parent.open && !parent.querySelector(':scope > summary')?.contains(element)) return false;
      if (parent === root) break;
    }
    return true;
  });
}
