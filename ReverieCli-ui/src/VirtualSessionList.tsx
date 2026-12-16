import { type ReactNode, useLayoutEffect, useRef, useState } from 'react';
import type { SessionInfo } from './types';

const INITIAL_ROW_HEIGHT = 72;
const MAX_VIEWPORT_HEIGHT = 432;
const OVERSCAN = 4;

export function VirtualSessionList({items, activeId, renderItem}: {items:SessionInfo[]; activeId:string; renderItem:(item:SessionInfo)=>ReactNode}) {
  const box = useRef<HTMLDivElement>(null);
  const pendingAnchor = useRef<number | null>(null);
  const activeVisible = useRef(true);
  const previousSelection = useRef('');
  const [first, setFirst] = useState(0);
  const [rowHeight, setRowHeight] = useState(INITIAL_ROW_HEIGHT);
  const [viewportHeight, setViewportHeight] = useState(MAX_VIEWPORT_HEIGHT);
  const virtual = items.length > 80;
  const identity = items.map(item => item.id).join('\n');
  const visibleRows = Math.ceil(viewportHeight / rowHeight);
  const start = Math.min(first, Math.max(0, items.length - visibleRows));
  const end = Math.min(items.length, start + visibleRows + OVERSCAN * 2);

  useLayoutEffect(() => {
    if (!virtual || !box.current) return;
    if (pendingAnchor.current !== null) {
      box.current.scrollTop = pendingAnchor.current;
      pendingAnchor.current = null;
    }
    const selection = identity + '\0' + activeId;
    const reveal = previousSelection.current !== selection || activeVisible.current;
    previousSelection.current = selection;
    const selected = items.findIndex(item => item.id === activeId);
    const target = Math.max(0, selected) * rowHeight;
    const height = box.current.clientHeight || viewportHeight;
    if (reveal) {
      if (target < box.current.scrollTop) box.current.scrollTop = target;
      else if (target + rowHeight > box.current.scrollTop + height) box.current.scrollTop = target + rowHeight - height;
    }
    setFirst(Math.max(0, Math.floor(box.current.scrollTop / rowHeight) - OVERSCAN));
  }, [identity, activeId, virtual, rowHeight, viewportHeight]);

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

  if (!virtual) return <>{items.map(renderItem)}</>;
  return <div ref={box} className="virtual-session-list" style={{maxHeight:viewportHeight, overflowY:'auto', overflowAnchor:'none'}}
    onScroll={event => {
      const list = event.currentTarget, selected = items.findIndex(item => item.id === activeId);
      const target = selected * rowHeight;
      activeVisible.current = selected >= 0 && target >= list.scrollTop - .5 && target + rowHeight <= list.scrollTop + (list.clientHeight || viewportHeight) + .5;
      setFirst(Math.max(0, Math.floor(list.scrollTop / rowHeight) - OVERSCAN));
    }}>
    <div aria-hidden="true" style={{height:start * rowHeight}} />
    {items.slice(start, end).map(item => <div key={item.id} className="virtual-session-row" style={{height:rowHeight}}>{renderItem(item)}</div>)}
    <div aria-hidden="true" style={{height:(items.length - end) * rowHeight}} />
  </div>;
}
