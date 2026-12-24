// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import {I18nProvider,type UiLanguage} from './i18n';
vi.mock('./LspManager',()=>({LspManager:()=>null}));
vi.mock('./ProjectMemory',()=>({ProjectMemory:()=>null}));
afterEach(cleanup);
const root='C:/synthetic-model-status';
const marker='untrusted private runtime diagnostic';
const inventory=(models:Record<string,unknown>,extra:Record<string,unknown>={})=>({
  status:models.status,available:true,active:{version:'fixture'},records:[],operations:[],inventory_errors:[],error:'',models,...extra,
});
function fixture(first:ReturnType<typeof inventory>,language:UiLanguage='en-US'){
  let state=first,fail=false;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root)throw Error('Unexpected owner');
    if(action==='getContextStatus')return {type:'context.status',context_engine:{available:true,backend:'rust',ready:false,revision:0,files:0,symbols:0}};
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='getSemanticResources'){if(fail)throw Error('Synthetic inventory refresh failed.');return {type:'context.resources',semantic:state};}
    throw Error('Unexpected fixture action '+action);
  });
  window.reverie={platform:'win32',onEvent:()=>()=>{},request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ContextEngineView projectRoot={root} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/></I18nProvider>);
  return {request,async change(next:typeof state,unavailable=false){state=next;fail=unavailable;await act(async()=>fireEvent.click(screen.getByRole('button',{name:language==='en-US'?'Refresh':'刷新'})));}};
}
it('distinguishes a loaded encoder from a still unloaded reranker, including after the reranker loads',async()=>{
  const h=fixture(inventory({status:'on_demand',embedding_loaded:true,reranker_loaded:false}));
  expect(await screen.findByText('Embedding model: loaded · Reranker: not loaded')).toBeTruthy();
  await h.change(inventory({status:'ready',embedding_loaded:true,reranker_loaded:true}));
  expect(screen.getByText('Embedding model: loaded · Reranker: loaded')).toBeTruthy();
  expect(screen.queryByText(/Reranker: not loaded/)).toBeNull();
  expect(h.request.mock.calls.every(([action])=>['getContextStatus','getSemanticResources','listSettings'].includes(action))).toBe(true);
});
it('distinguishes explicit false from an omitted/non-boolean model state and translates the actual snapshot',async()=>{
  const h=fixture(inventory({status:'on_demand',embedding_loaded:false}),'zh-CN');
  expect(await screen.findByText('嵌入模型：未加载 · 重排模型：未知')).toBeTruthy();
  await h.change(inventory({status:'on_demand',embedding_loaded:'yes',reranker_loaded:true}));
  expect(screen.getByText('嵌入模型：未知 · 重排模型：已加载')).toBeTruthy();
});
it('shows the model-layer failure without displaying the nested raw error; a later healthy status clears it',async()=>{
  const h=fixture(inventory({status:'error',available:false,error:marker}));
  expect(await screen.findByText('Could not read the model runtime status.')).toBeTruthy();
  expect(screen.queryByText(marker)).toBeNull();
  await h.change(inventory({status:'on_demand',embedding_loaded:false,reranker_loaded:false}));
  expect(screen.queryByText('Could not read the model runtime status.')).toBeNull();
  expect(screen.getByText('Embedding model: not loaded · Reranker: not loaded')).toBeTruthy();
});
it('does not present old, inactive, busy, or unknown statuses as current model residency',async()=>{
  const good=inventory({status:'ready',embedding_loaded:true,reranker_loaded:true});
  const h=fixture(good);
  expect(await screen.findByText('Embedding model: loaded · Reranker: loaded')).toBeTruthy();
  for(const [state,fail] of [
    [good,true],
    [inventory({status:'on_demand',embedding_loaded:false,reranker_loaded:false},{active:null,available:false,status:'resource_not_installed'}),false],
    [inventory({status:'busy',embedding_loaded:null,reranker_loaded:null}),false],
    [inventory({status:'something-else',embedding_loaded:true,reranker_loaded:true}),false],
  ] as const){await h.change(state,fail);expect(screen.queryByText(/^Embedding model:/)).toBeNull();}
});
