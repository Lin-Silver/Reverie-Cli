// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import {I18nProvider,type UiLanguage} from './i18n';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const reads=['getSemanticResources','getContextStatus','listSettings','getLspStatus'];
const root='synthetic-semantic-read-status';
function mount(inventory:()=>unknown,language:UiLanguage='zh-CN'){
 const request=vi.fn(async(action:string)=>{
  if(action===reads[0])return inventory();
  if(action===reads[1])return {context_engine:{ready:false,files:0,symbols:0}};
  if(action===reads[2])return {settings:{items:[{key:'auto_index',value:false}]}};
  if(action===reads[3])return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}};
  throw Error('Unexpected non-read action');
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
 const {container}=render(<I18nProvider language={language}><ContextEngineView projectRoot={root} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/></I18nProvider>);
 return {request,header:within(container.querySelector('header.page-header')! as HTMLElement),
  area:within(screen.getByRole('heading',{name:language==='en-US'?'Local semantic resources':'本地语义资源'}).closest('section')!)};
}
const resource=(status:string)=>({semantic:{
 status,available:status==='on_demand',revision:0,
 active:status==='on_demand'?{version:'fixture-ready'}:null,previous:null,records:[],operations:[],
}});
it('distinguishes a pending inventory read from a confirmed on-demand resource before any input',async()=>{
 let resolve!:(value:unknown)=>void;
 const pending=new Promise<unknown>(release=>{resolve=release;});
 const {request,area}=mount(()=>pending);
 expect(area.getByText('正在读取语义资源状态…')).toBeTruthy();
 expect(area.queryByText(/按需加载/)).toBeNull();
 await act(async()=>resolve(resource('on_demand')));
 expect(await area.findByText(/^按需加载 · fixture-ready$/)).toBeTruthy();
 expect(request.mock.calls.every(([name])=>reads.includes(name))).toBe(true);
});
it('does not treat a rejected semantic inventory read as a confirmed on-demand resource',async()=>{
 const {request,area}=mount(()=>{throw Error('Synthetic inventory read failed');});
 expect(await area.findByText('无法确认语义资源状态。')).toBeTruthy();
 expect(screen.getByText('Synthetic inventory read failed',{exact:true}).getAttribute('role')).toBe('alert');
 expect(area.queryByText(/按需加载/)).toBeNull();
 expect(request.mock.calls.every(([name])=>reads.includes(name))).toBe(true);
});
it.each([['future-state','语义资源状态未知。'],['error','不可用'],['resource_not_installed','尚未启用语义资源。']])(
 'only shows confirmed resource states as such: %s',async(status,label)=>{
  const {request,area}=mount(()=>resource(status));
  expect(await area.findByText(label,{exact:true})).toBeTruthy();
  expect(area.queryByText(/按需加载/)).toBeNull();
  expect(request.mock.calls.every(([name])=>reads.includes(name))).toBe(true);
 });
it.each([
 {language:'zh-CN',section:'本地语义资源',refresh:'刷新',ready:'已预热',warm:'预热模型',prefix:'刷新失败，显示上次读取的状态：'},
 {language:'en-US',section:'Local semantic resources',refresh:'Refresh',ready:'Warmed up',warm:'Warm up models',prefix:'Refresh failed; showing the previous status: '},
] as const)('labels retained inventory as historical only after a failed refresh in $language',async localized=>{
 let current:'old'|'error'|'fresh'='old';
 const {request,area,header}=mount(()=>{
  if(current==='error')throw Error('Synthetic inventory reread failed');
  const base=resource('on_demand');
  return {semantic:{...base.semantic,status:'ready',active:{version:current==='old'?'fixture-before':'fixture-after'}}};
 },localized.language);
 const oldStatus=localized.ready+' · fixture-before';
 expect(await area.findByText(oldStatus,{exact:true})).toBeTruthy();
 expect(area.queryByText(localized.prefix+oldStatus,{exact:true})).toBeNull();
 const warm=area.getByRole('button',{name:localized.warm}) as HTMLButtonElement;
 expect(warm.disabled).toBe(false);

 current='error';
 await act(async()=>{fireEvent.click(header.getByRole('button',{name:localized.refresh}));});
 expect(screen.getByText('Synthetic inventory reread failed',{exact:true}).getAttribute('role')).toBe('alert');
 expect(area.getByText(localized.prefix+oldStatus,{exact:true})).toBeTruthy();
 expect(area.queryByText(oldStatus,{exact:true})).toBeNull();
 expect(area.getByRole('button',{name:localized.warm})).toBe(warm);
 expect(warm.disabled).toBe(false);

 current='fresh';
 await act(async()=>{fireEvent.click(header.getByRole('button',{name:localized.refresh}));});
 expect(area.getByText(localized.ready+' · fixture-after',{exact:true})).toBeTruthy();
 expect(area.queryByText(localized.prefix+oldStatus,{exact:true})).toBeNull();
 expect(screen.queryByText('Synthetic inventory reread failed',{exact:true})).toBeNull();
 expect(request.mock.calls.filter(([name])=>name==='getSemanticResources')).toHaveLength(3);
 expect(request.mock.calls.every(([name])=>reads.includes(name))).toBe(true);
});
