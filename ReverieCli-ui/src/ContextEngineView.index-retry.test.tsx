// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import type {WorkspaceState} from './types';

afterEach(cleanup);

const root='C:/synthetic-structural-retry';
const cancelled='Context operation cancelled: Context indexing cancelled.';
const failed='Synthetic index scan failed.';
const statusFailure='Synthetic context status read unavailable.';
const inventoryFailure='Synthetic inventory read unavailable.';
type Reply=Record<string,unknown>;
type Engine=NonNullable<WorkspaceState['context_engine']>;
const engine=(files:number)=>({ready:true,revision:3,files,symbols:1}) as Engine;
const context=(files:number)=>({type:'context.status',context_engine:engine(files)});
const operations=(id:string|null,projectRoot=root)=>id?[{operation_id:id,project_root:projectRoot,action:'indexWorkspace',phase:'structure',completed:0,total:0}]:[];
const inventory=(id:string|null,projectRoot=root)=>({type:'context.resources',semantic:{status:'resource_not_installed',revision:1,records:[],models:{},inventory_errors:[],operations:operations(id,projectRoot)}});
const index=()=>screen.getByRole('button',{name:'更新结构索引'}) as HTMLButtonElement;
const stop=()=>screen.getByRole('button',{name:'停止'});
const refresh=()=>screen.getByRole('button',{name:'刷新'});
function Page({projectRoot}:{projectRoot:string}){
  const [current,setEngine]=useState<Engine>();
  return <ContextEngineView projectRoot={projectRoot} engine={current} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={setEngine}/>;
}
function setup(){
  let original:{id:string,resolve:(reply:Reply)=>void,reject:(error:Error)=>void}|null=null;
  let statusError='',inventoryError='',externalJob:string|null=null,files=1;
  const observations:Array<string|null>=[];
  const request=vi.fn(async(action:string,payload:Reply)=>{
    if(payload.projectRoot!==root)throw Error('Incorrect fixture root for '+action);
    if(action==='getSemanticResources'){
      if(inventoryError)throw Error(inventoryError);
      const active=original?.id??externalJob;
      observations.push(active);
      return inventory(active);
    }
    if(action==='getContextStatus'){
      if(statusError)throw Error(statusError);
      return context(files);
    }
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}};
    if(action==='indexWorkspace'){
      if(original||externalJob)throw Error('Unexpected indexing request while a native job is active.');
      return new Promise<Reply>((resolve,reject)=>{original={id:String(payload.operationId),resolve,reject};});
    }
    if(action==='stopContextOperation'){
      if(!original||payload.operationId!==original.id)throw Error('Stop did not target the actual scoped job.');
      return {type:'context.control',operation_id:original.id,state:'stopping'};
    }
    throw Error('Unexpected fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  render(<Page projectRoot={root}/>);
  function settle(error?:string){
    if(!original)throw Error('Synthetic operation absent before terminal.');
    const job=original;original=null; // The real Host releases the entry before responding.
    if(error)job.reject(Error(error));
    else job.resolve({type:'workspace.indexed',operation_id:job.id,result:{indexed:0,revision:3},
      workspace:{project_root:root,index_ready:true,context_engine:engine(files)}});
  }
  return {request,settle,observations,
    ids:()=>request.mock.calls.filter(([action])=>action==='indexWorkspace').map(([,payload])=>payload.operationId),
    readStatus:(error:string)=>{statusError=error;},readInventory:(error:string)=>{inventoryError=error;},
    external:(id:string|null)=>{externalJob=id;},setFiles:(value:number)=>{files=value;}};
}

it.each([{name:'a scan failure',reason:failed,stop:false},{name:'explicit cancellation',reason:cancelled,stop:true}])('can retry after $name despite an independent status read failure',async terminal=>{
  const h=setup();await screen.findByText('已建立索引');
  fireEvent.click(index());const [a]=h.ids();
  await act(async()=>fireEvent.click(refresh()));
  expect(h.observations.at(-1)).toBe(a);
  if(terminal.stop){
    await act(async()=>fireEvent.click(stop()));
    expect(h.request).toHaveBeenCalledWith('stopContextOperation',{projectRoot:root,operationId:a});
    expect(index().disabled).toBe(true);
    expect(screen.queryByText('操作完成',{exact:true})).toBeNull();
  }
  h.readStatus(statusFailure);
  await act(async()=>h.settle(terminal.reason));
  expect(h.observations.at(-1)).toBeNull();
  expect(screen.getByText(statusFailure)).toBeTruthy();
  expect(screen.getByText(terminal.reason)).toBeTruthy();
  expect(screen.getByText('已建立索引')).toBeTruthy();
  expect(screen.queryByText('操作完成',{exact:true})).toBeNull();
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
  expect(index().disabled).toBe(false);
  expect(h.ids()).toEqual([a]); // No automatic retry.
  fireEvent.click(index());const [first,b]=h.ids();
  expect(first).toBe(a);expect(typeof b).toBe('string');expect(b).not.toBe(a);
  expect(screen.queryByText(terminal.reason)).toBeNull();
  await act(async()=>h.settle());
  expect(screen.getByText('操作完成',{exact:true})).toBeTruthy();
  expect(index().disabled).toBe(false);
});

it('retains a real native job when the status side fails, then releases only on authoritative inventory',async ()=>{
  const h=setup();await screen.findByText('已建立索引');
  h.external('foreign-to-this-renderer-job');h.readStatus(statusFailure);
  await act(async()=>fireEvent.click(refresh()));
  expect(h.observations.at(-1)).toBe('foreign-to-this-renderer-job');
  expect(screen.getByText(statusFailure)).toBeTruthy();
  expect(stop()).toBeTruthy();
  expect(index().disabled).toBe(true);
  fireEvent.click(index());expect(h.ids()).toEqual([]);
  h.external(null);
  await act(async()=>fireEvent.click(refresh()));
  expect(h.observations.at(-1)).toBeNull();
  expect(screen.getByText(statusFailure)).toBeTruthy();
  expect(index().disabled).toBe(false);
});

it('keeps the last known job on inventory failure but independently updates status and the exact read error',async ()=>{
  const h=setup();await screen.findByText('已建立索引');
  h.external('native-job');
  await act(async()=>fireEvent.click(refresh()));
  expect(index().disabled).toBe(true);
  h.external(null);h.setFiles(27);h.readInventory(inventoryFailure);
  await act(async()=>fireEvent.click(refresh()));
  expect(screen.getByText(inventoryFailure)).toBeTruthy();
  expect(screen.getByText('27',{exact:true}).tagName).toBe('DD');
  expect(index().disabled).toBe(true);
  fireEvent.click(index());expect(h.ids()).toEqual([]);
  h.readStatus(statusFailure);
  await act(async()=>fireEvent.click(refresh()));
  expect(screen.getByText(inventoryFailure)).toBeTruthy();
  expect(screen.getByText(statusFailure)).toBeTruthy();
  h.readInventory('');
  await act(async()=>fireEvent.click(refresh()));
  expect(screen.queryByText(inventoryFailure)).toBeNull();
  expect(screen.getByText(statusFailure)).toBeTruthy();
  expect(screen.getByText('27',{exact:true}).tagName).toBe('DD');
  expect(index().disabled).toBe(false);
});

function deferred<T>(){
  let resolve!:(value:T)=>void,reject!:(error:Error)=>void;
  const promise=new Promise<T>((r,j)=>{resolve=r;reject=j;});
  return {promise,resolve,reject};
}
it.each(['success','failure'] as const)('ignores a foreign project inventory %s and an opposite late status result',async outcome=>{
  const a='C:/synthetic-context-a',b='C:/synthetic-context-b';
  const incomingInventory=deferred<Reply>(),incomingStatus=deferred<Reply>();
  const currentStatusError='Current project status failed.';
  const request=vi.fn(async(action:string,payload:Reply)=>{
    if(action==='getSemanticResources')return payload.projectRoot===a?incomingInventory.promise:inventory(null,b);
    if(action==='getContextStatus'){
      if(payload.projectRoot===a)return incomingStatus.promise;
      throw Error(currentStatusError);
    }
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:payload.projectRoot,servers:[],runtime:{project_root:payload.projectRoot,servers:[]}};
    throw Error('Unexpected fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  const screenRoot=render(<Page projectRoot={a}/>);
  await waitFor(()=>expect(request).toHaveBeenCalledWith('getSemanticResources',{projectRoot:a}));
  screenRoot.rerender(<Page projectRoot={b}/>);
  await screen.findByText(currentStatusError);
  await act(async()=>{
    if(outcome==='success'){
      const foreign=inventory('late-foreign-job',a);
      incomingInventory.resolve({...foreign,semantic:{...foreign.semantic,models:{effective_device:'obsolete-only-device'}}});
      incomingStatus.reject(Error('Obsolete project status failure.'));
    }else{
      incomingInventory.reject(Error('Obsolete project inventory failure.'));
      incomingStatus.resolve(context(77));
    }
  });
  expect(screen.queryByText('77',{exact:true})).toBeNull();
  expect(screen.queryByText(/Obsolete project/)).toBeNull();
  expect(screen.queryByText(/obsolete-only-device/)).toBeNull();
  expect(screen.getByText(currentStatusError)).toBeTruthy();
  expect(index().disabled).toBe(false);
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
});


it("does not let a previous Stop rejection suppress or mislabel a new job after returning to its project",async()=>{
  const a="C:/synthetic-stop-owner-a",b="C:/synthetic-stop-owner-b";
  const first=deferred<Reply>(),second=deferred<Reply>(),lateStop=deferred<Reply>(),currentStop=deferred<Reply>();
  const active=new Map<string,string>();const jobIds:string[]=[];const stops:Reply[]=[];
  const request=vi.fn(async(action:string,payload:Reply)=>{
    const target=String(payload.projectRoot);
    if(target!==a&&target!==b)throw Error("Unexpected synthetic workspace");
    if(action==="getSemanticResources")return inventory(active.get(target)??null,target);
    if(action==="getContextStatus")return context(target===a?7:12);
    if(action==="listSettings")return {type:"settings",settings:{items:[{key:"auto_index",value:false}]}};
    if(action==="getLspStatus")return {type:"lsp.status",project_root:target,servers:[],runtime:{project_root:target,servers:[]}};
    if(action==="indexWorkspace"&&target===a){
      const id=String(payload.operationId);
      if(active.has(a)||jobIds.length>1)throw Error("Unexpected synthetic index request");
      active.set(a,id);jobIds.push(id);
      return jobIds.length===1?first.promise:second.promise;
    }
    if(action==="stopContextOperation"){
      if(!active.has(target)||active.get(target)!==payload.operationId)throw Error("Stop targeted the wrong synthetic workspace or operation");
      stops.push(payload);
      return stops.length===1?lateStop.promise:currentStop.promise;
    }
    throw Error("Unexpected synthetic action "+action);
  });
  window.reverie={platform:"win32",request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  // The real App remounts ContextEngineView on a project switch, not on every visit to a job.
  const page=render(<Page key={a} projectRoot={a}/>);
  await screen.findByText("已建立索引");
  fireEvent.click(index());
  await waitFor(()=>expect(jobIds).toHaveLength(1));
  page.rerender(<Page key={b} projectRoot={b}/>);
  await waitFor(()=>expect(screen.getByText("12",{exact:true}).tagName).toBe("DD"));
  expect(screen.queryByRole("button",{name:"停止"})).toBeNull();
  page.rerender(<Page key={a} projectRoot={a}/>);
  await screen.findByRole("button",{name:"停止"});
  fireEvent.click(stop());
  expect(stops).toEqual([{projectRoot:a,operationId:jobIds[0]}]);

  await act(async()=>{
    active.delete(a);
    first.resolve({type:"workspace.indexed",operation_id:jobIds[0],result:{backend:"rust",revision:3},workspace:{project_root:a,index_ready:true,context_engine:engine(7)}});
    fireEvent.click(refresh());
  });
  expect(index().disabled).toBe(false);
  fireEvent.click(index());
  await waitFor(()=>expect(jobIds).toHaveLength(2));
  expect(jobIds[1]).not.toBe(jobIds[0]);
  await act(async()=>lateStop.reject(Error("Obsolete stop receipt: the first operation is no longer active.")));
  expect(screen.queryByText(/Obsolete stop receipt/)).toBeNull();
  expect(index().disabled).toBe(true);
  expect(screen.queryByRole("button",{name:"停止"})).toBeTruthy();

  // Don't suppress a real cancellation error when it belongs to the current job.
  fireEvent.click(stop());
  expect(stops).toEqual([{projectRoot:a,operationId:jobIds[0]},{projectRoot:a,operationId:jobIds[1]}]);
  await act(async()=>currentStop.reject(Error("Current stop request failed.")));
  expect(screen.getByRole("alert").textContent).toContain("Current stop request failed.");
  await act(async()=>{
    active.delete(a);
    second.resolve({type:"workspace.indexed",operation_id:jobIds[1],result:{backend:"rust",revision:3},workspace:{project_root:a,index_ready:true,context_engine:engine(7)}});
  });
});
