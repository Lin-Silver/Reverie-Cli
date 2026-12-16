// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { VirtualSessionList } from './VirtualSessionList';
import type { SessionInfo } from './types';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
it('keeps a thousand conversations reachable while mounting a bounded set of rows', () => {
  const items = Array.from({length:1000}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={item => <button>{item.name}</button>} />);
  expect(screen.getAllByRole('button').length).toBeLessThanOrEqual(20);
  const box = view.container.querySelector('.virtual-session-list')!;
  fireEvent.scroll(box, {target:{scrollTop:990 * 72}});
  expect(screen.getByRole('button', {name:'Conversation 999'})).toBeTruthy();
  view.rerender(<VirtualSessionList items={items.filter(item => item.id==='800')} activeId="800" renderItem={item => <button>{item.name}</button>} />);
  expect(screen.getByRole('button', {name:'Conversation 800'})).toBeTruthy();
  expect(screen.getAllByRole('button')).toHaveLength(1);
});

it('uses the rendered row height and preserves the scroll anchor after a font resize', () => {
  let rowHeight = 44;
  let resize = () => {};
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback; }
    observe() {}
    disconnect() {}
  });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return {height: this.matches('button') ? rowHeight : 432, top:0, bottom:432, left:0, right:240, width:240, x:0, y:0, toJSON() {}};
  });
  const items = Array.from({length:1000}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={item => <button>{item.name}</button>} />);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  expect(screen.getByRole('button', {name:'Conversation 0'}).parentElement!.style.height).toBe('44px');
  fireEvent.scroll(box, {target:{scrollTop:200 * 44}});
  expect(screen.getByRole('button', {name:'Conversation 200'})).toBeTruthy();
  rowHeight = 52;
  act(() => resize());
  expect(box.scrollTop).toBe(200 * 52);
  expect(screen.getByRole('button', {name:'Conversation 200'}).parentElement!.style.height).toBe('52px');
});

it('scrolls a newly active row fully into view, including its lower edge', () => {
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(100);
  const items = Array.from({length:100}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={item => <button>{item.name}</button>} />);
  view.rerender(<VirtualSessionList items={items} activeId="1" renderItem={item => <button>{item.name}</button>} />);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  expect(box.scrollTop).toBe(44);
});

it('fits the list viewport inside the remaining project scroll area', () => {
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const top = this.classList.contains('virtual-session-list') ? 60 : 0;
    return {height:0, top, bottom:top, left:0, right:240, width:240, x:0, y:top, toJSON() {}};
  });
  const items = Array.from({length:100}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<div className="project-list"><VirtualSessionList items={items} activeId="0" renderItem={item => <button>{item.name}</button>} /></div>);
  expect((view.container.querySelector('.virtual-session-list') as HTMLElement).style.maxHeight).toBe('172px');
});

it('restores a bottom scroll anchor after the taller rows have committed', () => {
  let rowHeight = 44;
  let resize = () => {};
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback; }
    observe() {}
    disconnect() {}
  });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return {height:this.matches('button') ? rowHeight : 100,top:0,bottom:100,left:0,right:240,width:240,x:0,y:0,toJSON() {}};
  });
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(100);
  const items = Array.from({length:100}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={item => <button>{item.name}</button>} />);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  let top = 0;
  Object.defineProperty(box, 'scrollTop', {
    get: () => top,
    set: (value: number) => {
      const height = Array.from(box.children).reduce((sum, row) => sum + parseFloat((row as HTMLElement).style.height), 0);
      top = Math.min(value, Math.max(0, height - box.clientHeight));
    },
  });
  fireEvent.scroll(box, {target:{scrollTop:4300}});
  rowHeight = 52;
  act(() => resize());
  expect(box.scrollTop).toBeCloseTo(4300 / 44 * 52);
  expect(screen.getByRole('button', {name:'Conversation 99'})).toBeTruthy();
});

it('keeps an unchanged active row visible when its viewport shrinks', () => {
  let projectHeight = 240;
  let resize = () => {};
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback; }
    observe() {}
    disconnect() {}
  });
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(function (this: HTMLElement) {
    return this.classList.contains('virtual-session-list') ? Math.min(parseFloat(this.style.maxHeight), projectHeight) : projectHeight;
  });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return {height:this.matches('button') ? 44 : projectHeight,top:0,bottom:projectHeight,left:0,right:240,width:240,x:0,y:0,toJSON() {}};
  });
  const items = Array.from({length:100}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<div className="project-list"><VirtualSessionList items={items} activeId="4" renderItem={item => <button>{item.name}</button>} /></div>);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  projectHeight = 100;
  act(() => resize());
  expect(5 * 44).toBeLessThanOrEqual(box.scrollTop + box.clientHeight);
  expect(4 * 44).toBeGreaterThanOrEqual(box.scrollTop);
});
