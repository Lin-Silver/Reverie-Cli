// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const root='fixture/semantic-selection',v1='a'.repeat(64),v2='b'.repeat(64);
const engine={available:true,backend:'rust',ready:true,indexing:false,revision:41,
  files:2,symbols:3,progress:100,label:'Ready',automatic_retrieval:true};
const entry={file_path:'fixture.md',start_line:4,end_line:6,content:'Cited text from resource V1',
  content_hash:'f'.repeat(64),revision:41,sources:['semantic']};
const statusWith=(manifest:string,revision:number,threads=4)=>({available:true,status:'on_demand',
  revision,active:{manifest_sha256:manifest,version:manifest===v1?'Resource V1':'Resource V2',
    device:'cpu',threads},previous:null,models:{},error:'',pending_restart:[],records:[],operations:[]});
type Strategy='basic'|'hybrid';
const stale='Showing the last search, which used a different semantic resource. Run the search again to verify the results.';
async function fixture(strategy:Strategy,empty:boolean,backend='rust'){
  let semantic=statusWith(v1,10);
  let responseHits=empty?[]:[entry];
  let inventoryReply:unknown|null=null, failInventory=false, servedManifest:string|null=null;
  const request=vi.fn(async(action:string,payload:{projectRoot:string;query?:string;strategy?:string;operationId?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected project');
    if(action==='disableSemanticResources'){
      failInventory=true;
      return {type:'context.resources',operation_id:payload.operationId,semantic:{...semantic,available:false,status:'resource_not_installed',active:null,revision:11}};
    }
    if(action==='getContextStatus')return {type:'context.status',context_engine:{...engine,
      semantic_index:{revision:41,vectors:2,manifest_sha256:semantic.active.manifest_sha256}}};
    if(action==='getSemanticResources'){
      if(failInventory)throw Error('Synthetic inventory read failure');
      return {type:'context.resources',semantic:inventoryReply??semantic};
    }
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='queryContext'){
      if(payload.strategy!==strategy)throw Error('Unexpected strategy');
      return {type:'context.results',context_engine:{...engine,backend,semantic},results:responseHits,
        retrieval:strategy==='hybrid'?{strategy,manifest_sha256:servedManifest??semantic.active.manifest_sha256}:
          {strategy,semantic_unavailable:'disabled_for_query'}};
    }
    throw Error('Unexpected request '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'test phrase',strategy});
    const [snapshot,setSnapshot]=useState<WorkspaceState['context_engine']>();
    return <I18nProvider language="en-US"><ContextEngineView projectRoot={root} engine={snapshot}
      draft={draft} updateDraft={setDraft} updateEngine={(next,resolve)=>setSnapshot(current=>resolve?resolve(current):next)}/></I18nProvider>;
  }
  render(<Harness/>);
  const search=within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const query=()=>act(async()=>fireEvent.click(search.getByRole('button',{name:'Retrieve'})));
  const refresh=()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'Refresh'})));
  await screen.findByText(/Resource V1/);
  await query();
  return {search,query,async observe(manifest:string,revision:number,threads=4){
    inventoryReply=null;failInventory=false;semantic=statusWith(manifest,revision,threads); await refresh();
  }, async inventory(next:unknown){inventoryReply=next;failInventory=false;await refresh();},
    async failRead(value:boolean){failInventory=value;await refresh();},
    serveManifest(next:string){servedManifest=next;},
    replaceHits(next:typeof responseHits){responseHits=next;},
    queries:()=>request.mock.calls.filter(([action])=>action==='queryContext').length};
}

it.each([true,false])('uses the confirmed disable receipt when inventory fails (empty: %s)',async empty=>{
  const f=await fixture('hybrid',empty);
  await act(async()=>fireEvent.click(screen.getByRole('button',{name:'Disable semantic resources'})));
  expect(screen.getByText('Synthetic inventory read failure')).toBeTruthy();
  expect(f.search.getByText(stale)).toBeTruthy();
  expect(f.search.getByText(empty?'The last successful search returned no evidence.':entry.content)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('distinguishes an earlier empty Hybrid result after the active manifest changes',async()=>{
  const f=await fixture('hybrid',true);
  expect(f.search.getByText('No workspace evidence was returned.')).toBeTruthy();
  await f.observe(v2,11);
  expect(screen.getByText(/Resource V2/)).toBeTruthy();
  expect(f.search.getByText(stale)).toBeTruthy();
  expect(f.search.getByText('The last successful search returned no evidence.')).toBeTruthy();
  expect(f.search.queryByText('No workspace evidence was returned.')).toBeNull();
  expect(f.queries()).toBe(1);
  f.replaceHits([{...entry,content:'Matching entry under V2'}]);
  await f.query();
  expect(f.search.getByText('Matching entry under V2')).toBeTruthy();
  expect(f.search.queryByText(stale)).toBeNull();
  expect(f.search.queryByText('No workspace evidence was returned.')).toBeNull();
  expect(f.queries()).toBe(2);
});

it('preserves the earlier Hybrid citation and marks it after a resource switch at the same structural revision',async()=>{
  const f=await fixture('hybrid',false);
  await f.observe(v2,11);
  expect(screen.getByText(/Resource V2/)).toBeTruthy();
  expect(f.search.getByText(entry.content)).toBeTruthy();
  expect(f.search.getByText(entry.content_hash)).toBeTruthy();
  expect(f.search.getByText(/Index revision #41/)).toBeTruthy();
  expect(f.search.getByText(stale)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('control: Basic and same-manifest Hybrid results need not be cleared by resource settings',async()=>{
  const f=await fixture('basic',true);
  await f.observe(v2,11);
  expect(f.search.getByText('No workspace evidence was returned.')).toBeTruthy();
  expect(f.queries()).toBe(1);
  cleanup();
  const h=await fixture('hybrid',true);
  await h.observe(v1,11,8);
  expect(h.search.getByText('No workspace evidence was returned.')).toBeTruthy();
  expect(h.search.queryByText(stale)).toBeNull();
  expect(h.queries()).toBe(1);
});

it('ignores unavailable and unconfirmed semantic inventory but accepts confirmed disable',async()=>{
  const f=await fixture('hybrid',false);
  await f.failRead(true);
  expect(screen.getByRole('alert',{name:''}).textContent).toBe('Synthetic inventory read failure');
  expect(f.search.queryByText(stale)).toBeNull();
  await f.inventory({available:false,status:'busy',active:null,models:{},error:''});
  expect(f.search.queryByText(stale)).toBeNull();
  await f.inventory({available:false,status:'error',revision:11,active:null,models:{},error:'Broken registry'});
  expect(f.search.queryByText(stale)).toBeNull();
  await f.inventory({available:false,status:'resource_not_installed',active:null,models:{},error:''});
  expect(f.search.queryByText(stale)).toBeNull();
  await f.observe(v2,9);
  expect(f.search.queryByText(stale)).toBeNull();
  await f.observe(v2,10);
  expect(f.search.queryByText(stale)).toBeNull();
  await f.inventory({available:false,status:'resource_not_installed',revision:11,active:null,models:{},error:''});
  expect(f.search.getByText(stale)).toBeTruthy();
  await f.inventory({available:false,status:'busy',active:null,models:{},error:''});
  expect(f.search.getByText(stale)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('uses the actual retrieval manifest instead of the semantic status attached to the query response',async()=>{
  const f=await fixture('hybrid',false);
  f.serveManifest(v2);
  await f.query();
  expect(f.search.getByText(stale)).toBeTruthy();
  await f.observe(v2,11);
  expect(f.search.queryByText(stale)).toBeNull();
  expect(f.search.getByText(entry.content)).toBeTruthy();
  expect(f.queries()).toBe(2);
});

it('does not label a newly returned Hybrid result using only the earlier inventory snapshot',async()=>{
  const f=await fixture('hybrid',false);
  await f.failRead(true);
  f.serveManifest(v2);
  await f.query();
  expect(f.search.queryByText(stale)).toBeNull();
  expect(f.search.getByText(entry.content)).toBeTruthy();
  await f.observe(v2,11);
  expect(f.search.queryByText(stale)).toBeNull();
  expect(f.queries()).toBe(2);
});

it('leaves missing retrieval identity and legacy results alone',async()=>{
  const f=await fixture('hybrid',false,'legacy');
  await f.observe(v2,11);
  expect(f.search.queryByText(stale)).toBeNull();
  expect(f.search.getByText(entry.content)).toBeTruthy();
  expect(f.queries()).toBe(1);
  cleanup();
  const g=await fixture('hybrid',false);
  g.serveManifest('not-a-manifest');
  await g.query();
  await g.observe(v2,11);
  expect(g.search.queryByText(stale)).toBeNull();
  expect(g.search.getByText(entry.content)).toBeTruthy();
  expect(g.queries()).toBe(2);
});
