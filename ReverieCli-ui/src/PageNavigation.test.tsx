// @vitest-environment jsdom
import {useRef,useState} from 'react';
import userEvent from '@testing-library/user-event';
import {act, cleanup, fireEvent, render, screen, within} from '@testing-library/react';
import {afterEach, expect, it} from 'vitest';
import {I18nProvider} from './i18n';
import {PageNavigation} from './PageNavigation';
import {DEFAULT_UI_PREFERENCES, normalizeUiPreferences, type UiPreferences} from './preferences';
import type {ViewId} from './types';

afterEach(cleanup);
function Harness(){
  const [view,setView]=useState<ViewId>('chat');
  const [preferences,setPreferences]=useState(DEFAULT_UI_PREFERENCES);
  return <><PageNavigation view={view} setView={setView} preferences={preferences} updatePreferences={(patch:Partial<UiPreferences>)=>setPreferences(current=>normalizeUiPreferences({...current,...patch}))}/><output>{view}</output></>;
}
it('opens all pages from the keyboard, pins a page and preserves its selected state',()=>{
  render(<Harness/>);
  const trigger=screen.getByRole('button',{name:'更多页面'});
  fireEvent.keyDown(trigger,{key:'ArrowDown'});
  const menu=screen.getByRole('dialog',{name:'所有页面'});
  expect(document.activeElement).toBe(within(menu).getByRole('button',{name:'对话'}));
  fireEvent.click(within(menu).getByRole('button',{name:'固定到侧栏 扩展市场'}));
  const navigation=screen.getByRole('navigation');
  expect(within(navigation).getByRole('button',{name:'扩展市场'})).toBeTruthy();
  fireEvent.click(within(menu).getByRole('button',{name:'扩展市场'}));
  expect(screen.getByRole('status').textContent).toBe('markets');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(within(navigation).getByRole('button',{name:'扩展市场'}).getAttribute('aria-current')).toBe('page');
});
it('changes the persisted page order and can unpin all pages without losing the menu',()=>{
  render(<Harness/>);
  fireEvent.click(screen.getByRole('button',{name:'更多页面'}));
  const menu=screen.getByRole('dialog');
  fireEvent.click(within(menu).getByRole('button',{name:'固定到侧栏 扩展市场'}));
  fireEvent.click(within(menu).getByRole('button',{name:'上移 扩展市场'}));
  const buttons=within(screen.getByRole('navigation')).getAllByRole('button');
  expect(buttons.findIndex(button=>button.textContent==='扩展市场')).toBeLessThan(buttons.findIndex(button=>button.textContent==='恢复'));
  fireEvent.click(within(menu).getByRole('button',{name:'固定到侧栏 扩展市场',pressed:true}));
  expect(within(screen.getByRole('navigation')).queryByRole('button',{name:'扩展市场'})).toBeNull();
  fireEvent.keyDown(menu,{key:'Escape'});
  expect(document.activeElement).toBe(screen.getByRole('button',{name:'更多页面'}));
});
it('opens on mouse hover without taking focus until explicitly activated',()=>{
  render(<><input aria-label="composer"/><Harness/></>);
  const composer=screen.getByLabelText('composer');composer.focus();
  const trigger=screen.getByRole('button',{name:'更多页面'});
  fireEvent.pointerEnter(trigger,{pointerType:'mouse'});
  expect(screen.getByRole('dialog',{name:'所有页面'})).toBeTruthy();
  expect(document.activeElement).toBe(composer);
  fireEvent.click(trigger);
  expect(document.activeElement).toBe(within(screen.getByRole('dialog')).getByRole('button',{name:'对话'}));
});
it('keeps the open menu attached when pinning changes the trigger position',()=>{
  render(<Harness/>);
  const trigger=screen.getByRole('button',{name:'更多页面'});
  const navigation=screen.getByRole('navigation');
  Object.defineProperty(trigger,'getBoundingClientRect',{value:()=>new DOMRect(14,100+(within(navigation).queryByRole('button',{name:'扩展市场'})?36:0),240,36)});
  fireEvent.click(trigger);
  const menu=screen.getByRole('dialog',{name:'所有页面'});
  expect(menu.style.top).toBe('144px');
  fireEvent.click(within(menu).getByRole('button',{name:'固定到侧栏 扩展市场'}));
  expect(menu.style.top).toBe('180px');
});

it('dismisses a hover preview without taking Escape or focus from the composer',()=>{
  let escapes=0;
  render(<><textarea aria-label="composer" onKeyDown={event=>{if(event.key==='Escape')escapes++;}}/><Harness/></>);
  const composer=screen.getByLabelText('composer');
  composer.focus();
  fireEvent.pointerEnter(screen.getByRole('button',{name:'更多页面'}),{pointerType:'mouse'});
  expect(screen.getByRole('dialog')).toBeTruthy();
  expect(fireEvent.keyDown(composer,{key:'Escape'})).toBe(true);
  expect(escapes).toBe(1);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(composer);
});

it('keeps the targeted control focused when a hover preview becomes interactive',()=>{
  render(<Harness/>);
  const trigger=screen.getByRole('button',{name:'更多页面'});
  fireEvent.pointerEnter(trigger,{pointerType:'mouse'});
  const pin=screen.getByRole('button',{name:'固定到侧栏 扩展市场'});
  act(()=>pin.focus());
  expect(document.activeElement).toBe(pin);
  fireEvent.click(pin);
  expect(pin.getAttribute('aria-pressed')).toBe('true');
  expect(document.activeElement).toBe(pin);
  expect(fireEvent.keyDown(pin,{key:'Escape'})).toBe(false);
  expect(document.activeElement).toBe(trigger);
});

it.each(['altKey','ctrlKey','metaKey','shiftKey'] as const)('leaves %s+ArrowDown on the More pages trigger alone', modifier=>{
  render(<I18nProvider language="en-US"><Harness/></I18nProvider>);
  const trigger=screen.getByRole('button',{name:'More pages'});
  act(()=>trigger.focus());
  expect(fireEvent.keyDown(trigger,{key:'ArrowDown',[modifier]:true})).toBe(true);
  expect(trigger.getAttribute('aria-expanded')).toBe('false');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

it('does not activate a hover preview or move focus for a modified ArrowDown',()=>{
  render(<I18nProvider language="en-US"><Harness/></I18nProvider>);
  const trigger=screen.getByRole('button',{name:'More pages'});
  act(()=>trigger.focus());
  fireEvent.pointerEnter(trigger,{pointerType:'mouse'});
  const preview=screen.getByRole('dialog',{name:'All pages'});
  expect(fireEvent.keyDown(trigger,{key:'ArrowDown',altKey:true,shiftKey:true})).toBe(true);
  expect(screen.getByRole('dialog',{name:'All pages'})).toBe(preview);
  expect(document.activeElement).toBe(trigger);
});

it('does not open More pages from an ArrowDown already handled by its parent',()=>{
  render(<I18nProvider language="en-US">
    <div onKeyDownCapture={event=>{if(event.key==='ArrowDown')event.preventDefault();}}><Harness/></div>
  </I18nProvider>);
  const trigger=screen.getByRole('button',{name:'More pages'});
  act(()=>trigger.focus());
  expect(fireEvent.keyDown(trigger,{key:'ArrowDown'})).toBe(false);
  expect(trigger.getAttribute('aria-expanded')).toBe('false');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

it('does not open page navigation on IME candidate keys',()=>{
  render(<Harness/>);
  const trigger=screen.getByRole('button',{name:'更多页面'});
  trigger.focus();
  expect(fireEvent.keyDown(trigger,{key:'ArrowDown',isComposing:true})).toBe(true);
  expect(fireEvent.keyDown(trigger,{key:'ArrowDown',keyCode:229})).toBe(true);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

it.each([
  ['工具','上移','下移'],
  ['MCP','下移','上移'],
])('keeps keyboard focus on %s after moving it to the boundary', (page,move,reverse)=>{
  render(<Harness/>);
  fireEvent.click(screen.getByRole('button',{name:'更多页面'}));
  const menu=within(screen.getByRole('dialog'));
  const button=menu.getByRole('button',{name:move+' '+page});
  act(()=>button.focus());
  fireEvent.click(button);
  expect(button.hasAttribute('disabled')).toBe(true);
  const back=menu.getByRole('button',{name:reverse+' '+page});
  expect(document.activeElement).toBe(back);
  fireEvent.click(back);
  expect(document.activeElement).toBe(back);
  expect(button.hasAttribute('disabled')).toBe(false);
});

async function reachSettingsByKeyboard(user:ReturnType<typeof userEvent.setup>) {
  const trigger=screen.getByRole("button",{name:"更多页面"});
  trigger.focus();
  await user.keyboard("{ArrowDown}");
  const menu=screen.getByRole("dialog",{name:"所有页面"});
  const target=within(menu).getByRole("button",{name:"设置"});
  for(let step=0;step<45&&document.activeElement!==target;step++)await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(target);
  return {trigger,target};
}

it("returns keyboard focus to More pages after activating Settings from its list",async()=>{
  const user=userEvent.setup();
  render(<Harness/>);
  const {trigger}=await reachSettingsByKeyboard(user);
  await user.keyboard("{Enter}");
  expect(screen.getByRole("status").textContent).toBe("settings");
  expect(screen.queryByRole("dialog",{name:"所有页面"})).toBeNull();
  expect(document.activeElement).toBe(trigger);
  expect(trigger.getAttribute("aria-expanded")).toBe("false");
  await user.keyboard("{ArrowDown}");
  const next=screen.getByRole("dialog",{name:"所有页面"});
  expect(next.contains(document.activeElement)).toBe(true);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

it("keeps explicit destination focus rather than overriding it when opening a page",async()=>{
  const user=userEvent.setup();
  function FocusDestination() {
    const dest=useRef<HTMLInputElement>(null);
    const [view,setView]=useState<ViewId>("chat");
    return <><PageNavigation view={view} setView={next=>{setView(next);dest.current?.focus();}} preferences={DEFAULT_UI_PREFERENCES} updatePreferences={()=>{}}/>
      <input ref={dest} aria-label="destination control"/><output>{view}</output></>;
  }
  render(<FocusDestination/>);
  await reachSettingsByKeyboard(user);
  await user.keyboard("{Enter}");
  expect(screen.getByRole("status").textContent).toBe("settings");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("textbox",{name:"destination control"}));
});

it("keeps focus on a visible pinned page when choosing it directly from the keyboard",async()=>{
  const user=userEvent.setup();
  render(<Harness/>);
  const tools=within(screen.getByRole("navigation")).getByRole("button",{name:"工具"});
  tools.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("status").textContent).toBe("tools");
  expect(tools.getAttribute("aria-current")).toBe("page");
  expect(document.activeElement).toBe(tools);
});

it("does not move pointer-activated page selection back to More pages",async()=>{
  const user=userEvent.setup();
  render(<Harness/>);
  const trigger=screen.getByRole("button",{name:"更多页面"});
  await user.click(trigger);
  const menu=screen.getByRole("dialog",{name:"所有页面"});
  await user.click(within(menu).getByRole("button",{name:"设置"}));
  expect(screen.getByRole("status").textContent).toBe("settings");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).not.toBe(trigger);
});


it.each(['Pin to sidebar','Move up','Move down'])('does not repeat %s by holding Enter',async action=>{
  const user=userEvent.setup();
  const patches:Partial<UiPreferences>[]=[];
  render(<I18nProvider language="en-US"><PageNavigation view="chat" setView={()=>{}} preferences={DEFAULT_UI_PREFERENCES} updatePreferences={patch=>{patches.push(patch);}}/></I18nProvider>);
  await user.click(screen.getByRole('button',{name:'More pages'}));
  const menu=within(screen.getByRole('dialog',{name:'All pages'}));
  const target=menu.getByRole('button',{name:action+' Extension markets'});
  act(()=>target.focus());
  await user.keyboard('{Enter}');
  expect(patches).toHaveLength(1);
  expect(fireEvent.keyDown(target,{key:'Enter',repeat:true})).toBe(false);
  expect(document.activeElement).toBe(target);
  expect(fireEvent.keyDown(target,{key:'Enter',repeat:true,isComposing:true})).toBe(true);
  expect(fireEvent.keyDown(target,{key:'Enter',repeat:true,keyCode:229})).toBe(true);
  expect(fireEvent.keyDown(target,{key:'Enter',repeat:true,shiftKey:true})).toBe(true);
  expect(patches).toHaveLength(1);
  await user.keyboard(' ');
  await user.click(target);
  expect(patches).toHaveLength(3);
});

it('keeps a stable name and reports pin state while nav saves are pending',async()=>{
  const user=userEvent.setup();
  const pending:Array<()=>void>=[];
  const finished:number[]=[];
  const patches:Array<Partial<UiPreferences>>=[];
  function PendingSaveSettings(){
    const [preferences,setPreferences]=useState(DEFAULT_UI_PREFERENCES);
    const save=(patch:Partial<UiPreferences>)=>{
      const index=patches.push(patch)-1;
      setPreferences(current=>normalizeUiPreferences({...current,...patch}));
      void new Promise<void>(resolve=>{pending.push(resolve);}).then(()=>{finished.push(index);});
    };
    return <I18nProvider language="en-US"><PageNavigation view="chat" setView={()=>{}} preferences={preferences} updatePreferences={save}/></I18nProvider>;
  }
  render(<PendingSaveSettings/>);
  const trigger=screen.getByRole('button',{name:'More pages'});
  trigger.focus();
  await user.keyboard('{ArrowDown}');
  const menu=within(screen.getByRole('dialog',{name:'All pages'}));
  const pin=menu.getByRole('button',{name:'Pin to sidebar Extension markets',pressed:false});
  pin.focus();
  await user.keyboard('{Enter}');
  const nav=within(screen.getByRole('navigation'));
  expect(nav.getByRole('button',{name:'Extension markets'})).toBeTruthy();
  expect(document.activeElement).toBe(pin);
  expect(pin.getAttribute('aria-pressed')).toBe('true');

  const move=menu.getByRole('button',{name:'Move up Extension markets'});
  move.focus();
  await user.keyboard('{Enter}');
  expect(document.activeElement).toBe(move);
  expect(pending).toHaveLength(2);
  expect(finished).toEqual([]);
  expect(patches).toEqual([
    {navigationPinned:[...DEFAULT_UI_PREFERENCES.navigationPinned,'markets']},
    {navigationOrder:['chat','tools','subagents','rats','tasks','skills','plugins','context','markets','recovery','connectors','settings']},
  ]);
  expect(menu.getByRole('button',{name:'Pin to sidebar Extension markets',pressed:true})).toBe(pin);

  await act(async()=>{pending[1]();pending[0]();});
  expect(finished).toEqual([1,0]);
  expect(menu.getByRole('button',{name:'Pin to sidebar Extension markets',pressed:true})).toBe(pin);
  pin.focus();
  await user.keyboard(' ');
  expect(menu.getByRole('button',{name:'Pin to sidebar Extension markets',pressed:false})).toBe(pin);
  expect(nav.queryByRole('button',{name:'Extension markets'})).toBeNull();
  expect(document.activeElement).toBe(pin);
  expect(patches[2]).toEqual({navigationPinned:DEFAULT_UI_PREFERENCES.navigationPinned});
  await act(async()=>{pending[2]();});
});

it.each([
  ['zh-CN','更多页面','当前页面：扩展市场','当前页面：设置'],
  ['en-US','More pages','Current page: Extension markets','Current page: Settings'],
] as const)('keeps the current unpinned page visible without changing the More action (%s)',(language,more,market,settings)=>{
  let selected=0,saved=0;
  const page=(view:ViewId,pinned:UiPreferences['navigationPinned'])=><I18nProvider language={language}><PageNavigation view={view} setView={()=>{selected++;}} updatePreferences={()=>{saved++;}} preferences={{...DEFAULT_UI_PREFERENCES,navigationPinned:pinned}}/></I18nProvider>;
  const pane=render(page('markets',DEFAULT_UI_PREFERENCES.navigationPinned));
  const trigger=screen.getByRole('button',{name:more,description:market});
  const note=within(trigger).getByText(market);
  expect(trigger.getAttribute('aria-describedby')).toBe(note.id);
  expect(trigger.hasAttribute('aria-current')).toBe(false);
  expect(trigger.getAttribute('aria-expanded')).toBe('false');
  expect(screen.queryByRole('dialog')).toBeNull();
  pane.rerender(page('settings',[]));
  expect(screen.getByRole('button',{name:more,description:settings})).toBe(trigger);
  expect(screen.queryByText(market)).toBeNull();
  pane.rerender(page('settings',['settings']));
  expect(screen.getByRole('button',{name:more,description:''})).toBe(trigger);
  expect(trigger.hasAttribute('aria-describedby')).toBe(false);
  expect(screen.getByRole('button',{current:'page'}).textContent).toBe(language==='en-US'?'Settings':'设置');
  expect(selected).toBe(0);
  expect(saved).toBe(0);
});
