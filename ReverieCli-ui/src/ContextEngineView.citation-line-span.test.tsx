// @vitest-environment jsdom
import {cleanup,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider,type UiLanguage} from './i18n';
import type {WorkspaceState} from './types';

const root='fixture/citation-line-span';
const warning='Returned text does not match the reported source line range or exceeds 72 lines.';
const zhWarning='返回文本的行数与报告的原文范围不一致，或超出 72 行。';
const workspace={backend:'rust',available:true,ready:true,indexing:false,revision:7,files:3,symbols:5,
  progress:100,label:'Ready',automatic_retrieval:true};
const digest='a'.repeat(64);
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
function hit(file:string,start:number,end:number,content:string) {
  return {file_path:file,start_line:start,end_line:end,content,content_hash:digest,revision:7,sources:['lexical']};
}
async function mount(rows:ReturnType<typeof hit>[],rust:boolean) {
  const request=vi.fn(async(action:string,payload:{projectRoot?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected synthetic project');
    if(action==='getContextStatus')return {type:'context.status',context_engine:{...workspace,backend:rust?'rust':'legacy'}};
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,
      revision:0,active:null,models:{},records:[],operations:[],inventory_errors:[],error:''}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    throw Error('Forbidden action in retained display test: '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness({language}:{language:UiLanguage}){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'frozen excerpt',strategy:'basic',
      results:rows,resultsScope:JSON.stringify([root,'frozen excerpt','basic']),resultsRevisionKind:rust?'rust-workspace':undefined});
    const [engine,setEngine]=useState<WorkspaceState['context_engine']>();
    return <I18nProvider language={language}><ContextEngineView projectRoot={root} engine={engine} draft={draft} updateDraft={setDraft}
      updateEngine={(next,resolve)=>setEngine(current=>resolve?resolve(current):next)}/></I18nProvider>;
  }
  const view=render(<Harness language="en-US"/>);
  await screen.findByText('Indexed');
  const card=(label:string)=>within(screen.getByText(label,{exact:true}).closest('details')!);
  return {view,card,request,rerenderZh:()=>view.rerender(<Harness language="zh-CN"/>),queries:()=>request.mock.calls.filter(([action])=>action==='queryContext').length};
}

it('preserves the native excerpt and marks line-count contradictions separately from confirmed metadata',async()=>{
  const long=Array.from({length:73},(_,i)=>'line '+i).join('\n');
  const f=await mount([
    hit('short.md',4,9,'Original line only'),
    hit('over-limit.md',1,73,long),
    hit('row.md',12,12,'Exact row'),
    hit('blank-tail.md',3,4,'Heading\n'),
    hit('term-tail.md',3,3,'Heading\n'),
    hit('crlf.md',10,11,'One\r\nTwo\r\n'),
    hit('max.md',1,72,Array.from({length:72},(_,i)=>'row '+i).join('\n')),
  ],true);
  for(const name of ['short.md:4–9','over-limit.md:1–73']){
    const card=f.card(name);
    expect(card.getByText(warning)).toBeTruthy();
    expect(card.getByText(digest)).toBeTruthy();
    expect(card.getByText(/Index revision #7/)).toBeTruthy();
  }
  expect(f.card('short.md:4–9').getByText('Original line only')).toBeTruthy();
  for(const name of ['row.md:12–12','blank-tail.md:3–4','term-tail.md:3–3','crlf.md:10–11','max.md:1–72']){
    expect(f.card(name).queryByText(warning)).toBeNull();
  }
  const before=f.request.mock.calls.length;
  f.rerenderZh();
  expect(f.card('short.md:4–9').getByText(zhWarning)).toBeTruthy();
  expect(f.card('row.md:12–12').queryByText(zhWarning)).toBeNull();
  expect(f.request.mock.calls.length).toBe(before);
  expect(f.queries()).toBe(0);
});

it('keeps legacy snippets and invalid numeric coordinates under their existing distinct contracts',async()=>{
  const legacy=await mount([hit('legacy.md',4,9,'Legacy excerpt')],false);
  expect(legacy.card('legacy.md:4–9').queryByText(warning)).toBeNull();
  expect(legacy.card('legacy.md:4–9').getByText('Legacy excerpt')).toBeTruthy();
  expect(legacy.queries()).toBe(0);
  legacy.view.unmount();
  const rust=await mount([hit('invalid.md',0,9,'Original malformed-range excerpt')],true);
  const invalid=rust.card('invalid.md');
  expect(invalid.getByText('Source line range unavailable.')).toBeTruthy();
  expect(invalid.queryByText(warning)).toBeNull();
  expect(invalid.getByText('Original malformed-range excerpt')).toBeTruthy();
  expect(rust.queries()).toBe(0);
});


it.each([true,false])('distinguishes empty and whitespace-only returned bodies from missing citations, preserving the original text (Rust=%s)',async rust=>{
  const blank=' \t\r\n  ', ordinary=' \t🌊\n', nonbreaking='\u00a0', marker='\u200b';
  const f=await mount([hit('empty.md',2,2,''),hit('blanks.md',3,4,blank),hit('body.md',5,5,ordinary),
    hit('space.md',7,7,nonbreaking),hit('marker.md',8,8,marker)],rust);
  function body(label:string){return screen.getByText(label,{exact:true}).closest('details')?.querySelector('pre')?.textContent;}
  for(const [label,text] of [['empty.md:2–2',''],['blanks.md:3–4',blank],['body.md:5–5',ordinary],['space.md:7–7',nonbreaking],['marker.md:8–8',marker]]){
    expect(body(label)).toBe(text);
  }
  expect(f.card('empty.md:2–2').getByText('The returned excerpt is empty.')).toBeTruthy();
  expect(f.card('blanks.md:3–4').getByText('The returned excerpt contains only spaces, tabs, or line breaks.')).toBeTruthy();
  for(const label of ['body.md:5–5','space.md:7–7','marker.md:8–8']){
    expect(f.card(label).queryByText(/The returned excerpt /)).toBeNull();
  }
  expect(screen.queryByText('No workspace evidence was returned.')).toBeNull();
  const before=f.request.mock.calls.length;
  f.rerenderZh();
  expect(f.card('empty.md:2–2').getByText('返回的引文正文为空。')).toBeTruthy();
  expect(f.card('blanks.md:3–4').getByText('返回的引文正文仅含空格、制表符或换行。')).toBeTruthy();
  expect(body('blanks.md:3–4')).toBe(blank);
  expect(f.request.mock.calls.length).toBe(before);
  expect(f.queries()).toBe(0);
});
