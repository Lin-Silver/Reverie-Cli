// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(()=>{cleanup();vi.restoreAllMocks();});
const root='C:/synthetic-large-raw';
const labels={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',expand:/原始记忆快照/,nav:'原生记忆分页',next:'下一页',prev:'上一页'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',expand:/Raw memory snapshot/,nav:'Native memory pages',next:'Next page',prev:'Previous page'}
} as const;
const rows=(count:number)=>Array.from({length:count},(_,i)=>({id:'synthetic-'+i,scope:'project',status:'active',version:1,content:'Synthetic record '+i,tags:[]}));
const base=(native_items:unknown[]=[])=>({native_revision:3,native_items,legacy:{records:[]},linked_events:{},retained_event_links:[],native_payloads_returned_as_stored:true,native_model_projection_applied:false});
async function open(language:UiLanguage,snapshot:Record<string,unknown>,available=true){
 const w=labels[language];let current=snapshot;
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement')throw Error('Only synthetic management read permitted');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:p.projectRoot,native_available:available,snapshot:current}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const view=render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 async function read(){
  fireEvent.click(screen.getByRole('button',{name:w.read}));
  return await screen.findByText(w.expand,{selector:'summary'});
 }
 const summary=await read();
 return {request,view,w,summary,read,replace:(next:Record<string,unknown>)=>{current=next;}};
}
for(const language of ['zh-CN','en-US'] as const){
 it(language+' does not serialize or render large raw JSON until explicit expansion; then reuses the complete raw text across pages and toggles',async()=>{
  const snapshot=base(rows(123));let count=0;
  const stringify=JSON.stringify;
  vi.spyOn(JSON,'stringify').mockImplementation(((value:unknown,...args:unknown[])=>{
   if(value===snapshot)count++;
   return Reflect.apply(stringify,JSON,[value,...args]) as string;
  }) as typeof JSON.stringify);
  const {w,summary,request}=await open(language,snapshot);
  expect((summary.parentElement as HTMLDetailsElement).open).toBe(false);
  expect(screen.queryByLabelText(w.raw)).toBeNull();
  expect(count).toBe(0);
  const pager=within(screen.getByRole('navigation',{name:w.nav}));
  fireEvent.click(pager.getByRole('button',{name:w.next}));
  expect(count).toBe(0);
  fireEvent.click(summary);
  const raw=await screen.findByLabelText(w.raw);
  expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
  expect(count).toBe(1);
  fireEvent.click(pager.getByRole('button',{name:w.next}));
  expect(screen.getByLabelText(w.raw)).toBe(raw);
  expect(count).toBe(1);
  fireEvent.click(summary);
  await waitFor(()=>expect(screen.queryByLabelText(w.raw)).toBeNull());
  fireEvent.click(pager.getByRole('button',{name:w.prev}));
  expect(screen.queryByLabelText(w.raw)).toBeNull();
  fireEvent.click(summary);
  expect(JSON.parse((await screen.findByLabelText(w.raw)).textContent!)).toEqual(snapshot);
  expect(count).toBe(1);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 });
}
it('keeps a small raw snapshot expanded initially and restores the complete text on explicit reopen',async()=>{
 const snapshot=base(rows(2));
 const {w,summary,request}=await open('en-US',snapshot);
 expect((summary.parentElement as HTMLDetailsElement).open).toBe(true);
 expect(JSON.parse(screen.getByLabelText(w.raw).textContent!)).toEqual(snapshot);
 fireEvent.click(summary);
 await waitFor(()=>expect(screen.queryByLabelText(w.raw)).toBeNull());
 fireEvent.click(summary);
 expect(JSON.parse((await screen.findByLabelText(w.raw)).textContent!)).toEqual(snapshot);
 expect(request).toHaveBeenCalledTimes(1);
});
const evidence=Object.fromEntries(Array.from({length:51},(_,i)=>['synthetic-event-'+i,{id:'synthetic-event-'+i}]));
it.each([
 {...base(),legacy:{records:rows(51)}},
 {...base(),linked_events:evidence},
 {...base(),retained_event_links:Array.from({length:51},(_,i)=>({event_id:'synthetic-'+i}))}
])('folds large legacy or source evidence even when no native page is needed',async snapshot=>{
 const {w,summary,request}=await open('en-US',snapshot);
 expect((summary.parentElement as HTMLDetailsElement).open).toBe(false);
 expect(screen.queryByRole('navigation',{name:w.nav})).toBeNull();
 expect(screen.queryByLabelText(w.raw)).toBeNull();
 fireEvent.click(summary);
 expect(JSON.parse((await screen.findByLabelText(w.raw)).textContent!)).toEqual(snapshot);
 expect(request).toHaveBeenCalledTimes(1);
});
it('explicit re-read does not carry old expand state or text into a new snapshot',async()=>{
 const snapshot=base(rows(80)),other=base(rows(81));
 const {w,summary,read,replace,request}=await open('en-US',snapshot);
 fireEvent.click(summary);
 expect(JSON.parse((await screen.findByLabelText(w.raw)).textContent!)).toEqual(snapshot);
 replace(other);
 const next=await read();
 expect((next.parentElement as HTMLDetailsElement).open).toBe(false);
 expect(screen.queryByLabelText(w.raw)).toBeNull();
 fireEvent.click(next);
 expect(JSON.parse((await screen.findByLabelText(w.raw)).textContent!)).toEqual(other);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','getMemoryManagement']);
});
