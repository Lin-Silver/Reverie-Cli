// @vitest-environment jsdom
import {useState} from 'react';
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const root='synthetic-docs-revision';
const hash='d'.repeat(64);
const earlier='引用的原始内容';
const advice='工作区索引已有更新，部分引用仍保留检索时的旧修订。';
type Engine=NonNullable<WorkspaceState['context_engine']>;
const status=(revision?:number,backend='rust'):Engine&{backend:string;available:boolean}=>({ready:true,indexing:false,files:3,symbols:4,progress:100,label:'Ready',automatic_retrieval:true,revision,backend,available:true});
function setup(firstIndex:number|undefined,firstHit:number|undefined,initialEnvelopeRevision=firstIndex,queryBackend='rust'){
 let replaceSharedStatus:((next:Engine)=>void)|undefined;
 let index=firstIndex,hitRevision=firstHit,responseRevision=initialEnvelopeRevision,content=earlier;
 const request=vi.fn(async(action:string,payload:{projectRoot:string;query?:string})=>{
   if(payload.projectRoot!==root)throw Error('Unexpected project');
   if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,revision:501,active:null,records:[],operations:[]}};
   if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}};
   if(action==='getContextStatus')return {type:'context.status',context_engine:status(index)};
   if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
   if(action==='queryContext'){
      if(payload.query!=='trail notes')throw Error('Unexpected synthetic query');
      return {type:'context.results',context_engine:status(responseRevision,queryBackend),results:[{
        file_path:'handbook/trail.md',start_line:7,end_line:8,content,content_hash:hash,sources:['lexical'],
        ...(hitRevision===undefined?{}:{revision:hitRevision}),
      }]};
   }
   throw Error('Unexpected synthetic action: '+action);
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
 function Harness(){
  const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'trail notes',strategy:'basic'});
  const [engine,setEngine]=useState<Engine>();
  replaceSharedStatus=setEngine;
  return <ContextEngineView projectRoot={root} engine={engine} draft={draft} updateDraft={setDraft} updateEngine={setEngine}/>;
 }
 render(<Harness/>);
 const area=within(screen.getByRole('heading',{name:'检索工作区'}).closest('section')!);
 return {request,area,query:()=>fireEvent.click(area.getByRole('button',{name:'检索'})),
   refresh:()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'}))),
   setStatus:(revision:number)=>{index=revision;},
   forceSharedStatus:(revision:number)=>act(()=>replaceSharedStatus?.(status(revision))),
   setResult:(revision:number,next:string)=>{hitRevision=revision;responseRevision=revision;content=next;},
 };
}
it('shows citation revision from the actual evidence rather than the newer status in its envelope',async()=>{
 const {area,query,request}=setup(22,21,22);
 query();
 expect(await area.findByText(earlier)).toBeTruthy();
 expect(area.getByText(/索引修订 #21/).closest('summary')?.textContent).toContain('handbook/trail.md:7–8');
 expect(area.queryByText(/索引修订 #22/)).toBeNull();
 expect(area.getByText(advice)).toBeTruthy();
 expect(area.getByText(hash)).toBeTruthy();
 expect(request.mock.calls.filter(([action])=>action==='queryContext')).toHaveLength(1);
});

it('labels retained evidence from an earlier revision after ordinary refresh without rerunning the query',async()=>{
 const {area,query,refresh,request,setStatus,setResult}=setup(21,21);
 query();
 expect(await area.findByText(earlier)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
 setStatus(22);
 await refresh();
 expect(await area.findByText(advice)).toBeTruthy();
 expect(area.getByText(earlier)).toBeTruthy();
 expect(request.mock.calls.filter(([action])=>action==='queryContext')).toHaveLength(1);
 setResult(22,'刷新后新的原文引用');
 query();
 expect(await area.findByText('刷新后新的原文引用')).toBeTruthy();
 expect(area.getByText(/索引修订 #22/)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
 expect(request.mock.calls.filter(([action])=>action==='queryContext')).toHaveLength(2);
});

it('does not assert a stale result from an unknown current index revision',async()=>{
 const {area,query}=setup(undefined,21);
 query();
 expect(await area.findByText(earlier)).toBeTruthy();
 expect(area.getByText(/索引修订 #21/)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
});

it('keeps an older response without evidence revision readable, without inventing revision metadata',async()=>{
 const {area,query,request}=setup(22,undefined);
 query();
 expect(await area.findByText(earlier)).toBeTruthy();
 await waitFor(()=>expect(request.mock.calls.filter(([action])=>action==='getContextStatus').length).toBeGreaterThan(1));
 expect(area.queryByText(/索引修订 #/)).toBeNull();
 expect(area.queryByText(advice)).toBeNull();
 expect(area.getByText(hash)).toBeTruthy();
});

it('does not compare evidence from a different backend with the Rust workspace revision',async()=>{
 const {area,query,refresh}=setup(22,21,21,'older-backend');
 query();
 expect(await area.findByText(earlier)).toBeTruthy();
 await refresh();
 expect(area.getByText(/索引修订 #21/)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
});

it('ignores a high shared engine revision until this view confirms a newer revision through its own scoped read',async()=>{
 const {area,query,request,refresh,setStatus,forceSharedStatus}=setup(21,21);
 await act(async()=>query());
 expect(await area.findByText(earlier)).toBeTruthy();
 forceSharedStatus(997);
 expect(area.getByText(/索引修订 #21/)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
 setStatus(22);
 await refresh();
 expect(await area.findByText(advice)).toBeTruthy();
 forceSharedStatus(1);
 expect(area.getByText(advice)).toBeTruthy();
 expect(request.mock.calls.filter(([action])=>action==='queryContext')).toHaveLength(1);
});

it('does not compare a newly selected project’s retained citations with the previous project’s scoped or shared status',async()=>{
 const alpha='synthetic-citations-alpha',beta='synthetic-citations-beta';
 let chooseProject:((project:string)=>void)|undefined;
 let sendBeta:((value:unknown)=>void)|undefined;
 let firstBeta=true;
 let betaRevision=3;
 const request=vi.fn(async(action:string,payload:{projectRoot:string})=>{
   const project=payload.projectRoot;
   if(project!==alpha&&project!==beta)throw Error('Unexpected project');
   if(action==='getLspStatus')return {type:'lsp.status',project_root:project,servers:[],runtime:{project_root:project,servers:[]}};
   if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,active:null,records:[],operations:[]}};
   if(action==='getContextStatus'){
      if(project===beta&&firstBeta){firstBeta=false;return new Promise(resolve=>{sendBeta=resolve;});}
      return {type:'context.status',context_engine:status(project===alpha?70:betaRevision)};
   }
   if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
   throw Error('Unexpected synthetic action: '+action);
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
 const betaDraft:ContextResourceDraft={...DEFAULT_CONTEXT_DRAFT,query:'trail notes',strategy:'basic',
   results:[{file_path:'retained.md',start_line:10,end_line:11,content:'第二项目保存的引用',content_hash:hash,revision:3,sources:['lexical']}],
   resultsScope:JSON.stringify([beta,'trail notes','basic']),resultsRevisionKind:'rust-workspace'};
 function Harness(){
   const [project,setProject]=useState(alpha);
   const [engine,setEngine]=useState<Engine>();
   chooseProject=setProject;
   return <ContextEngineView projectRoot={project} engine={engine} draft={project===alpha?DEFAULT_CONTEXT_DRAFT:betaDraft} updateDraft={()=>{}} updateEngine={setEngine}/>;
 }
 render(<Harness/>);
 await screen.findByText('已建立索引');
 act(()=>chooseProject?.(beta));
 const area=within(screen.getByRole('heading',{name:'检索工作区'}).closest('section')!);
 expect(area.getByText('第二项目保存的引用')).toBeTruthy();
 expect(area.getByText(/索引修订 #3/)).toBeTruthy();
 expect(area.queryByText(advice)).toBeNull();
 await act(async()=>sendBeta?.({type:'context.status',context_engine:status(3)}));
 expect(area.queryByText(advice)).toBeNull();
 betaRevision=4;
 await act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})));
 expect(await area.findByText(advice)).toBeTruthy();
 expect(request.mock.calls.filter(([action])=>action==='queryContext')).toHaveLength(0);
});
