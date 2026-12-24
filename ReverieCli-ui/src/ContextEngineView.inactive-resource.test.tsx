// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,render,screen,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it('distinguishes an inactive host-listed manifest from empty and incompatible inventory without mutating anything',async()=>{
  const declaredDigest='2'.repeat(64);
  const incompatibility='Semantic resource schema, platform, model dimensions or ORT version is incompatible.';
  const base={status:'resource_not_installed',available:false,revision:0,active:null,previous:null,
    models:{embedding_loaded:false,reranker_loaded:false,status:'on_demand'},error:'',pending_restart:[],operations:[]};
  const cases=[
    {state:{...base,records:[],inventory_errors:[]},expected:'未安装语义资源',diagnostic:false},
    {state:{...base,records:[],inventory_errors:[incompatibility]},expected:'尚未启用语义资源；本次未能读取完整清单。',diagnostic:true},
    {state:{...base,records:[{manifest_sha256:declaredDigest,version:'cleanup fixture',platform:'windows',
      architecture:'x86_64',bytes:12,active:false,removal_pending:true,integrity:'cleanup_pending'}],inventory_errors:[]},
      expected:'尚未启用语义资源；有资源待移除。',diagnostic:false},
    {state:{...base,records:[],inventory_errors:[],pending_restart:[declaredDigest]},
      expected:'尚未启用语义资源；有资源待移除。',diagnostic:false},
    {state:{...base,records:[],inventory_errors:[],pending_restart:['unconfirmed entry']},
      expected:'尚未启用语义资源。',diagnostic:false},
    {state:{...base,records:[]},expected:'尚未启用语义资源。',diagnostic:false},
    {state:{...base,inventory_errors:[]},expected:'尚未启用语义资源。',diagnostic:false},
    {state:{...base,records:[{manifest_sha256:declaredDigest,version:'metadata fixture',platform:'windows',
      architecture:'x86_64',bytes:12,active:false,removal_pending:false,integrity:'manifest_verified'}],inventory_errors:[]},
      expected:'发现本地资源清单，尚未启用',diagnostic:false},
  ];
  for(const c of cases){
    const request=vi.fn(async(action:string)=>{
      if(action==='getSemanticResources')return {type:'context.resources',semantic:structuredClone(c.state)};
      if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:false,files:0,symbols:0}};
      if(action==='listSettings')return {type:'settings',settings:{items:[]}};
      if(action==='getLspStatus')return {type:'lsp.status',project_root:'synthetic-docs',servers:[],runtime:{project_root:'synthetic-docs',servers:[]}};
      throw Error('Unexpected non-read action: '+action);
    });
    vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
    const view=render(<ContextEngineView projectRoot="synthetic-docs" engine={undefined}
      draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>);
    const section=screen.getByRole('heading',{name:'本地语义资源'}).closest('section')!;
    const area=within(section);
    const status=await area.findByText(c.expected,{exact:true});
    expect(status.textContent).toBe(c.expected);
    expect(status.textContent).not.toContain(declaredDigest);
    expect(area.queryByText('已预热',{exact:true})).toBeNull();
    if(c.diagnostic){
      expect((await area.findByRole('alert')).textContent).toBe(incompatibility);
    }else expect(area.queryByRole('alert')).toBeNull();
    for(const label of ['预热模型','释放模型内存','停用语义资源']){
      expect(area.getByRole('button',{name:label})).toHaveProperty('disabled',true);
    }
    expect(request.mock.calls.filter(([action])=>action==='getSemanticResources')).toHaveLength(1);
    expect(request.mock.calls.every(([action])=>['getSemanticResources','getContextStatus','listSettings','getLspStatus'].includes(action))).toBe(true);
    view.unmount();
  }
});
