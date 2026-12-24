import { useLayoutEffect, useRef, type RefObject } from "react";

/** Reflow once, then move the canvas without stretching text or animating tracks. */
export function usePaneMotion(shell: RefObject<HTMLDivElement | null>, collapsed: boolean, ready: boolean, variant: string, resizing: boolean) {
  const previous = useRef<{ main: HTMLElement; left: number; collapsed: boolean; variant: string } | null>(null);
  const motion = useRef<Animation | null>(null);
  const observed = useRef<{ main: HTMLElement; observer?: ResizeObserver } | null>(null);

  useLayoutEffect(() => {
    const root = document.documentElement;
    const pointer = () => { root.dataset.motionInput = "pointer"; };
    const stopMotion = () => { motion.current?.cancel(); motion.current = null; };
    const keyboard = () => { root.dataset.motionInput = "keyboard"; stopMotion(); };
    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const preferenceChange = (event: MediaQueryListEvent) => { if (event.matches) stopMotion(); };
    document.addEventListener("pointerdown", pointer, true);
    document.addEventListener("keydown", keyboard, true);
    reducedMotion.addEventListener?.("change", preferenceChange);
    return () => {
      document.removeEventListener("pointerdown", pointer, true);
      document.removeEventListener("keydown", keyboard, true);
      reducedMotion.removeEventListener?.("change", preferenceChange);
      observed.current?.observer?.disconnect();
      observed.current = null;
      previous.current = null;
      stopMotion();
      delete root.dataset.motionInput;
    };
  }, []);

  // The renderer may remove the shell during loading/error even while the hook
  // remains mounted. Track the actual node; sample reflows with an observer
  // instead of forcing layout on every unrelated streaming render.
  useLayoutEffect(() => {
    const container = shell.current;
    const main = container?.querySelector<HTMLElement>(":scope > .main-area");
    if (main && ready && observed.current?.main === main) return;
    observed.current?.observer?.disconnect();
    observed.current = null;
    motion.current?.cancel();
    motion.current = null;
    previous.current = null;
    if (!main || !ready) return;
    previous.current = { main, left: main.offsetLeft, collapsed, variant };
    const observer = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(() => {
      if (observed.current?.main === main && previous.current?.main === main && main.isConnected) {
        previous.current.left = main.offsetLeft;
      }
    });
    observed.current = { main, observer };
    observer?.observe(main);
    if (container) observer?.observe(container);
    const sidebar = container?.querySelector<HTMLElement>(":scope > .sidebar");
    if (sidebar) observer?.observe(sidebar);
  });

  useLayoutEffect(() => {
    const main = shell.current?.querySelector<HTMLElement>(":scope > .main-area");
    if (!main || !ready) return;
    const left = main.offsetLeft;
    const last = previous.current;
    const transform = getComputedStyle(main).transform;
    const offset = motion.current?.playState === "running" && transform !== "none" ? new DOMMatrixReadOnly(transform).m41 : 0;
    motion.current?.cancel();
    motion.current = null;
    previous.current = { main, left, collapsed, variant };
    if (!last || last.main !== main || last.collapsed === collapsed || last.variant !== variant || resizing
      || document.documentElement.dataset.motionInput === "keyboard"
      || window.matchMedia("(prefers-reduced-motion: reduce)").matches || !main.animate) return;
    const distance = last.left + offset - left;
    if (!distance) return;
    motion.current = main.animate([
      { transform: `translateX(${distance}px)` }, { transform: "translateX(0)" },
    ], { duration: 220, easing: getComputedStyle(main).getPropertyValue("--ease-drawer").trim() });
  }, [shell, collapsed, ready, variant, resizing]);
}
