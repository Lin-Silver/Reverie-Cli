// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import {I18nProvider,type UiLanguage} from './i18n';
import type {WorkspaceState} from './types';

afterEach(cleanup);
const root='C:/synthetic-index-status-snapshot';
type Status=NonNullable<WorkspaceState['context_engine']>;
const complete=(files:number,ready=true)=>({available:true,backend:'rust',ready,indexing:false,revision:ready?6:0,files,symbols:files*2,label:ready?'Ready':'Not indexed'});
// Rust lib.rs::context_status builds this exact envelope only when its locked
// engine's readonly structural snapshot could not be produced.
const placeholder={available:true,backend:'rust',ready:false,indexing:true,files:0,symbols:0,label:'Indexing'};
const onDemand={available:true,backend:'rust',ready:false,indexing:false,files:0,symbols:0,progress:0,label:'On demand',automatic_retrieval:true};
const inventory={type:'context.resources',semantic:{status:'resource_not_installed',revision:1,models:{},records:[],operations:[],inventory_errors:[]}};
function setup(initial:unknown,language:UiLanguage='zh-CN'){
  let status=initial;
  let resolveAction:((value:Record<string,unknown>)=>void)|undefined;
  const writes:unknown[]=[];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root)throw Error('Unexpected fixture project');
    if(action==='getSemanticResources')return inventory;
    if(action==='getContextStatus')return {type:'context.status',context_engine:status};
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='indexWorkspace'||action==='queryContext')return new Promise<Record<string,unknown>>(resolve=>{resolveAction=resolve;});
    throw Error('Unexpected fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  function Page(){
    const [engine,setEngine]=useState<Status>(),[draft,setDraft]=useState({...DEFAULT_CONTEXT_DRAFT,query:'synthetic query'});
    return <I18nProvider language={language}><ContextEngineView projectRoot={root} engine={engine} draft={draft}
      updateDraft={setDraft} updateEngine={next=>{writes.push(next);setEngine(next);}}/></I18nProvider>;
  }
  render(<Page/>);
  const section=()=>screen.getByRole('heading',{name:language==='en-US'?'Workspace index':'工作区索引'}).closest('section')!;
  const count=(field:string)=>within(section()).getByText(field,{selector:'dt'}).nextElementSibling?.textContent;
  const refresh=async(value:unknown)=>{status=value;await act(async()=>fireEvent.click(screen.getByRole('button',{name:language==='en-US'?'Refresh':'刷新'})));};
  return {request,refresh,count,section,writes,finish(action:'indexWorkspace'|'queryContext',end:unknown){
    if(!resolveAction)throw Error('Synthetic action has not started');
    status=end;
    if(action==='queryContext')resolveAction({type:'context.results',results:[],context_engine:end});
    else resolveAction({type:'workspace.indexed',result:{indexed:0},workspace:{context_engine:end}});
  }};
}

it.each([
  {action:'indexWorkspace',label:'更新结构索引'},
  {action:'queryContext',label:'检索'},
] as const)('names the last confirmed nonzero counts during a held $action when the status has only placeholder zeros',async ({action,label})=>{
  const h=setup(complete(7));
  await within(h.section()).findByText('已建立索引');
  expect(h.count('文件')).toBe('7');
  fireEvent.click(screen.getByRole('button',{name:label}));
  expect(h.request).toHaveBeenCalledWith(action,expect.objectContaining({projectRoot:root,operationId:expect.any(String)}));
  await h.refresh(placeholder);
  expect(h.count('文件')).toBe('7');
  expect(h.count('符号')).toBe('14');
  expect(within(h.section()).getByText('正在显示上次确认的索引状态。')).toBeTruthy();
  expect(within(h.section()).queryByText('尚未索引')).toBeNull();
  expect(h.writes.some((record)=>record===placeholder)).toBe(false);
  await act(async()=>h.finish(action,complete(8)));
  expect(h.count('文件')).toBe('8');
  expect(within(h.section()).queryByText('正在显示上次确认的索引状态。')).toBeNull();
});

it('does not show zeros on the first unresolved English snapshot; an authoritative empty read still shows zero',async ()=>{
  const h=setup(placeholder,'en-US');
  await within(h.section()).findByText('Index status unknown.');
  expect(h.count('files')).toBe('—');
  expect(h.count('symbols')).toBe('—');
  expect(within(h.section()).queryByText('Not indexed')).toBeNull();
  await h.refresh(complete(0));
  expect(h.count('files')).toBe('0');
  expect(within(h.section()).getByText('Indexed')).toBeTruthy();
  expect(within(h.section()).queryByText('Index status unknown.')).toBeNull();
});

it.each([
  {name:'authoritative indexed snapshot while the structural job runs',status:{...complete(0),indexing:true,label:'Indexing'},readout:'已建立索引'},
  {name:'ordinary on-demand empty state without a revision yet',status:onDemand,readout:'尚未索引'},
])('keeps a real zero for $name',async ({status,readout})=>{
  const h=setup(status);
  await act(async()=>{});
  expect(within(h.section()).getByText(readout)).toBeTruthy();
  expect(h.count('文件')).toBe('0');
  expect(within(h.section()).queryByText('正在显示上次确认的索引状态。')).toBeNull();
  expect(h.writes).toContain(status);
});
