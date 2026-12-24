// @vitest-environment jsdom
import {useState} from 'react';
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import type {WorkspaceState} from './types';

type Engine=NonNullable<WorkspaceState['context_engine']>;
const a='C:/synthetic-watcher-a',b='C:/synthetic-watcher-b';
const nativeWatcher=(project_root:string,status:'watching'|'error',error=''):NonNullable<Engine['watcher']>=>({
  project_root,status,error,enabled:status==='watching',backend:'ReadDirectoryChangesWatcher',
  revision:3,semantic_revision:0,manifest_sha256:null,operation:null,
});
const ready=(project:string,status:'watching'|'error',error='')=>({
  available:true,backend:'rust',ready:true,indexing:false,files:7,symbols:9,progress:100,
  automatic_retrieval:true,label:'Ready',revision:3,semantic_index:null,watcher:nativeWatcher(project,status,error),
});
const unavailable=(project:string,watchDiagnostic:string,structureDiagnostic:string)=>({
  available:true,backend:'rust',ready:false,error:structureDiagnostic,watcher:nativeWatcher(project,'error',watchDiagnostic),
});
const context=(engine:unknown)=>({type:'context.status',context_engine:engine});
function deferred<T>(){
  let resolve!:(value:T)=>void;
  const promise=new Promise<T>(done=>{resolve=done;});
  return {promise,resolve};
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
function setup(read:(root:string)=>Promise<unknown>){
  const request=vi.fn(async(action:string,{projectRoot}:{projectRoot:string})=>{
    if(projectRoot!==a&&projectRoot!==b)throw Error('Unexpected synthetic workspace');
    if(action==='getContextStatus')return read(projectRoot);
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,active:null,records:[],operations:[]}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:true}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:projectRoot,servers:[],runtime:{project_root:projectRoot,servers:[]}};
    throw Error('Unexpected synthetic action '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  const updates=vi.fn();
  function Page({project,previous}:{project:string;previous?:Engine}){
    const [engine,setEngine]=useState(previous);
    return <ContextEngineView projectRoot={project} engine={engine} draft={DEFAULT_CONTEXT_DRAFT}
      updateDraft={()=>{}} updateEngine={value=>{updates(value);setEngine(value);}}/>;
  }
  return {Page,request,updates,refresh:()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})),
    index:()=>within(screen.getByRole('heading',{name:'工作区索引'}).closest('section')!),
  };
}

it('does not expose a previous-project shared watcher diagnostic while a keyed workspace loads',async()=>{
  const lateA=deferred<unknown>(),scopeB=deferred<unknown>();
  const old='Synthetic watcher error for A only',fresh='Synthetic watcher error for B only';
  const h=setup(project=>project===a?lateA.promise:scopeB.promise);
  const view=render(<h.Page key={a} project={a} previous={ready(a,'error',old)}/>);
  expect(screen.getByText(old)).toBeTruthy();
  view.rerender(<h.Page key={b} project={b} previous={ready(a,'error',old)}/>);
  expect(screen.queryByText(old)).toBeNull();
  await act(async()=>{lateA.resolve(context(ready(a,'error',old)));});
  expect(screen.queryByText(old)).toBeNull();
  await act(async()=>{scopeB.resolve(context(ready(b,'error',fresh)));});
  expect(screen.getByText(fresh)).toBeTruthy();
  expect(h.request.mock.calls.filter(([name])=>name==='getContextStatus')).toEqual([
    ['getContextStatus',{projectRoot:a}],['getContextStatus',{projectRoot:b}],
  ]);
});

it('updates the independent watcher warning when the current structural status is unreadable',async()=>{
  const watcherError='Synthetic native watcher is unavailable for B';
  const structureError='Synthetic structural catalog cannot be read for B';
  let reply:unknown=ready(b,'watching');
  const h=setup(async()=>context(reply));
  render(<h.Page key={b} project={b}/>);
  expect(await screen.findByText(/正在监听文件变化/)).toBeTruthy();
  expect(h.index().getByText('文件',{selector:'dt'}).nextElementSibling?.textContent).toBe('7');
  reply=unavailable(b,watcherError,structureError);
  await act(async()=>{h.refresh();});
  expect(screen.getByText(structureError)).toBeTruthy();
  expect(screen.getByText(watcherError)).toBeTruthy();
  expect(screen.queryByText(/正在监听文件变化/)).toBeNull();
  expect(h.index().getByText('文件',{selector:'dt'}).nextElementSibling?.textContent).toBe('7');
  expect(h.index().getByText('正在显示上次确认的索引状态。')).toBeTruthy();
  expect((h.index().getByRole('checkbox') as HTMLInputElement).checked).toBe(true);
  expect(h.updates).toHaveBeenCalledTimes(1);
  await waitFor(()=>expect(h.request.mock.calls.filter(([action])=>action==='getContextStatus')).toHaveLength(2));
});

it('retains the ownerless native watcher lock diagnostic only from an explicit current-project read',async()=>{
  const nativeError='Context watcher state lock was poisoned.';
  const old={...ready(a,'watching'),watcher:{enabled:false,status:'error',error:nativeError}};
  const status=deferred<unknown>();
  const h=setup(()=>status.promise);
  // The real lock-error wire value omits the owner and other generated fields.
  const sharedWire:unknown=old;
  render(<h.Page key={b} project={b} previous={sharedWire as Engine}/>);
  expect(screen.queryByText(nativeError)).toBeNull();
  await act(async()=>{status.resolve(context({...ready(b,'watching'),watcher:old.watcher}));});
  expect(screen.getByText(nativeError)).toBeTruthy();
});
it.each(['diagnostic','no watcher'] as const)(
  'lets a newly delivered same-project shared snapshot supersede an older explicit status with %s',
  async mode=>{
    const watcherError='Earlier synthetic watcher failure for B';
    const structureError='Earlier structural read failed for B';
    const noWatcher={...ready(b,'watching'),watcher:undefined};
    const h=setup(async()=>context(mode==='diagnostic'?unavailable(b,watcherError,structureError):noWatcher));
    function Controlled(){
      const [engine,setEngine]=useState<Engine|undefined>();
      return <><button onClick={()=>setEngine(ready(b,'watching'))}>Deliver new shared status for B</button>
        <ContextEngineView projectRoot={b} engine={engine} draft={DEFAULT_CONTEXT_DRAFT}
          updateDraft={()=>{}} updateEngine={value=>{h.updates(value);setEngine(value);}}/></>;
    }
    render(<Controlled/>);
    if(mode==='diagnostic')await screen.findByText(watcherError);
    else await waitFor(()=>expect(h.updates).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole('button',{name:'Deliver new shared status for B'}));
    expect(screen.getByText(/正在监听文件变化/)).toBeTruthy();
    expect(screen.queryByText(watcherError)).toBeNull();
    expect(h.request.mock.calls.filter(([action])=>action==='getContextStatus')).toHaveLength(1);
  },
);

it('does not overlay a newer delivered shared status with a late explicit watcher failure from the replaced snapshot',async()=>{
  const response=deferred<unknown>();
  const h=setup(()=>response.promise);
  function Controlled(){
    const [engine,setEngine]=useState<Engine|undefined>();
    return <><button onClick={()=>setEngine(ready(b,'watching'))}>Deliver shared status before the pending receipt</button>
      <ContextEngineView projectRoot={b} engine={engine} draft={DEFAULT_CONTEXT_DRAFT}
        updateDraft={()=>{}} updateEngine={value=>{h.updates(value);setEngine(value);}}/></>;
  }
  render(<Controlled/>);
  await waitFor(()=>expect(h.request).toHaveBeenCalledWith('getContextStatus',{projectRoot:b}));
  fireEvent.click(screen.getByRole('button',{name:'Deliver shared status before the pending receipt'}));
  expect(screen.getByText(/正在监听文件变化/)).toBeTruthy();
  await act(async()=>response.resolve(context(unavailable(b,'Stale watcher failure for B','Synthetic structural read failed for B'))));
  expect(screen.getByText(/正在监听文件变化/)).toBeTruthy();
  expect(screen.queryByText('Stale watcher failure for B')).toBeNull();
  expect(h.updates).not.toHaveBeenCalled();
});

it('retains the committed same-project watcher while writing back a delayed structurally valid status',async()=>{
  const late=deferred<unknown>();
  const h=setup(()=>late.promise);
  function Controlled(){
    const [engine,setEngine]=useState<Engine|undefined>();
    return <><button onClick={()=>setEngine(ready(b,'watching'))}>Commit current shared watcher</button>
      <ContextEngineView projectRoot={b} engine={engine} draft={DEFAULT_CONTEXT_DRAFT}
        updateDraft={()=>{}} updateEngine={(value,resolveAgainstCurrent)=>{
          h.updates(value);
          setEngine(current=>resolveAgainstCurrent?resolveAgainstCurrent(current):value);
        }}/></>;
  }
  render(<Controlled/>);
  await waitFor(()=>expect(h.request).toHaveBeenCalledWith('getContextStatus',{projectRoot:b}));
  fireEvent.click(screen.getByRole('button',{name:'Commit current shared watcher'}));
  expect(screen.getByText(/正在监听文件变化/)).toBeTruthy();
  const obsolete='Structurally valid receipt reports an obsolete watcher failure for B';
  await act(async()=>late.resolve(context({...ready(b,'error',obsolete),files:8,symbols:11,revision:4})));
  expect(h.index().getByText('文件',{selector:'dt'}).nextElementSibling?.textContent).toBe('8');
  expect(h.index().getByText('符号',{selector:'dt'}).nextElementSibling?.textContent).toBe('11');
  expect(screen.getByText(/正在监听文件变化/)).toBeTruthy();
  expect(screen.queryByText(obsolete)).toBeNull();
  expect(h.updates).toHaveBeenCalledTimes(1);
  expect(h.request.mock.calls.filter(([action])=>action==='getContextStatus')).toHaveLength(1);
});
