// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { VirtualSessionList } from './VirtualSessionList';
import { I18nProvider } from './i18n';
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
      const rows = box.querySelectorAll<HTMLElement>(':scope > [role="list"] > div');
        const height = Array.from(rows).reduce((sum, row) => sum + parseFloat(row.style.height), 0);
        expect(Number.isFinite(height)).toBe(true);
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

it('pages to the actual mounted conversation button without opening any session', () => {
  const items = Array.from({length:1000}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const open = vi.fn(), manage = vi.fn();
  const renderItem = (item:SessionInfo) => <div><button onClick={() => open(item.id)}>{item.name}</button><button onClick={() => manage(item.id)} aria-label={`Manage ${item.name}`}>…</button></div>;
  const view = render(<I18nProvider language="en-US"><VirtualSessionList items={items} activeId="0" renderItem={renderItem} /></I18nProvider>);
  const box = screen.getByRole('region', {name:'Conversation list'});
  const key = (value:string) => fireEvent.keyDown(document.activeElement!, {key:value});
  const expectFocus = (index:number) => expect(document.activeElement).toBe(screen.getByRole('button', {name:`Conversation ${index}`}));

  expect(box.tabIndex).toBe(0);
  box.focus();
  expect(document.activeElement).toBe(box);
  key('PageDown');
  expectFocus(6);
  key('End');
  expectFocus(999);
  key('PageUp');
  expectFocus(993);
  key('Home');
  expectFocus(0);
  const more = screen.getByRole('button',{name:'Manage Conversation 0'});
  more.focus();
  key('PageDown');
  expect(document.activeElement).toBe(more);
  expect((box as HTMLElement).scrollTop).toBe(0);
  expect(open).not.toHaveBeenCalled();
  expect(manage).not.toHaveBeenCalled();
  expect(screen.getAllByRole('button').length).toBeLessThan(50);

  view.rerender(<I18nProvider language="en-US"><VirtualSessionList items={items.slice(0,4)} activeId="0" renderItem={renderItem} /></I18nProvider>);
  expect(screen.queryByRole('region', {name:'Conversation list'})).toBeNull();
  expect(screen.getAllByRole('button')).toHaveLength(8);
});

it('does not jump to the first archived row on an inventory update when the active conversation is absent', () => {
  const items=Array.from({length:250},(_,index)=>({id:String(index),name:`Archived ${index}`} as SessionInfo));
  const renderItem=(item:SessionInfo)=><button>{item.name}</button>;
  const view=render(<VirtualSessionList items={items} activeId="ordinary-live-conversation" renderItem={renderItem}/>);
  const box=view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  fireEvent.scroll(box,{target:{scrollTop:175*72}});
  expect(screen.getByRole('button',{name:'Archived 175'})).toBeTruthy();
  const refreshed=[items[1],items[0],...items.slice(2),{id:'another-history-row',name:'Another archived conversation'} as SessionInfo];
  view.rerender(<VirtualSessionList items={refreshed} activeId="ordinary-live-conversation" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(175*72);
  expect(screen.getByRole('button',{name:'Archived 175'})).toBeTruthy();
  expect(screen.queryByRole('button',{name:'Archived 0'})).toBeNull();
  const shortened=refreshed.slice(0,100);
  view.rerender(<VirtualSessionList items={shortened} activeId="ordinary-live-conversation" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(94*72);
  expect(screen.getByRole('button',{name:'Archived 99'})).toBeTruthy();
  view.rerender(<VirtualSessionList items={shortened} activeId="15" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(15*72);
  expect(screen.getByRole('button',{name:'Archived 15'})).toBeTruthy();
});
it('labels the archived virtual region without changing paging focus or the default region name', () => {
  const items=Array.from({length:85},(_,index)=>({id:String(index),name:'Conversation '+index} as SessionInfo));
  const renderItem=(item:SessionInfo)=><button>{item.name}</button>;
  const view=render(<I18nProvider language="en-US">
    <VirtualSessionList items={items} activeId="" renderItem={renderItem}/>
    <VirtualSessionList items={items} activeId="" renderItem={renderItem} regionLabel="Archived conversation list"/>
  </I18nProvider>);
  expect(screen.getAllByRole('region',{name:'Conversation list'})).toHaveLength(1);
  const archive=screen.getByRole('region',{name:'Archived conversation list'});
  act(()=>archive.focus());
  fireEvent.keyDown(archive,{key:'PageDown'});
  expect(document.activeElement?.textContent).toBe('Conversation 6');
  expect(archive.contains(document.activeElement)).toBe(true);
  view.rerender(<I18nProvider language="en-US">
    <VirtualSessionList items={items.slice(0,8)} activeId="" renderItem={renderItem} regionLabel="Archived conversation list"/>
  </I18nProvider>);
  expect(screen.queryByRole('region',{name:'Archived conversation list'})).toBeNull();
});

it('keeps manual keyboard navigation away from the active session during unrelated inventory refresh', () => {
  const items = Array.from({length:250}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const open = vi.fn();
  const renderItem = (item:SessionInfo) => <button onClick={() => open(item.id)}>{item.name}</button>;
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={renderItem}/>);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  box.focus();
  fireEvent.keyDown(box, {key:'End'});
  const endButton = screen.getByRole('button',{name:'Conversation 249'});
  expect(document.activeElement).toBe(endButton);
  const previousTop=box.scrollTop;
  expect(previousTop).toBeGreaterThan(0);
  const refreshed=[items[1],items[0],...items.slice(2),{id:'new-conversation',name:'Unrelated new conversation'} as SessionInfo];
  view.rerender(<VirtualSessionList items={refreshed} activeId="0" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(previousTop);
  expect(document.activeElement).toBe(endButton);
  expect(screen.queryByRole('button',{name:'Conversation 0'})).toBeNull();
  fireEvent.keyDown(endButton,{key:'End'});
  expect(document.activeElement).toBe(screen.getByRole('button',{name:'Unrelated new conversation'}));
  expect(open).not.toHaveBeenCalled();
  // A real selection change still reveals the new active conversation.
  view.rerender(<VirtualSessionList items={refreshed} activeId="15" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(15*72);
  expect(screen.getByRole('button',{name:'Conversation 15'})).toBeTruthy();
});

it('clamps an unrelated shortening without snapping to the same active row', () => {
  const items=Array.from({length:250},(_,index)=>({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const renderItem=(item:SessionInfo)=><button>{item.name}</button>;
  const view=render(<VirtualSessionList items={items} activeId="0" renderItem={renderItem}/>);
  const box=view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  fireEvent.scroll(box,{target:{scrollTop:175*72}});
  expect(screen.getByRole('button',{name:'Conversation 175'})).toBeTruthy();
  view.rerender(<VirtualSessionList items={items.slice(0,100)} activeId="0" renderItem={renderItem}/>);
  expect(box.scrollTop).toBe(94*72);
  expect(screen.getByRole('button',{name:'Conversation 99'})).toBeTruthy();
  expect(screen.queryByRole('button',{name:'Conversation 0'})).toBeNull();
});

it('reveals an active conversation when it becomes present again without changing its ID', () => {
  const items=Array.from({length:250},(_,index)=>({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const renderItem=(item:SessionInfo)=><button>{item.name}</button>;
  const view=render(<VirtualSessionList items={items.filter(item=>item.id!=='150')} activeId="150" renderItem={renderItem}/>);
  const box=view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  expect(screen.queryByRole('button',{name:'Conversation 150'})).toBeNull();
  view.rerender(<VirtualSessionList items={items} activeId="150" renderItem={renderItem}/>);
  expect((150+1)*72).toBeLessThanOrEqual(box.scrollTop+432);
  expect(screen.getByRole('button',{name:'Conversation 150'})).toBeTruthy();
});


it('moves one conversation at a time through virtual rows, revealing the target without opening it', () => {
  const items = Array.from({length:250}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const open = vi.fn(), manage = vi.fn();
  const renderItem = (item:SessionInfo) => <div><button onClick={() => open(item.id)}>{item.name}</button><button onClick={() => manage(item.id)} aria-label={`Manage ${item.name}`}>…</button></div>;
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={renderItem}/>);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  const current = () => document.activeElement!;
  const move = (key:string) => { expect(fireEvent.keyDown(current(),{key})).toBe(false); };
  const at = (index:number) => expect(current()).toBe(screen.getByRole('button',{name:`Conversation ${index}`}));
  box.focus();
  move('ArrowDown');
  at(0);
  for (let index=1; index<=35; index++) { move('ArrowDown'); at(index); }
  expect(box.scrollTop).toBe(30*72);
  expect(screen.getAllByRole('button').length).toBeLessThanOrEqual(28);
  for (let index=34; index>=24; index--) { move('ArrowUp'); at(index); }
  expect(box.scrollTop).toBe(24*72);
  move('Home');
  move('ArrowUp');
  at(0);
  move('End');
  move('ArrowDown');
  at(249);
  expect(open).not.toHaveBeenCalled();
  expect(manage).not.toHaveBeenCalled();
});

it('does not intercept menu buttons, modified arrows, or IME navigation', () => {
  const items = Array.from({length:100}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const view = render(<VirtualSessionList items={items} activeId="0" renderItem={item => <div><button>{item.name}</button><button aria-label={`Manage ${item.name}`}>…</button></div>}/>);
  const box = view.container.querySelector('.virtual-session-list') as HTMLDivElement;
  const button = screen.getByRole('button',{name:'Conversation 0'});
  const menu = screen.getByRole('button',{name:'Manage Conversation 0'});
  button.focus();
  for (const options of [{ctrlKey:true},{shiftKey:true},{altKey:true},{metaKey:true},{isComposing:true},{keyCode:229}]) {
    expect(fireEvent.keyDown(button,{key:'ArrowDown', ...options})).toBe(true);
    expect(document.activeElement).toBe(button);
  }
  menu.focus();
  expect(fireEvent.keyDown(menu,{key:'ArrowDown'})).toBe(true);
  expect(document.activeElement).toBe(menu);
  expect(box.scrollTop).toBe(0);
});

it('retains keyboard access to the virtual region when the focused row is scrolled out of the mounted window', () => {
  const items = Array.from({length:250}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const opened = vi.fn();
  const view = render(<I18nProvider language="en-US"><VirtualSessionList items={items} activeId="0" renderItem={item => <button onClick={() => opened(item.id)}>{item.name}</button>} /></I18nProvider>);
  const list = screen.getByRole('region', {name:'Conversation list'}) as HTMLDivElement;
  const first = screen.getByRole('button', {name:'Conversation 0'});
  act(() => first.focus());
  expect(document.activeElement).toBe(first);
  fireEvent.scroll(list, {target:{scrollTop:100 * 72}});
  expect(first.isConnected).toBe(false);
  expect(document.activeElement).toBe(list);
  expect(list.scrollTop).toBe(100 * 72);
  fireEvent.keyDown(list, {key:'ArrowDown'});
  expect(document.activeElement).toBe(screen.getByRole('button',{name:'Conversation 100'}));
  expect(view.container.querySelector('.virtual-session-list')).toBe(list);
  expect(opened).not.toHaveBeenCalled();
});

it('returns to the virtual region on a focused row inventory removal without stealing focus after an explicit move away', () => {
  const items = Array.from({length:120}, (_,index) => ({id:String(index),name:`Conversation ${index}`} as SessionInfo));
  const renderItem=(item:SessionInfo)=><button>{item.name}</button>;
  const show=(values:SessionInfo[])=><I18nProvider language="en-US"><input aria-label="External focus" /><VirtualSessionList items={values} activeId="0" renderItem={renderItem}/></I18nProvider>;
  const view=render(show(items));
  const list=screen.getByRole('region',{name:'Conversation list'});
  const focused=screen.getByRole('button',{name:'Conversation 2'});
  act(()=>focused.focus());
  const reordered=[items[0],items[2],items[1],...items.slice(3)];
  view.rerender(show(reordered));
  expect(document.activeElement).toBe(focused); // Still mounted and owned.
  const removed=reordered.filter(item=>item.id!=='2');
  view.rerender(show(removed));
  expect(focused.isConnected).toBe(false);
  expect(document.activeElement).toBe(list);

  const next=screen.getByRole('button',{name:'Conversation 3'});
  const outside=screen.getByRole('textbox',{name:'External focus'});
  act(()=>next.focus());
  act(()=>outside.focus());
  view.rerender(show(removed.filter(item=>item.id!=='3')));
  expect(next.isConnected).toBe(false);
  expect(document.activeElement).toBe(outside);

  const last=screen.getByRole('button',{name:'Conversation 4'});
  act(()=>last.focus());
  act(()=>last.blur());
  expect(document.activeElement).toBe(document.body);
  view.rerender(show(removed.filter(item=>item.id!=='3' && item.id!=='4')));
  expect(last.isConnected).toBe(false);
  expect(document.activeElement).toBe(document.body);
});
