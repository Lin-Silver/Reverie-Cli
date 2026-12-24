// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
type Status=NonNullable<WorkspaceState['context_engine']>;
const root='fixture/index-incarnation';
const original='Original cited text',fresh='Fresh cited text';
const originalDigest='a'.repeat(64);
const unverified='The workspace index was reset or moved backwards. Run the search again to verify these results.';
const historical='Showing the last successful search. The current index status could not be confirmed.';
const advanced='The workspace index has advanced. Some citations retain the revision from their search.';
function status(revision:number,ready=true,backend='rust',error?:string):Status&{available:true;backend:string;error?:string} {
  return {available:true,backend,ready,indexing:false,files:ready?1:0,symbols:ready?1:0,
    progress:ready?100:0,revision,label:ready?'Ready':'Not indexed',automatic_retrieval:true,...(error?{error}:{})};
}

async function fixture(initialHitBackend='rust'){
  let statusReply:Status|Promise<Status>=status(6);
  let hitStatus:Status=status(6,true,initialHitBackend),hitText=original,hitDigest=originalDigest;
  let delayed:Promise<void>|undefined;
  const request=vi.fn(async(action:string,payload:{projectRoot:string;query?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected project');
    if(action==='getContextStatus')return {type:'context.status',context_engine:await statusReply};
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,revision:201,active:null,models:{},records:[],inventory_errors:[],operations:[]}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='queryContext'){
      if(delayed)await delayed;
      return {type:'context.results',context_engine:hitStatus,results:[{
        file_path:'fixture.md',start_line:1,end_line:1,content:hitText,content_hash:hitDigest,sources:['lexical'],revision:hitStatus.revision,
      }]};
    }
    throw Error('Unexpected IPC request '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'prior result'});
    const [engine,setEngine]=useState<Status>();
    return <I18nProvider language="en-US"><button onClick={()=>setEngine(status(8))}>Competing index commit</button>
      <ContextEngineView projectRoot={root} engine={engine} draft={draft}
        updateDraft={setDraft} updateEngine={(next,resolve)=>setEngine(current=>resolve?resolve(current):next)}/></I18nProvider>;
  }
  render(<Harness/>);
  const search=within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const retrieve=()=>act(async()=>fireEvent.click(search.getByRole('button',{name:'Retrieve'})));
  const refresh=()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'Refresh'})));
  const observe=async(next:Status)=>{statusReply=next;await refresh();};
  await screen.findByText('Indexed');
  await retrieve();
  expect(search.getByText(original)).toBeTruthy();
  return {search,retrieve,refresh,observe,setStatus:(next:Status|Promise<Status>)=>{statusReply=next;},
    setHit:(next:Status,text:string,digest:string)=>{hitStatus=next;hitText=text;hitDigest=digest;},
    delay:(until:Promise<void>)=>{delayed=until;},
    queries:()=>request.mock.calls.filter(([action])=>action==='queryContext').length};
}

it('marks a late result when the index went backwards during retrieval',async()=>{
  const f=await fixture();
  let release!:()=>void;
  f.delay(new Promise<void>(resolve=>{release=resolve;}));
  await f.retrieve();
  await f.observe(status(2));
  await act(async()=>release());
  expect(f.search.getByText(original)).toBeTruthy();
  expect(f.search.getByText(unverified)).toBeTruthy();
  expect(f.queries()).toBe(2);
});

it('keeps prior evidence unverified after a known reset until the user searches again',async()=>{
  const f=await fixture();
  await f.observe(status(0,false,'rust','Synthetic index not readable.'));
  expect(f.search.getByText(historical)).toBeTruthy();
  expect(f.search.queryByText(unverified)).toBeNull();
  await f.observe(status(0,false));
  expect(f.search.getByText(unverified)).toBeTruthy();
  await f.observe(status(1));
  await f.observe(status(60,true,'legacy'));
  await f.observe(status(7));
  expect(f.search.getByText(unverified)).toBeTruthy();
  expect(f.search.queryByText(advanced)).toBeNull();
  expect(f.search.getByText(original)).toBeTruthy();
  expect(f.search.getByText(originalDigest)).toBeTruthy();
  expect(f.search.getByText(/Index revision #6/)).toBeTruthy();
  expect(f.queries()).toBe(1);

  f.setHit(status(7),fresh,'b'.repeat(64));
  await f.retrieve();
  expect(f.search.getByText(fresh)).toBeTruthy();
  expect(f.search.queryByText(unverified)).toBeNull();
  expect(f.search.queryByText(original)).toBeNull();
  expect(f.queries()).toBe(2);
});

it('distinguishes an accepted Rust revision rollback from subsequent ordinary progress',async()=>{
  const f=await fixture();
  await f.observe(status(7));
  expect(f.search.getByText(advanced)).toBeTruthy();
  expect(f.search.queryByText(unverified)).toBeNull();
  await f.observe(status(2));
  expect(f.search.getByText(unverified)).toBeTruthy();
  await f.observe(status(9));
  expect(f.search.queryByText(advanced)).toBeNull();
  expect(f.queries()).toBe(1);
});

it('does not declare an index reset from a lower reply that loses to a competing commit',async()=>{
  const f=await fixture();
  let resolveStatus!:(value:Status)=>void;
  f.setStatus(new Promise(resolve=>{resolveStatus=resolve;}));
  await f.refresh();
  fireEvent.click(screen.getByRole('button',{name:'Competing index commit'}));
  await act(async()=>resolveStatus(status(2)));
  expect(f.search.queryByText(unverified)).toBeNull();
  expect(f.search.getByText(original)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('does not treat a legacy search result as Rust evidence after reset',async()=>{
  const f=await fixture('legacy');
  await f.observe(status(0,false));
  await f.observe(status(12));
  expect(f.search.getByText(original)).toBeTruthy();
  expect(f.search.queryByText(advanced)).toBeNull();
  expect(f.search.queryByText(unverified)).toBeNull();
  expect(f.queries()).toBe(1);
});
