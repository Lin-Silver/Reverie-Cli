// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const A='fixture/context-query-A',B='fixture/context-query-B';
const first='old search',next='new search';
const staleText='Evidence from the old search',statusError='Synthetic status refresh failed';
type Status=NonNullable<WorkspaceState['context_engine']>;
function status(revision:number):Status&{available:true;backend:'rust'} {
  return {available:true,backend:'rust',ready:true,indexing:false,files:revision,symbols:revision+20,
    revision,progress:100,label:'Ready',automatic_retrieval:true};
}
function result(revision:number,text:string){
  return {type:'context.results',context_engine:status(revision),retrieval:{strategy:'basic',semantic_unavailable:'disabled_for_query'},
    results:[{file_path:'synthetic.md',start_line:1,end_line:1,content:text,
      content_hash:'a'.repeat(64),revision,sources:['lexical']}]};
}

async function setup(){
  let statusA:Status|Error=status(9);
  let reply!:(value:ReturnType<typeof result>)=>void;
  const held=new Promise<ReturnType<typeof result>>(resolve=>{reply=resolve;});
  const request=vi.fn(async(action:string,payload:{projectRoot:string;query?:string})=>{
    if(![A,B].includes(payload.projectRoot))throw Error('Unexpected synthetic owner');
    if(action==='getContextStatus'){
      if(payload.projectRoot===A&&statusA instanceof Error)throw statusA;
      return {type:'context.status',context_engine:payload.projectRoot===B?status(15):statusA};
    }
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,
      revision:0,active:null,models:{},records:[],operations:[],inventory_errors:[],error:''}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:payload.projectRoot,runtime:{project_root:payload.projectRoot},servers:[]};
    if(action==='queryContext')return payload.projectRoot===A&&payload.query===first?held:result(11,'Explicit next query evidence');
    throw Error('Unexpected request '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Site(){
    const [state,setState]=useState<{owner:string;engine?:Status}>({owner:A});
    const [drafts,setDrafts]=useState<Record<string,ContextResourceDraft>>({[A]:{...DEFAULT_CONTEXT_DRAFT,query:first,strategy:'basic'},
      [B]:{...DEFAULT_CONTEXT_DRAFT,query:'second project',strategy:'basic'}});
    const root=state.owner;
    return <I18nProvider language="en-US"><button onClick={()=>setState({owner:B})}>Switch to B</button>
      <ContextEngineView key={root} projectRoot={root} engine={state.engine} draft={drafts[root]}
        updateDraft={v=>setDrafts(old=>({...old,[root]:v}))}
        updateEngine={(engine,resolve)=>setState(old=>old.owner===root?{...old,engine:resolve?resolve(old.engine):engine}:old)}/>
    </I18nProvider>;
  }
  render(<Site/>);
  await screen.findByText('Indexed');
  const summary=()=>within(screen.getByRole('heading',{name:'Workspace index'}).closest('section')!);
  const search=()=>within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const files=()=>summary().getByText('files',{exact:true}).nextElementSibling?.textContent;
  const launch=()=>act(async()=>fireEvent.click(search().getByRole('button',{name:'Retrieve'})));
  const refresh=()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'Refresh'})));
  const edit=()=>act(async()=>fireEvent.change(search().getByRole('textbox',{name:'Retrieval query'}),{target:{value:next}}));
  const switchToB=()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'Switch to B'})));
  const complete=()=>act(async()=>reply(result(4,staleText)));
  const queryCalls=()=>request.mock.calls.filter(([action])=>action==='queryContext').map(([,payload])=>[payload.projectRoot,payload.query]);
  return {search,files,launch,refresh,edit,switchToB,complete,queryCalls,setStatus(nextStatus:Status|Error){statusA=nextStatus;}};
}

it('does not replace the last confirmed status with a delayed query that was edited away',async()=>{
  const f=await setup();
  expect(f.files()).toBe('9');
  await f.launch();
  await f.edit();
  f.setStatus(Error(statusError));
  await f.complete();
  expect(screen.getByText(statusError)).toBeTruthy();
  expect(f.search().queryByText(staleText)).toBeNull();
  expect(f.files()).toBe('9');
  expect(f.queryCalls()).toEqual([[A,first]]);
  f.setStatus(status(11));
  await f.launch();
  expect(await f.search().findByText('Explicit next query evidence')).toBeTruthy();
  expect(f.files()).toBe('11');
  expect(f.queryCalls()).toEqual([[A,first],[A,next]]);
});

it('keeps a newer confirmed status and the independent older citation for the still-selected query',async()=>{
  const f=await setup();
  await f.launch();
  f.setStatus(status(11));
  await f.refresh();
  expect(f.files()).toBe('11');
  f.setStatus(Error(statusError));
  await f.complete();
  expect(f.search().getByText(staleText)).toBeTruthy();
  expect(f.search().getByText(/Index revision #4/)).toBeTruthy();
  expect(f.search().getByText('Showing the last successful search. The current index status could not be confirmed.')).toBeTruthy();
  expect(f.files()).toBe('11');
  expect(f.queryCalls()).toEqual([[A,first]]);
});

it('does not replace project B evidence or status when an earlier A search resolves',async()=>{
  const f=await setup();
  await f.launch();
  await f.switchToB();
  expect(f.files()).toBe('15');
  await f.launch();
  expect(await f.search().findByText('Explicit next query evidence')).toBeTruthy();
  await f.complete();
  expect(f.files()).toBe('15');
  expect(f.search().queryByText(staleText)).toBeNull();
  expect(f.queryCalls()).toEqual([[A,first],[B,'second project']]);
});
