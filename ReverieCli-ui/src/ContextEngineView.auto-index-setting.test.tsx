// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';

afterEach(cleanup);
const root='C:/synthetic-auto-index-setting';
const readError='Synthetic settings read failed.';
const saveError='Synthetic settings write failed.';
const missing='无法读取自动索引设置。';
const unknown='自动索引设置未知。';
const list=(value:unknown)=>({type:'settings',settings:{items:value===undefined?[]:[{key:'auto_index',value}]}});
const acknowledged=(value:unknown)=>({type:'setting.updated',success:true,message:'Setting updated.',settings:list(value).settings});
const control=()=>screen.getByRole('checkbox',{name:'自动更新索引'}) as HTMLInputElement;
const refresh=()=>screen.getByRole('button',{name:'刷新'});
function deferred<T>(){
  let resolve!:(value:T)=>void,reject!:(error:Error)=>void;
  const promise=new Promise<T>((r,j)=>{resolve=r;reject=j;});
  return {promise,resolve,reject};
}
function setup(initial:()=>unknown=()=>list(true)){
  let read=initial;
  let write=()=>deferred<unknown>();
  let save:ReturnType<typeof deferred<unknown>>|null=null;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root)throw Error('Unexpected fixture project.');
    if(action==='listSettings')return read();
    if(action==='setSetting'){
      if(payload.key!=='auto_index'||typeof payload.value!=='boolean')throw Error('Unexpected fixture setting write.');
      save=write();return save.promise;
    }
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',models:{},records:[],operations:[],inventory_errors:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:true,indexing:false,revision:5,files:14,symbols:20}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root}};
    throw Error('Unexpected fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  render(<ContextEngineView projectRoot={root} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>);
  return {request,setRead:(next:()=>unknown)=>{read=next;},setWrite:(next:()=>ReturnType<typeof deferred<unknown>>)=>{write=next;},
    pending(){if(!save)throw Error('No setting mutation sent.');return save;},
    writes:()=>request.mock.calls.filter(([action])=>action==='setSetting').map(([,payload])=>payload)};
}
async function flushUi(){await act(async()=>{});}

it('does not show an unread initial setting as off or allow a speculative write',async ()=>{
  const h=setup(()=>{throw Error(readError);});
  await screen.findByText(readError);
  expect(screen.getByText(unknown)).toBeTruthy();
  expect(control().indeterminate).toBe(true);
  expect(control().getAttribute('aria-checked')).toBe('mixed');
  expect(control().disabled).toBe(true);
  fireEvent.click(control());expect(h.writes()).toEqual([]);
  h.setRead(()=>list(false));
  await act(async()=>fireEvent.click(refresh()));
  expect(control().indeterminate).toBe(false);
  expect(control().checked).toBe(false);
  expect(control().disabled).toBe(false);
  expect(screen.queryByText(readError)).toBeNull();
  expect(h.writes()).toEqual([]);
});

it.each([undefined,'false'])('keeps a confirmed on state if a settings read cannot report a boolean (%s)',async value=>{
  const h=setup();await flushUi();expect(control().checked).toBe(true);
  h.setRead(()=>list(value));
  await act(async()=>fireEvent.click(refresh()));
  expect(control().checked).toBe(true);
  expect(screen.getByText(missing)).toBeTruthy();
  expect(control().disabled).toBe(false);
  expect(h.writes()).toEqual([]);
});

it('keeps the confirmed value while saving and uses the authoritative acknowledgement even if the follow-up read fails',async ()=>{
  const h=setup();await flushUi();expect(control().checked).toBe(true);
  const beforeClick=deferred<unknown>();h.setRead(()=>beforeClick.promise);
  fireEvent.click(refresh());
  fireEvent.click(control());
  expect(h.writes()).toEqual([{projectRoot:root,key:'auto_index',value:false}]);
  expect(control().checked).toBe(true);
  expect(control().disabled).toBe(true);
  await act(async()=>beforeClick.resolve(list(false)));
  expect(control().checked).toBe(true);
  h.setRead(()=>{throw Error(readError);});
  await act(async()=>h.pending().resolve(acknowledged(false)));
  expect(control().checked).toBe(false);
  expect(control().disabled).toBe(false);
  expect(screen.getByText(readError)).toBeTruthy();
  expect(h.writes()).toHaveLength(1);
});

it('preserves the last confirmed value and keeps read and save errors independent without retrying writes',async ()=>{
  const h=setup();await flushUi();fireEvent.click(control());
  await act(async()=>h.pending().reject(Error(saveError)));
  expect(control().checked).toBe(true);
  expect(control().disabled).toBe(false);
  h.setRead(()=>{throw Error(readError);});await act(async()=>fireEvent.click(refresh()));
  expect(control().checked).toBe(true);
  expect(screen.getByText(saveError)).toBeTruthy();
  expect(screen.getByText(readError)).toBeTruthy();
  h.setRead(()=>list(true));await act(async()=>fireEvent.click(refresh()));
  expect(screen.getByText(saveError)).toBeTruthy();
  expect(screen.queryByText(readError)).toBeNull();
  expect(h.writes()).toHaveLength(1);
});

it('does not infer the requested value when a successful acknowledgement does not contain the actual field',async ()=>{
  const h=setup();await flushUi();fireEvent.click(control());
  h.setRead(()=>{throw Error(readError);});
  await act(async()=>h.pending().resolve(acknowledged(undefined)));
  expect(control().checked).toBe(true);
  expect(screen.getByText(readError)).toBeTruthy();
  expect(h.writes()).toHaveLength(1);
});


it('shows an authoritative enabling acknowledgement before a failed reread can obscure it',async ()=>{
  const h=setup(()=>list(false));await flushUi();expect(control().checked).toBe(false);
  fireEvent.click(control());
  expect(h.writes()).toEqual([{projectRoot:root,key:'auto_index',value:true}]);
  h.setRead(()=>{throw Error(readError);});
  await act(async()=>h.pending().resolve(acknowledged(true)));
  expect(control().checked).toBe(true);
  expect(screen.getByText(readError)).toBeTruthy();
  expect(h.writes()).toHaveLength(1);
});

it('ignores an earlier settings read error while saving without silencing the current failed read',async ()=>{
  const h=setup();await flushUi();
  const beforeClick=deferred<unknown>(),obsolete='Synthetic obsolete settings read error.';
  h.setRead(()=>beforeClick.promise);
  fireEvent.click(refresh());fireEvent.click(control());
  await act(async()=>beforeClick.reject(Error(obsolete)));
  expect(screen.queryByText(obsolete)).toBeNull();
  expect(control().checked).toBe(true);
  h.setRead(()=>{throw Error(readError);});
  await act(async()=>h.pending().resolve(acknowledged(false)));
  expect(screen.getByText(readError)).toBeTruthy();
  expect(screen.queryByText(obsolete)).toBeNull();
  expect(h.writes()).toHaveLength(1);
});


it('does not settle a newer save when a response arrives after A → B → A',async ()=>{
  const other='C:/synthetic-auto-index-other';
  const saves=[deferred<unknown>(),deferred<unknown>()];
  const issued:Array<Record<string,unknown>>=[];
  let persistedA=true;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    const current=payload.projectRoot;
    if(current!==root&&current!==other)throw Error('Unexpected project in generation fixture.');
    if(action==='listSettings')return list(current===root?persistedA:false);
    if(action==='setSetting'){
      const pending=saves[issued.length];
      if(!pending)throw Error('Unexpected automatic write.');
      issued.push(payload);
      return pending.promise;
    }
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',models:{},records:[],operations:[],inventory_errors:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:true,indexing:false,revision:5,files:14,symbols:20}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:current,servers:[],runtime:{project_root:current}};
    throw Error('Unexpected generation fixture action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  const view=(projectRoot:string)=><ContextEngineView projectRoot={projectRoot} engine={undefined}
    draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>;
  const tree=render(view(root));await flushUi();
  fireEvent.click(control());expect(issued).toHaveLength(1);
  tree.rerender(view(other));await flushUi();expect(control().checked).toBe(false);
  tree.rerender(view(root));await flushUi();expect(control().checked).toBe(true);
  fireEvent.click(control());expect(issued).toHaveLength(2);expect(control().disabled).toBe(true);
  const beforeOld=request.mock.calls.filter(([method])=>method==='listSettings').length;
  await act(async()=>saves[0].resolve(acknowledged(false)));
  expect(control().disabled).toBe(true);
  expect(control().checked).toBe(true);
  expect(request.mock.calls.filter(([method])=>method==='listSettings')).toHaveLength(beforeOld);
  persistedA=false;
  await act(async()=>saves[1].resolve(acknowledged(false)));
  expect(control().checked).toBe(false);
  expect(control().disabled).toBe(false);
  expect(issued).toEqual([
    {projectRoot:root,key:'auto_index',value:false},
    {projectRoot:root,key:'auto_index',value:false},
  ]);
});
