// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
type Status=NonNullable<WorkspaceState['context_engine']>;
type Reply=Record<string,unknown>;
const root='C:/synthetic-context-search-readback';
const query='synthetic fern search';
const status={available:true,backend:'rust',ready:true,indexing:false,files:3,symbols:4,progress:100,
  revision:6,label:'Ready',automatic_retrieval:true} as Status;
const hit={file_path:'synthetic-note.md',start_line:1,end_line:2,content:'Original synthetic snippet',
  content_hash:'d'.repeat(64),sources:['lexical'],revision:6};
const statusFailure='Synthetic current index status read failed.';
const cancellation='Context operation cancelled: Context indexing cancelled.';
const historical='Showing the last successful search. The current index status could not be confirmed.';
const knownEmpty='No workspace evidence was returned.';
const historicalEmpty='The last successful search returned no evidence.';
const advanced='The workspace index has advanced. Some citations retain the revision from their search.';

function setup(results:ReadonlyArray<typeof hit>){
  let failStatus=false;
  let heldIndex:{id:string;reject:(reason:Error)=>void}|null=null;
  const request=vi.fn(async(action:string,payload:Reply)=>{
    if(payload.projectRoot!==root)throw Error('Unexpected synthetic root for '+action);
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',
      available:false,revision:1,active:null,models:{},records:[],inventory_errors:[],
      operations:heldIndex?[{operation_id:heldIndex.id,project_root:root,action:'indexWorkspace',
        phase:'structure',completed:0,total:0}]:[]}};
    if(action==='getContextStatus'){
      if(failStatus)throw Error(statusFailure);
      return {type:'context.status',context_engine:status};
    }
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='queryContext'){
      if(payload.query!==query)throw Error('Unexpected synthetic query');
      return {type:'context.results',context_engine:status,results:[...results]};
    }
    if(action==='indexWorkspace')return new Promise<Reply>((_resolve,reject)=>{
      if(typeof payload.operationId!=='string'||heldIndex)throw Error('Unexpected synthetic index operation');
      heldIndex={id:payload.operationId,reject};
    });
    if(action==='stopContextOperation'){
      if(!heldIndex||payload.operationId!==heldIndex.id)throw Error('Unexpected synthetic stop owner');
      return {type:'context.control',operation_id:heldIndex.id,state:'stopping'};
    }
    throw Error('Unexpected synthetic action '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query});
    const [engine,setEngine]=useState<Status>();
    return <I18nProvider language="en-US"><ContextEngineView projectRoot={root} engine={engine} draft={draft}
      updateDraft={setDraft} updateEngine={(next,resolveAgainstCurrent)=>setEngine(current=>resolveAgainstCurrent?resolveAgainstCurrent(current):next)}/></I18nProvider>;
  }
  render(<Harness/>);
  const search=within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const refresh=()=>act(async()=>{fireEvent.click(screen.getByRole('button',{name:'Refresh'}));});
  const completeCalls=(action:string)=>request.mock.calls.filter(([name])=>name===action);
  async function cancelIndex(statusReadFails:boolean) {
    fireEvent.click(screen.getByRole('button',{name:'Update structural index'}));
    await act(async()=>{fireEvent.click(await screen.findByRole('button',{name:'Stop'}));});
    expect(completeCalls('stopContextOperation')).toHaveLength(1);
    failStatus=statusReadFails;
    const job=heldIndex;
    if(!job)throw Error('Synthetic index not held');
    heldIndex=null;
    const before=completeCalls('getContextStatus').length;
    await act(async()=>{job.reject(Error(cancellation));});
    await waitFor(()=>expect(completeCalls('getContextStatus').length).toBeGreaterThan(before));
    expect(screen.getByText(cancellation)).toBeTruthy();
    expect(completeCalls('indexWorkspace')).toHaveLength(1);
  }
  return {search,refresh,cancelIndex,completeCalls,restore:()=>{failStatus=false;}};
}

it.each([true,false])('labels retained same-query results after cancellation and failed status read (has snippet: %s)',async hasSnippet=>{
  const h=setup(hasSnippet?[hit]:[]);
  await screen.findByText('Indexed');
  fireEvent.click(h.search.getByRole('button',{name:'Retrieve'}));
  await h.search.findByText(hasSnippet?hit.content:knownEmpty);
  expect(h.search.queryByText(historical)).toBeNull();
  await h.cancelIndex(true);
  expect(screen.getByText(statusFailure)).toBeTruthy();
  expect(h.search.queryByText(advanced)).toBeNull();
  expect(h.completeCalls('queryContext')).toHaveLength(1);
  expect(h.search.getByText(historical)).toBeTruthy();
  if(hasSnippet)expect(h.search.getByText(hit.content)).toBeTruthy();
  else{
    expect(h.search.queryByText(knownEmpty,{exact:true})).toBeNull();
    expect(h.search.getByText(historicalEmpty)).toBeTruthy();
  }
  h.restore();
  await h.refresh();
  expect(screen.queryByText(statusFailure)).toBeNull();
  expect(h.search.queryByText(historical)).toBeNull();
  expect(h.search.getByText(hasSnippet?hit.content:knownEmpty)).toBeTruthy();
  expect(h.completeCalls('queryContext')).toHaveLength(1);
});

it('does not label an unchanged search historical merely because indexing was cancelled when status read succeeds',async()=>{
  const h=setup([hit]);
  await screen.findByText('Indexed');
  fireEvent.click(h.search.getByRole('button',{name:'Retrieve'}));
  await h.search.findByText(hit.content);
  await h.cancelIndex(false);
  expect(h.search.getByText(hit.content)).toBeTruthy();
  expect(h.search.queryByText(historical)).toBeNull();
  expect(h.search.queryByText(advanced)).toBeNull();
  expect(h.completeCalls('queryContext')).toHaveLength(1);
});
