// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import {useState} from 'react';

const showModalDescriptor=Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype,'showModal');
afterEach(()=>{cleanup();vi.restoreAllMocks();if(showModalDescriptor)Object.defineProperty(HTMLDialogElement.prototype,'showModal',showModalDescriptor);else Reflect.deleteProperty(HTMLDialogElement.prototype,'showModal');});

function setup(integrity='cleanup_pending',indexFileCount=5,bytes=12) {
  const listeners=new Set<(message:Record<string,unknown>)=>void>();
  let finishIndex:(()=>void)|undefined;
  const digest='a'.repeat(64);
  let records=[{manifest_sha256:digest,version:'partial-fixture',platform:'windows',architecture:'x86_64',bytes,active:false,removal_pending:true,integrity}];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{available:false,status:'resource_not_installed',revision:7,active:null,previous:null,models:{},error:'',pending_restart:integrity==='cleanup_pending'?[]:[digest],records:structuredClone(records),inventory_errors:[],operations:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:false,files:0,symbols:0}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:'fixture/workspace',servers:[],runtime:{project_root:'fixture/workspace',servers:[]}};
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='indexWorkspace')return new Promise(resolve=>{
      finishIndex=()=>resolve({type:'workspace.indexed',operation_id:payload.operationId,result:{indexed:indexFileCount,revision:1},workspace:{project_root:'fixture/workspace',index_ready:true}});
    });
    if(action==='removeSemanticResources'){
      if(payload.manifestSha256!==digest||payload.expectedRevision!==7||payload.confirmed!==true)throw Error('Retry requires the reviewed digest, revision and confirmation.');
      records=[];return {type:'context.resources',removed:true,deactivated:true,pending_restart:false};
    }
    throw Error(`Unexpected action ${action}`);
  });
  const onEvent=(listener:(message:Record<string,unknown>)=>void)=>{
    listeners.add(listener);return()=>{listeners.delete(listener);};
  };
  window.reverie={platform:'win32',request,onEvent} as unknown as typeof window.reverie;
  Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value:function(this:HTMLDialogElement){this.open=true;}});
  render(<ContextEngineView projectRoot="fixture/workspace" engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>);
  return {request,digest,
    emit:(message:Record<string,unknown>)=>{for(const listener of listeners)listener(message);},
    finish:()=>{if(!finishIndex)throw Error('Index request has not started.');finishIndex();},
  };
}

it('shows pending cleanup after restart without deleting and requires confirmed explicit retry',async()=>{
  const {request,digest}=setup();
  await screen.findByText('partial-fixture');
  expect(screen.getByText(/等待重试删除/)).toBeTruthy();
  expect(screen.queryByText(/等待内核重启/)).toBeNull();
  expect((screen.getByRole('button',{name:'启用'}) as HTMLButtonElement).disabled).toBe(true);
  expect(request.mock.calls.some(([action])=>action==='removeSemanticResources')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'重试删除资源 partial-fixture'}));
  const dialog=await screen.findByRole('dialog');
  expect(dialog.textContent).toContain('重试删除剩余资源？');
  fireEvent.click(within(dialog).getByRole('button',{name:'取消'}));
  expect(request.mock.calls.some(([action])=>action==='removeSemanticResources')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'重试删除资源 partial-fixture'}));
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认删除'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('removeSemanticResources',expect.objectContaining({manifestSha256:digest,expectedRevision:7,confirmed:true})));
  await waitFor(()=>expect(screen.queryByText('partial-fixture')).toBeNull());
});

it.each([
  ['cleanup_pending',12,'原清单大小：12 B（非剩余磁盘占用）'],
  ['manifest_verified',0,'清单大小：0 B'],
  ['manifest_verified',12,'清单大小：12 B'],
  ['manifest_verified',1536,'清单大小：1.5 KiB'],
  ['manifest_verified',1537,'清单大小：≈1.5 KiB'],
  ['manifest_verified',1048576,'清单大小：1.0 MiB'],
  ['manifest_verified',1073741824,'清单大小：1.0 GiB'],
  ['manifest_verified',-1,'清单大小：未知'],
  ['old-record',1024,'报告大小：1.0 KiB'],
] as const)('shows the reported byte size without treating cleanup metadata as a disk measurement: %s/%d',async(integrity,bytes,label)=>{
  setup(integrity,5,bytes);
  const row=(await screen.findByText('partial-fixture')).closest('article')!;
  expect(row.querySelector('small')?.textContent).toContain(label);
});

it('keeps mapped-runtime restart removal distinct from cleanup retry',async()=>{
  setup('manifest_verified');await screen.findByText('partial-fixture');
  expect(screen.getByText(/等待内核重启/)).toBeTruthy();
  expect(screen.queryByText(/等待重试删除/)).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'删除资源 partial-fixture'}));
  expect((await screen.findByRole('dialog')).textContent).toContain('删除这个语义资源包？');
});

it.each([5,0])('treats finished 1/1 as a marker when structural indexing changed %s files',async indexed=>{
  const {request,emit,finish}=setup('cleanup_pending',indexed);
  await screen.findByText('partial-fixture');
  const button=screen.getByRole('button',{name:'更新结构索引'});
  fireEvent.click(button);
  const payload=request.mock.calls.find(([action])=>action==='indexWorkspace')?.[1];
  expect(payload).toEqual({projectRoot:'fixture/workspace',operationId:expect.any(String)});
  const progress=(phase:string,completed:number,total:number)=>act(()=>emit({event:{
    type:'context.progress',project_root:'fixture/workspace',operation_id:payload!.operationId,
    action:'indexWorkspace',phase,completed,total,
  }}));
  progress('structure',0,0);
  expect(screen.getByText('正在建立结构索引',{exact:true})).toBeTruthy();
  expect(screen.queryByRole('progressbar')).toBeNull();
  if(indexed>0){
    progress('structure',2,5);
    const bar=screen.getByRole('progressbar');
    expect(bar).toHaveProperty('value',2);expect(bar).toHaveProperty('max',5);
  }
  progress('finished',1,1);
  expect(screen.getByRole('status').textContent).not.toContain('1/1');
  expect(screen.getByText('操作完成',{exact:true})).toBeTruthy();
  expect(screen.queryByRole('progressbar')).toBeNull();
  expect(button).toHaveProperty('disabled',true);
  await act(async()=>finish());
  expect(screen.getByText('操作完成',{exact:true})).toBeTruthy();
  expect(button).toHaveProperty('disabled',false);
});

const firstProject='fixture/alpha-owned-index',secondProject='fixture/beta-owned-index';
type EngineState=Parameters<typeof ContextEngineView>[0]['engine'];
type IndexResponse={type:'context.status';context_engine:EngineState};
function controlled<T>(){
  let resolve!:(value:T)=>void,reject!:(error:Error)=>void;
  const promise=new Promise<T>((yes,no)=>{resolve=yes;reject=no;});
  return {promise,resolve,reject};
}
function statusReply(files:number):IndexResponse {
  return {type:'context.status',context_engine:{ready:true,indexing:false,automatic_retrieval:true,files,symbols:files,revision:files,progress:100,label:'Ready'}};
}
function setupStatusReads(responses:Record<string,Array<Promise<IndexResponse>>>,actionError?:string) {
  const onEngine=vi.fn<(root:string,engine:EngineState)=>void>();
  const request=vi.fn((action:string,payload:{projectRoot:string})=>{
    const root=payload.projectRoot;
    if(action==='getContextStatus'){
      const next=responses[root]?.shift();if(!next)throw Error('Unexpected index status read for '+root);
      return next;
    }
    if(action==='getSemanticResources')return Promise.resolve({type:'context.resources',semantic:{status:'resource_not_installed',records:[],models:{},operations:[]}});
    if(action==='listSettings')return Promise.resolve({type:'settings',settings:{items:[]}});
    if(action==='getLspStatus')return Promise.resolve({type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}});
    if(action==='indexWorkspace'&&actionError)return Promise.reject(Error(actionError));
    throw Error('Unexpected test IPC '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  function Harness({root}:{root:string}){
    const [state,setState]=useState<{root:string;engine:EngineState}>();
    return <ContextEngineView projectRoot={root} engine={state?.root===root?state.engine:undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}}
      updateEngine={engine=>{onEngine(root,engine);setState({root,engine});}}/>;
  }
  const rendered=render(<Harness root={firstProject}/>);
  const show=(root:string)=>rendered.rerender(<Harness root={root}/>);
  const refresh=()=>fireEvent.click(screen.getByRole('button',{name:'刷新'}));
  const reads=(root=firstProject)=>request.mock.calls.filter(([action,payload])=>action==='getContextStatus'&&payload.projectRoot===root).length;
  const files=()=>{
    const current=screen.getByRole('heading',{name:'工作区索引'}).closest('section')!;
    return within(current).getByText('文件',{selector:'dt',exact:true}).nextElementSibling?.textContent;
  };
  return {show,refresh,reads,files,onEngine,unmount:rendered.unmount};
}
async function settleOld(old:ReturnType<typeof controlled<IndexResponse>>,kind:'success'|'failure') {
  await act(async()=>{if(kind==='success')old.resolve(statusReply(3));else old.reject(Error('obsolete index-status failure'));});
}
const settleKinds=['success','failure'] as const;
it.each(settleKinds)('ignores a late %s when the status page has switched to a different project',async kind=>{
  const previous=controlled<IndexResponse>(),current=controlled<IndexResponse>();
  const h=setupStatusReads({[firstProject]:[previous.promise],[secondProject]:[current.promise]});
  await waitFor(()=>expect(h.reads(firstProject)).toBe(1));
  h.show(secondProject);
  await waitFor(()=>expect(h.reads(secondProject)).toBe(1));
  await act(async()=>current.resolve(statusReply(7)));
  await settleOld(previous,kind);
  expect(h.files()).toBe('7');
  expect(screen.queryByText('obsolete index-status failure')).toBeNull();
});
it.each(settleKinds)('rejects a late %s from the earlier visit after an A → B → A switch',async kind=>{
  const previous=controlled<IndexResponse>(),current=controlled<IndexResponse>(),other=controlled<IndexResponse>();
  const h=setupStatusReads({[firstProject]:[previous.promise,current.promise],[secondProject]:[other.promise]});
  await waitFor(()=>expect(h.reads(firstProject)).toBe(1));
  h.show(secondProject);
  await waitFor(()=>expect(h.reads(secondProject)).toBe(1));
  await act(async()=>other.resolve(statusReply(7)));
  expect(h.files()).toBe('7');
  h.show(firstProject);
  await waitFor(()=>expect(h.reads(firstProject)).toBe(2));
  await act(async()=>current.resolve(statusReply(11)));
  expect(h.files()).toBe('11');
  await settleOld(previous,kind);
  expect(h.files()).toBe('11');
  expect(screen.queryByText('obsolete index-status failure')).toBeNull();
});
it.each(settleKinds)('a second manual refresh keeps its result over the first manual refresh’s late %s',async kind=>{
  const first=controlled<IndexResponse>(),second=controlled<IndexResponse>();
  const h=setupStatusReads({[firstProject]:[Promise.resolve(statusReply(2)),first.promise,second.promise]});
  await waitFor(()=>expect(h.files()).toBe('2'));
  h.refresh();await waitFor(()=>expect(h.reads()).toBe(2));
  h.refresh();await waitFor(()=>expect(h.reads()).toBe(3));
  await act(async()=>second.resolve(statusReply(12)));
  await settleOld(first,kind);
  expect(h.files()).toBe('12');
  expect(screen.queryByText('obsolete index-status failure')).toBeNull();
});
it('no late refresh can update the engine after its page is unmounted',async()=>{
  const previous=controlled<IndexResponse>(),current=controlled<IndexResponse>();
  const h=setupStatusReads({[firstProject]:[previous.promise,current.promise]});
  await waitFor(()=>expect(h.reads()).toBe(1));
  h.refresh();await waitFor(()=>expect(h.reads()).toBe(2));
  h.unmount();
  await settleOld(previous,'success');
  await settleOld(current,'failure');
  expect(h.onEngine).not.toHaveBeenCalled();
});
it('a successful read retry clears only the refresh failure and leaves the user action failure visible',async()=>{
  const afterAction=controlled<IndexResponse>(),retry=controlled<IndexResponse>();
  const actionError='fixture refused structural index wiring';
  const refreshError='fixture status read failed';
  const h=setupStatusReads({[firstProject]:[Promise.resolve(statusReply(2)),afterAction.promise,retry.promise]},actionError);
  await waitFor(()=>expect(h.files()).toBe('2'));
  fireEvent.click(screen.getByRole('button',{name:'更新结构索引'}));
  await waitFor(()=>expect(h.reads()).toBe(2));
  await act(async()=>afterAction.reject(Error(refreshError)));
  expect(screen.getByText(refreshError)).toBeTruthy();
  expect(screen.getByText(actionError)).toBeTruthy();
  h.refresh();await waitFor(()=>expect(h.reads()).toBe(3));
  await act(async()=>retry.resolve(statusReply(13)));
  expect(h.files()).toBe('13');
  expect(screen.queryByText(refreshError)).toBeNull();
  expect(screen.getByText(actionError)).toBeTruthy();
});
it('a successful explicit retry clears an earlier failed initial status read',async()=>{
  const first=controlled<IndexResponse>(),retry=controlled<IndexResponse>();
  const h=setupStatusReads({[firstProject]:[first.promise,retry.promise]});
  await waitFor(()=>expect(h.reads()).toBe(1));
  await act(async()=>first.reject(Error('initial status read unavailable')));
  expect(screen.getByText('initial status read unavailable')).toBeTruthy();
  h.refresh();await waitFor(()=>expect(h.reads()).toBe(2));
  await act(async()=>retry.resolve(statusReply(12)));
  expect(h.files()).toBe('12');
  expect(screen.queryByText('initial status read unavailable')).toBeNull();
});

function committedStatus(revision:number, files=revision, ready=true):IndexResponse {
  const context_engine={backend:'rust',available:true,revision,ready,files,symbols:files,
    indexing:false,progress:100,label:'Ready',automatic_retrieval:true,semantic_index:null};
  return {type:'context.status',context_engine};
}

function setupConcurrentStructureRead(
  reads:Promise<IndexResponse>[],
  external:EngineState,
  reset?:EngineState
) {
  const received=vi.fn();
  const request=vi.fn((action:string,payload:{projectRoot:string;operationId?:string})=>{
    if(action==='getContextStatus'){
      const read=reads.shift();if(!read)throw Error('Unexpected index status request');
      return read.then(reply=>{received(reply.context_engine);return reply;});
    }
    if(action==='getSemanticResources')return Promise.resolve({type:'context.resources',semantic:{status:'resource_not_installed',records:[],models:{},operations:[]}});
    if(action==='listSettings')return Promise.resolve({type:'settings',settings:{items:[]}});
    if(action==='getLspStatus')return Promise.resolve({type:'lsp.status',project_root:firstProject,servers:[],runtime:{project_root:firstProject,servers:[]}});
    if(action==='indexWorkspace'&&reset)return Promise.resolve({type:'workspace.indexed',operation_id:payload.operationId,
      result:{backend:'rust',revision:reset.revision},workspace:{project_root:firstProject,context_engine:reset}});
    throw Error('Unexpected test IPC '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  function Harness(){
    const [engine,setEngine]=useState<EngineState>();
    return <>
      <button type="button" onClick={()=>setEngine(external)}>发布独立的索引状态</button>
      <ContextEngineView projectRoot={firstProject} engine={engine} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}}
        updateEngine={(incoming,resolve)=>setEngine(current=>resolve?resolve(current):incoming)}/>
    </>;
  }
  render(<Harness/>);
  return {
    request,received,
    refresh:()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})),
    publish:()=>fireEvent.click(screen.getByRole('button',{name:'发布独立的索引状态'})),
    reindex:()=>fireEvent.click(screen.getByRole('button',{name:'更新结构索引'})),
    files:()=>{
      const section=screen.getByRole('heading',{name:'工作区索引'}).closest('section')!;
      return within(section).getByText('文件',{selector:'dt',exact:true}).nextElementSibling?.textContent;
    },
  };
}

it('does not overwrite another same-project commit with a late smaller revision, but accepts a later explicit reindex',async()=>{
  const late=controlled<IndexResponse>(), reset=controlled<IndexResponse>();
  const h=setupConcurrentStructureRead(
    [Promise.resolve(committedStatus(10,3)),late.promise,reset.promise],
    committedStatus(12,5).context_engine,
    committedStatus(2,2).context_engine,
  );
  await waitFor(()=>expect(h.files()).toBe('3'));
  h.refresh();
  await waitFor(()=>expect(h.request.mock.calls.filter(([name])=>name==='getContextStatus')).toHaveLength(2));
  h.publish();expect(h.files()).toBe('5');
  await act(async()=>late.resolve(committedStatus(11,4)));
  expect(h.received).toHaveBeenLastCalledWith(committedStatus(11,4).context_engine);
  expect(h.files()).toBe('5');

  h.reindex();
  await waitFor(()=>expect(h.request.mock.calls.filter(([name])=>name==='getContextStatus')).toHaveLength(3));
  expect(h.request).toHaveBeenCalledWith('indexWorkspace',expect.objectContaining({projectRoot:firstProject}));
  await act(async()=>reset.resolve(committedStatus(2,2)));
  expect(h.files()).toBe('2');
});

it.each([
  {name:'more recent',external:committedStatus(12,5).context_engine,incoming:committedStatus(13,6),files:'6'},
  {name:'same revision',external:committedStatus(12,5).context_engine,incoming:committedStatus(12,6),files:'6'},
  {name:'unconfirmed competitor',external:committedStatus(12,5,false).context_engine,incoming:committedStatus(11,4),files:'4'},
])('still accepts an authoritative status from the $name scenario',async({external,incoming,files})=>{
  const late=controlled<IndexResponse>();
  const h=setupConcurrentStructureRead([Promise.resolve(committedStatus(10,3)),late.promise],external);
  await waitFor(()=>expect(h.files()).toBe('3'));
  h.refresh();
  await waitFor(()=>expect(h.request.mock.calls.filter(([name])=>name==='getContextStatus')).toHaveLength(2));
  h.publish();
  await act(async()=>late.resolve(incoming));
  expect(h.received).toHaveBeenLastCalledWith(incoming.context_engine);
  expect(h.files()).toBe(files);
});
