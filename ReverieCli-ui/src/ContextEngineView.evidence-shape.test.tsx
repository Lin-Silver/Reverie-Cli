// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {Component,useState,type ReactNode} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
const root='fixture/context-evidence-shape';
const status={backend:'rust',available:true,ready:true,indexing:false,revision:5,files:1,symbols:1,progress:100,label:'Ready',automatic_retrieval:true};
const hit={file_path:'local-notes.md',start_line:1,end_line:2,content:'Original synthetic excerpt',
  content_hash:'d'.repeat(64),revision:5,sources:['lexical']};
const empty='No workspace evidence was returned.';
const invalid='The search returned an invalid evidence list. Run the search again.';
class Boundary extends Component<{children:ReactNode},{failed:boolean}> {
  state={failed:false};
  static getDerivedStateFromError(){return {failed:true};}
  render(){return this.state.failed?<p>Fixture render failed</p>:this.props.children;}
}
async function setup(backend='rust'){
  let results:unknown=[];
  const request=vi.fn(async(action:string,payload:{projectRoot?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected synthetic owner');
    if(action==='getContextStatus')return {type:'context.status',context_engine:{...status,backend}};
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,
      revision:0,active:null,models:{},records:[],operations:[],inventory_errors:[],error:''}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='queryContext')return {type:'context.results',context_engine:{...status,backend},results,retrieval:{strategy:'basic'}};
    throw Error('Unexpected synthetic action '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'manual query',strategy:'basic'});
    const [engine,setEngine]=useState<WorkspaceState['context_engine']>();
    return <I18nProvider language="en-US"><ContextEngineView projectRoot={root} engine={engine} draft={draft}
      updateDraft={setDraft} updateEngine={(next,resolve)=>setEngine(current=>resolve?resolve(current):next)}/></I18nProvider>;
  }
  render(<Boundary><Harness/></Boundary>);
  await screen.findByText('Indexed');
  const area=()=>within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const query=async(next:unknown)=>{
    results=next;
    await act(async()=>fireEvent.click(area().getByRole('button',{name:'Retrieve'})));
    expect(screen.queryByText('Fixture render failed')).toBeNull();
  };
  return {area,query,queries:()=>request.mock.calls.filter(([action])=>action==='queryContext').length};
}

it.each([['null',null],['non-array object',{}],['text','not a list']])('reports malformed evidence list as a failed read, not empty: %s',async(_label,value)=>{
  const f=await setup();
  await f.query([hit]);
  expect(f.area().getByText(hit.content)).toBeTruthy();
  await f.query(value);
  expect(f.area().getByRole('alert').textContent).toBe(invalid);
  expect(f.area().queryByText(empty)).toBeNull();
  expect(f.area().queryByText(hit.content)).toBeNull();
  expect(f.queries()).toBe(2);
  await f.query([]);
  expect(f.area().getByText(empty)).toBeTruthy();
  expect(f.area().queryByText(invalid)).toBeNull();
  expect(f.queries()).toBe(3);
});

it('retains original valid evidence and marks the precise number of invalid rows',async()=>{
  const f=await setup();
  await f.query([null,hit,{...hit,file_path:'  '},{...hit,content:{unexpected:'invalid'}},{...hit,file_path:'second-note.md',content:'Second excerpt'}]);
  const area=f.area();
  expect(area.getByText('3 incomplete evidence entries were omitted. Run the search again to verify the results.')).toBeTruthy();
  expect(area.getByText('local-notes.md:1–2')).toBeTruthy();
  expect(area.getByText(hit.content)).toBeTruthy();
  expect(area.getByText('second-note.md:1–2')).toBeTruthy();
  expect(area.getByText('Second excerpt')).toBeTruthy();
  expect(area.queryByText(empty)).toBeNull();
  expect(f.queries()).toBe(1);
  await f.query([hit]);
  expect(f.area().queryByText(/evidence entries were omitted/)).toBeNull();
  expect(f.area().getByText(hit.content)).toBeTruthy();
  expect(f.queries()).toBe(2);
});

it('does not claim a confirmed empty search when every row was malformed',async()=>{
  const f=await setup();
  await f.query([{content:'missing source'},42]);
  expect(f.area().getByText('2 incomplete evidence entries were omitted. Run the search again to verify the results.')).toBeTruthy();
  expect(f.area().queryByText(empty)).toBeNull();
  expect(f.area().queryByText('missing source')).toBeNull();
  expect(f.queries()).toBe(1);
});

it('retains legacy text with an absent or malformed nonstring digest without crashing',async()=>{
  const f=await setup('legacy');
  await f.query([{...hit,content_hash:{invalid:'invalid digest'}}]);
  expect(f.area().getByText(hit.content)).toBeTruthy();
  expect(f.area().queryByText('invalid digest')).toBeNull();
  expect(f.queries()).toBe(1);
});
