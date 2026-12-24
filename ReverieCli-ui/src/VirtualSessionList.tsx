import { type KeyboardEvent, type ReactNode, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useI18n } from './i18n';
import type { SessionInfo } from './types';

const INITIAL_ROW_HEIGHT = 72;
const MAX_VIEWPORT_HEIGHT = 432;
const OVERSCAN = 4;

export function VirtualSessionList({items, activeId, renderItem, regionLabel}: {items:SessionInfo[]; activeId:string; regionLabel?:string; renderItem:(item:SessionInfo)=>ReactNode}) {
  const { t } = useI18n();
  const box = useRef<HTMLDivElement>(null);
  const [keyboardFocus, setKeyboardFocus] = useState<{ index: number; identity: string; origin: HTMLElement } | null>(null);
  const focusedControl = useRef<HTMLElement | null>(null);
  const pendingAnchor = useRef<number | null>(null);
  const activeVisible = useRef(true);
  const previousSelection = useRef('');
  const [first, setFirst] = useState(0);
  const [rowHeight, setRowHeight] = useState(INITIAL_ROW_HEIGHT);
  const [viewportHeight, setViewportHeight] = useState(MAX_VIEWPORT_HEIGHT);
  const virtual = items.length > 80;
  // A scroll updates this component's window, not its filtered group. Reuse
  // these full-group reads until a parent supplies a new array or selection.
  const identity = useMemo(() => items.map(item => item.id).join('\n'), [items]);
  const selected = useMemo(() => virtual ? items.findIndex(item => item.id === activeId) : -1, [items, activeId, virtual]);
  const visibleRows = Math.ceil(viewportHeight / rowHeight);
  const start = Math.min(first, Math.max(0, items.length - visibleRows));
  const end = Math.min(items.length, start + visibleRows + OVERSCAN * 2);

  useLayoutEffect(() => {
    if (!virtual || !box.current) {
      previousSelection.current = '';
      activeVisible.current = true;
      return;
    }
    if (pendingAnchor.current !== null) {
      box.current.scrollTop = pendingAnchor.current;
      pendingAnchor.current = null;
    }
    // Refreshing unrelated rows must not turn manual keyboard navigation into a new selection.
    const selection = JSON.stringify([activeId, selected >= 0]);
    const reveal = previousSelection.current !== selection || activeVisible.current;
    previousSelection.current = selection;
    const height = box.current.clientHeight || viewportHeight;
    const maxTop = Math.max(0, items.length * rowHeight - height);
    if (box.current.scrollTop > maxTop) box.current.scrollTop = maxTop;
    if (selected >= 0 && reveal) {
      const target = selected * rowHeight;
      if (target < box.current.scrollTop) box.current.scrollTop = target;
      else if (target + rowHeight > box.current.scrollTop + height) box.current.scrollTop = target + rowHeight - height;
    }
    const target = selected * rowHeight;
    activeVisible.current = selected >= 0 && target >= box.current.scrollTop - .5 && target + rowHeight <= box.current.scrollTop + height + .5;
    setFirst(Math.max(0, Math.floor(box.current.scrollTop / rowHeight) - OVERSCAN));
  }, [identity, activeId, selected, virtual, rowHeight, viewportHeight]);

  useLayoutEffect(() => {
    const list = box.current;
    if (!virtual || !list) return;
    const project = list.closest<HTMLElement>('.project-list');
    const rows = Array.from(list.querySelectorAll('.virtual-session-row > :first-child'));
    const measure = () => {
      const measured = Math.max(0, ...rows.map(row => row.getBoundingClientRect().height));
      if (measured > 0 && Math.abs(measured - rowHeight) > .5) {
        // Keep the same conversation under the viewport when the font changes.
        pendingAnchor.current = list.scrollTop / rowHeight * measured;
        setRowHeight(measured);
      }
      if (project?.clientHeight) {
        const offset = list.getBoundingClientRect().top - project.getBoundingClientRect().top + project.scrollTop;
        setViewportHeight(Math.min(MAX_VIEWPORT_HEIGHT, Math.max(INITIAL_ROW_HEIGHT, project.clientHeight - offset - 8)));
      }
    };
    measure();
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    if (project) observer?.observe(project);
    rows.forEach(row => observer?.observe(row));
    window.addEventListener('resize', measure);
    return () => { observer?.disconnect(); window.removeEventListener('resize', measure); };
  }, [identity, virtual, start, end, rowHeight]);

  useLayoutEffect(() => {
    if (!keyboardFocus) return;
    const list = box.current;
    if (list && identity === keyboardFocus.identity) {
      const active = list.ownerDocument.activeElement;
      if (active === keyboardFocus.origin || (!keyboardFocus.origin.isConnected && active === list.ownerDocument.body)) {
        const row = list.querySelector(`[data-virtual-session-index="${keyboardFocus.index}"]`);
        row?.querySelector<HTMLButtonElement>('button:not([disabled])')?.focus({ preventScroll: true });
      }
    }
    setKeyboardFocus(null);
  }, [keyboardFocus, identity]);

  useLayoutEffect(() => {
    const list = box.current, previous = focusedControl.current;
    if (!virtual || !list) {
      focusedControl.current = null;
      return;
    }
    if (!previous || previous.isConnected) return;
    focusedControl.current = null;
    // A scrolled-out or retired row may disappear while it owns keyboard focus.
    // Keep navigation available on this region without selecting a session,
    // moving the scroll position, or reclaiming focus from another control.
    if (list.ownerDocument.activeElement === list.ownerDocument.body) list.focus({ preventScroll: true });
  }, [identity, virtual, start, end]);

  const syncScroll = (list: HTMLDivElement) => {
    const target = selected * rowHeight;
    activeVisible.current = selected >= 0 && target >= list.scrollTop - .5 && target + rowHeight <= list.scrollTop + (list.clientHeight || viewportHeight) + .5;
    setFirst(Math.max(0, Math.floor(list.scrollTop / rowHeight) - OVERSCAN));
  };

  const navigatePage = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    if (!['Home', 'End', 'PageUp', 'PageDown', 'ArrowUp', 'ArrowDown'].includes(event.key)) return;
    const list = event.currentTarget, origin = event.target;
    if (!(origin instanceof HTMLElement)) return;
    const row = origin.closest<HTMLElement>('[data-virtual-session-index]');
    if (origin !== list && (!row || row.querySelector('button:not([disabled])') !== origin)) return;

    const height = list.clientHeight || viewportHeight, page = Math.max(1, Math.floor(height / rowHeight));
    const current = row ? Number(row.dataset.virtualSessionIndex) : Math.floor(list.scrollTop / rowHeight);
    const single = event.key === 'ArrowUp' || event.key === 'ArrowDown';
    const index = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1
      : single ? Math.min(items.length - 1, Math.max(0, row ? current + (event.key === 'ArrowDown' ? 1 : -1) : current))
      : Math.min(items.length - 1, Math.max(0, current + (event.key === 'PageDown' ? page : -page)));
    const maxTop = Math.max(0, items.length * rowHeight - height);
    const targetTop = index * rowHeight;
    // Single-step navigation only scrolls when the next focused row is clipped.
    const revealTop = Math.max(0, Math.min(maxTop, targetTop < list.scrollTop ? targetTop
      : targetTop + rowHeight > list.scrollTop + height ? targetTop + rowHeight - height : list.scrollTop));
    const nextTop = event.key === 'Home' ? 0 : event.key === 'End' ? maxTop
      : single ? revealTop
      : Math.max(0, Math.min(maxTop, list.scrollTop + (index - current) * rowHeight));
    event.preventDefault();
    list.scrollTop = nextTop;
    syncScroll(list);
    setKeyboardFocus({ index, identity, origin });
  };

  if (!virtual) return <>{items.map(renderItem)}</>;
  return <div ref={box} className="virtual-session-list" role="region" aria-label={regionLabel ?? t('session.virtualList')} tabIndex={0}
    style={{maxHeight:viewportHeight, overflowY:'auto', overflowAnchor:'none'}} onKeyDown={navigatePage}
    onFocusCapture={event => {
      if (event.target instanceof HTMLElement) focusedControl.current = event.target;
    }}
    onBlurCapture={event => {
      if (!event.relatedTarget || !(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) {
        focusedControl.current = null;
      }
    }}
    onScroll={event => syncScroll(event.currentTarget)}>
    <div role="list">
      <div aria-hidden="true" style={{height:start * rowHeight}} />
      {items.slice(start, end).map((item, index) => <div key={item.id} role="listitem" aria-posinset={start + index + 1} aria-setsize={items.length}
        data-virtual-session-index={start + index} className="virtual-session-row" style={{height:rowHeight}}>{renderItem(item)}</div>)}
      <div aria-hidden="true" style={{height:(items.length - end) * rowHeight}} />
    </div>
  </div>;
}
