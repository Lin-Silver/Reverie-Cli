// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import {I18nProvider,type UiLanguage} from './i18n';
import type {WorkspaceState} from './types';

type Status=NonNullable<WorkspaceState['context_engine']>;
const root='fixture/structure-version-status';
const base={backend:'rust',available:true,ready:true,indexing:false,revision:4,files:3,symbols:8,
  progress:100,label:'Ready',automatic_retrieval:true};
const unknown='索引快照的结构分析版本兼容性未确认。';
const old='索引快照报告结构分析版本 7，未达到当前内核的版本要求。';
const current='Index snapshot reports structural analysis version 8 meets the kernel version requirement.';
afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks();});
const section=(language:UiLanguage='zh-CN')=>within(screen.getByRole('heading',{name:language==='en-US'?'Workspace index':'工作区索引'}).closest('section')!);
function mount(initial:unknown,language:UiLanguage='zh-CN'){
  let read=initial;
  const request=vi.fn(async(action:string,payload:{projectRoot?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected synthetic project');
    if(action==='getContextStatus'){
      if(read instanceof Error)throw read;
      return {type:'context.status',context_engine:read};
    }
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,
      revision:0,active:null,models:{},records:[],operations:[],inventory_errors:[],error:''}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    throw Error('Unexpected action in passive display test: '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [engine,setEngine]=useState<Status>();
    return <I18nProvider language={language}><ContextEngineView projectRoot={root} engine={engine} draft={DEFAULT_CONTEXT_DRAFT}
      updateDraft={()=>{}} updateEngine={next=>setEngine(next)}/></I18nProvider>;
  }
  render(<Harness/>);
  return {request,setRead:(next:unknown)=>{read=next}};
}
it('distinguishes an existing older structural index from a compatible version',async()=>{
  const {request}=mount({...base,analysis_version:7,structure_ready:false});
  await section().findByText('已建立索引');
  expect(section().getByText(old)).toBeTruthy();
  expect(section().getByText('文件',{selector:'dt'}).nextElementSibling?.textContent).toBe('3');
  expect(request.mock.calls.every(([action])=>['getContextStatus','getSemanticResources','listSettings','getLspStatus'].includes(action))).toBe(true);
});
it('reports the returned version check only, without claiming same-source verification',async()=>{
  mount({...base,analysis_version:8,structure_ready:true},'en-US');
  await section('en-US').findByText(current);
  expect(screen.queryByText(/same.source verified/i)).toBeNull();
});
it.each([{}, {analysis_version:8}, {analysis_version:'8',structure_ready:true}, {analysis_version:8,structure_ready:'true'}])
  ('keeps absent or malformed version confirmation unknown',async extra=>{
    mount({...base,...extra});
    await section().findByText('已建立索引');
    expect(section().getByText(unknown)).toBeTruthy();
  });
it('does not treat an empty revision-zero index as an older existing index',async()=>{
  mount({...base,revision:0,files:0,symbols:0,ready:false,progress:0,analysis_version:0,structure_ready:false});
  await section().findByText('尚未索引');
  expect(section().queryByText(/结构分析版本/)).toBeNull();
});
it('labels a retained previous snapshot after a failed current read, not a newly confirmed version',async()=>{
  const {setRead}=mount({...base,analysis_version:7,structure_ready:false});
  await section().findByText(old);
  setRead(new Error('Synthetic current status unavailable'));
  await act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})));
  expect(section().getByText('正在显示上次确认的索引状态。')).toBeTruthy();
  expect(section().getByText(old)).toBeTruthy();
});
