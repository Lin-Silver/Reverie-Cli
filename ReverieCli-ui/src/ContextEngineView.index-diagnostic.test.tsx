// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import type {WorkspaceState} from './types';

afterEach(cleanup);
const a='C:/synthetic-index-diagnostic-a',b='C:/synthetic-index-diagnostic-b';
const structuralError='Synthetic structural catalog could not be read.';
const obsoleteError='Synthetic obsolete structural catalog read.';
const inventoryError='Synthetic independent inventory read failed.';
type Status=NonNullable<WorkspaceState['context_engine']>;
const good=(files:number)=>({ready:true,indexing:false,revision:3,files,symbols:files*2,backend:'rust',available:true,label:'Ready'});
const nativeFailure=(error:string)=>({ready:false,available:true,backend:'rust',error});
const empty={ready:false,indexing:false,files:0,symbols:0,backend:'rust',available:true,label:'On demand',progress:0};
const validInventory={type:'context.resources',semantic:{status:'resource_not_installed',models:{},records:[],operations:[],inventory_errors:[]}};
const section=()=>screen.getByRole('heading',{name:'工作区索引'}).closest('section')!;
const fileCount=()=>within(section()).getByText('文件',{selector:'dt'}).nextElementSibling?.textContent;
const refresh=()=>screen.getByRole('button',{name:'刷新'});
function model(projectRoot:string,initial?:Status,writes?:unknown[]){
  return <Page projectRoot={projectRoot} initial={initial} writes={writes}/>;
}
function Page({projectRoot,initial,writes}:{projectRoot:string;initial?:Status;writes?:unknown[]}){
  const [engine,setEngine]=useState<Status|undefined>(initial);
  return <ContextEngineView projectRoot={projectRoot} engine={engine} draft={{...DEFAULT_CONTEXT_DRAFT}}
    updateDraft={()=>{}} updateEngine={next=>{writes?.push(next);setEngine(next);}}/>;
}
function deferred<T>(){
  let resolve!:(value:T)=>void;
  const promise=new Promise<T>(r=>{resolve=r;});
  return {promise,resolve};
}
function install(status:(root:string)=>unknown,inventory:()=>unknown=()=>validInventory){
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    const root=String(payload.projectRoot);
    if(root!==a&&root!==b)throw Error('Unexpected fixture owner.');
    if(action==='getContextStatus')return {type:'context.status',context_engine:await status(root)};
    if(action==='getSemanticResources')return inventory();
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:true}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root}};
    throw Error('Unexpected mutation or fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  return request;
}

it('reports a failed structural status in the successful envelope and keeps only the last confirmed measurements',async ()=>{
  let status:unknown=good(9),inventoryUnavailable=false;
  const writes:unknown[]=[];
  const request=install(()=>status,()=>{if(inventoryUnavailable)throw Error(inventoryError);return validInventory;});
  render(model(a,undefined,writes));
  await within(section()).findByText('已建立索引');
  expect(fileCount()).toBe('9');
  status=nativeFailure(structuralError);inventoryUnavailable=true;
  await act(async()=>fireEvent.click(refresh()));
  expect(screen.getByText(structuralError)).toBeTruthy();
  expect(screen.getByText(inventoryError)).toBeTruthy();
  expect(within(section()).getByText('正在显示上次确认的索引状态。')).toBeTruthy();
  expect(within(section()).queryByText('尚未索引')).toBeNull();
  expect(fileCount()).toBe('9');
  expect(writes).not.toContain(status);
  status=empty;
  await act(async()=>fireEvent.click(refresh()));
  expect(screen.queryByText(structuralError)).toBeNull();
  expect(screen.getByText(inventoryError)).toBeTruthy();
  expect(within(section()).getByText('尚未索引')).toBeTruthy();
  expect(fileCount()).toBe('0');
  expect(request.mock.calls.every(([action])=>['getContextStatus','getSemanticResources','listSettings','getLspStatus'].includes(action))).toBe(true);
});

it('shows an initial native structural error once without making it look like an unindexed project',async ()=>{
  const broken=nativeFailure(structuralError);
  install(()=>broken);
  render(model(a,broken as unknown as Status));
  await act(async()=>{});
  expect(screen.getAllByText(structuralError)).toHaveLength(1);
  expect(within(section()).getByText('索引状态未知。')).toBeTruthy();
  expect(within(section()).queryByText('尚未索引')).toBeNull();
  expect(fileCount()).toBe('—');
});

it('ignores a late successful envelope containing only another project’s structural error',async ()=>{
  const old=deferred<unknown>();
  const request=install(root=>root===a?old.promise:good(4));
  const current=render(model(a));
  expect(request).toHaveBeenCalledWith('getContextStatus',{projectRoot:a});
  current.rerender(model(b));
  await within(section()).findByText('已建立索引');
  expect(fileCount()).toBe('4');
  await act(async()=>old.resolve(nativeFailure(obsoleteError)));
  expect(screen.queryByText(obsoleteError)).toBeNull();
  expect(within(section()).queryByText('正在显示上次确认的索引状态。')).toBeNull();
  expect(fileCount()).toBe('4');
});
