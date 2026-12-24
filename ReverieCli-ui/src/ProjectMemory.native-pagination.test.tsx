// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/synthetic-memory-pages';
const row=(n:number)=>({id:'mem-'+String(n).padStart(4,'0'),scope:'project',status:'active',version:1,content:'Synthetic record '+n,tags:[]});
const rows=(count:number,start=0)=>Array.from({length:count},(_,i)=>row(start+i));
const summary=(n:number)=>row(n).id+' · active · 1';
const labels={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',nav:'原生记忆分页',prev:'上一页',next:'下一页',range:(a:number,b:number,c:number)=>'返回的可识别原生记录 '+a+'–'+b+' / '+c},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',nav:'Native memory pages',prev:'Previous page',next:'Next page',range:(a:number,b:number,c:number)=>'Returned identifiable native records '+a+'–'+b+' of '+c}
} as const;
function open(language:UiLanguage,initial:unknown[],projectRoot=root){
 const w=labels[language];let current=initial;
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement')throw Error('Only synthetic management reads are permitted');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:p.projectRoot,native_available:true,snapshot:{native_revision:3,native_items:current,legacy:{records:[]},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const view=render(<I18nProvider language={language}><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
 async function read(expected:unknown[]) {
  fireEvent.click(screen.getByRole('button',{name:w.read}));
  const summary=await screen.findByText(new RegExp(w.raw),{selector:'summary'});
  // A large snapshot is now folded by default; explicitly expand before
  // asserting that all raw source rows remain accessible.
  if(!(summary.parentElement as HTMLDetailsElement).open)fireEvent.click(summary);
  const raw=await screen.findByLabelText(w.raw);
  expect(JSON.parse(raw.textContent!).native_items).toEqual(expected);
 }
 return {view,w,read,replace:(next:unknown[])=>{current=next;},request};
}
function body(){return document.querySelectorAll('article summary');}
for(const language of ['zh-CN','en-US'] as const) {
 it(language+' pages only returned rows, keeps complete raw evidence, preserves order and never re-reads on page navigation',async()=>{
  const records=rows(123);const {w,read,request}=open(language,records);
  await read(records);
  const pager=within(screen.getByRole('navigation',{name:w.nav}));
  const prev=pager.getByRole('button',{name:w.prev}),next=pager.getByRole('button',{name:w.next});
  expect(body()).toHaveLength(50);
  expect(screen.getByText(w.range(1,50,123))).toBeTruthy();
  expect(screen.getByText(summary(0),{selector:'article summary'})).toBeTruthy();
  expect(screen.queryByText(summary(50),{selector:'article summary'})).toBeNull();
  expect(prev.getAttribute('aria-disabled')).toBe('true');
  fireEvent.click(prev);
  expect(screen.getByText(w.range(1,50,123))).toBeTruthy();
  fireEvent.click(next);
  expect(body()).toHaveLength(50);
  expect(screen.getByText(w.range(51,100,123))).toBeTruthy();
  expect(screen.getByText(summary(50),{selector:'article summary'})).toBeTruthy();
  expect(screen.queryByText(summary(0),{selector:'article summary'})).toBeNull();
  next.focus();
  fireEvent.click(next);
  expect(document.activeElement).toBe(next);
  expect(body()).toHaveLength(23);
  expect(screen.getByText(w.range(101,123,123))).toBeTruthy();
  expect(screen.getByText(summary(122),{selector:'article summary'})).toBeTruthy();
  expect(next.getAttribute('aria-disabled')).toBe('true');
  next.focus();
  fireEvent.click(next);
  expect(document.activeElement).toBe(next);
  expect(body()).toHaveLength(23);
  fireEvent.click(prev);
  expect(body()).toHaveLength(50);
  expect(JSON.parse(screen.getByLabelText(w.raw).textContent!).native_items).toEqual(records);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 });
}
it('deduplicates across the entire returned snapshot, not individually per page, and keeps ambiguous records raw',async()=>{
 const records=[row(0),...rows(51,1),row(0),null,...rows(2,52)];
 const {w,read,request}=open('en-US',records);
 await read(records);
 const nav=within(screen.getByRole('navigation',{name:w.nav}));
 expect(screen.getByText(w.range(1,50,53))).toBeTruthy();
 expect(screen.getByText('The native memory list could not be confirmed.')).toBeTruthy();
 expect(screen.queryByText(summary(0),{selector:'article summary'})).toBeNull();
 expect(screen.getByText(summary(1),{selector:'article summary'})).toBeTruthy();
 fireEvent.click(nav.getByRole('button',{name:w.next}));
 expect(body()).toHaveLength(3);
 expect(screen.getByText(w.range(51,53,53))).toBeTruthy();
 expect(screen.queryByText(summary(0),{selector:'article summary'})).toBeNull();
 expect(JSON.parse(screen.getByLabelText(w.raw).textContent!).native_items).toEqual(records);
 expect(request).toHaveBeenCalledTimes(1);
});
it('an explicit read of a shorter snapshot resets the visible page',async()=>{
 const {w,read,replace,request}=open('en-US',rows(101));
 await read(rows(101));
 const nav=within(screen.getByRole('navigation',{name:w.nav}));
 fireEvent.click(nav.getByRole('button',{name:w.next}));
 fireEvent.click(nav.getByRole('button',{name:w.next}));
 expect(screen.getByText(w.range(101,101,101))).toBeTruthy();
 replace(rows(55,1000));await read(rows(55,1000));
 expect(screen.getByText(w.range(1,50,55))).toBeTruthy();
 expect(screen.getByText(summary(1000),{selector:'article summary'})).toBeTruthy();
 expect(screen.queryByText(summary(1100),{selector:'article summary'})).toBeNull();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','getMemoryManagement']);
});
it('project changes discard old visible rows and the old page',async()=>{
 const {w,read,replace,request,view}=open('en-US',rows(101));
 await read(rows(101));
 fireEvent.click(within(screen.getByRole('navigation',{name:w.nav})).getByRole('button',{name:w.next}));
 expect(screen.getByText(w.range(51,100,101))).toBeTruthy();
 replace(rows(60,2000));
 view.rerender(<I18nProvider language="en-US"><ProjectMemory projectRoot="C:/synthetic-new-root"/></I18nProvider>);
 expect(screen.queryByRole('navigation',{name:w.nav})).toBeNull();
 expect(body()).toHaveLength(0);
 await read(rows(60,2000));
 expect(screen.getByText(w.range(1,50,60))).toBeTruthy();
 expect(screen.getByText(summary(2000),{selector:'article summary'})).toBeTruthy();
 expect(request.mock.calls.map(([,payload])=>payload.projectRoot)).toEqual([root,'C:/synthetic-new-root']);
});
it('small and empty inventories do not acquire unnecessary page controls',async()=>{
 const {w,read,replace}=open('en-US',rows(50));
 await read(rows(50));
 expect(body()).toHaveLength(50);
 expect(screen.queryByRole('navigation',{name:w.nav})).toBeNull();
 replace([]);await read([]);
 expect(body()).toHaveLength(0);
 expect(screen.queryByRole('navigation',{name:w.nav})).toBeNull();
});

it('changing page retires an open passive correction display and never reuses that selection after paging back',async()=>{
 const {w,read,request}=open('en-US',rows(55));
 await read(rows(55));
 const inspect=screen.getByRole('button',{name:'View last correction mem-0000'});
 fireEvent.click(inspect);
 expect(inspect.getAttribute('aria-expanded')).toBe('true');
 const nav=within(screen.getByRole('navigation',{name:w.nav}));
 fireEvent.click(nav.getByRole('button',{name:w.next}));
 expect(screen.queryByRole('button',{name:'View last correction mem-0000'})).toBeNull();
 fireEvent.click(nav.getByRole('button',{name:w.prev}));
 expect(screen.getByRole('button',{name:'View last correction mem-0000'}).getAttribute('aria-expanded')).toBe('false');
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
});
it('does not scan off-page IDs again on navigation; a new snapshot still validates every ID',async()=>{
  let visits=0;
  const tailId='synthetic-unseen-tail';
  const tail={...row(130),get id(){visits++;return tailId;}};
  const records=[...rows(130),tail];
  const {w,replace,request}=open('en-US',records);
  fireEvent.click(screen.getByRole('button',{name:w.read}));
  const nav=within(await screen.findByRole('navigation',{name:w.nav}));
  expect(visits).toBeGreaterThan(0);
  const visitsAfterRead=visits;
  fireEvent.click(nav.getByRole('button',{name:w.next}));
  expect(screen.getByText(w.range(51,100,131))).toBeTruthy();
  fireEvent.click(nav.getByRole('button',{name:w.prev}));
  expect(screen.getByText(w.range(1,50,131))).toBeTruthy();
  expect(visits).toBe(visitsAfterRead);
  expect(request).toHaveBeenCalledTimes(1);
  // A duplicate on a different page removes both rows on the fresh read.
  replace([{...row(0),id:tailId},...rows(129,1),tail]);
  fireEvent.click(screen.getByRole('button',{name:w.read}));
  expect(await screen.findByText(w.range(1,50,129))).toBeTruthy();
  expect(visits).toBeGreaterThan(visitsAfterRead);
  expect(screen.queryByText(tailId,{selector:'article summary',exact:false})).toBeNull();
  expect(request).toHaveBeenCalledTimes(2);
});
