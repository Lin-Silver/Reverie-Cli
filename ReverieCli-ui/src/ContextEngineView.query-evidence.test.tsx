// @vitest-environment jsdom
import {useState} from 'react';
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});

const root='synthetic-park-notes';
const hit=(file:string,content:string)=>({file_path:file,start_line:4,end_line:5,content_hash:'a'.repeat(64),content,revision:1,sources:['lexical'],score:1});
const success=(...results:Array<ReturnType<typeof hit>>)=>({type:'context.results',results,context_engine:{ready:true,files:2,symbols:3,revision:1}});
function mount(next:(query:string)=>unknown,strategy:ContextResourceDraft['strategy']='basic'){
 const request=vi.fn(async(action:string,payload:{query?:string})=>{
   switch(action){
    case 'queryContext': return next(payload.query??'');
    case 'getSemanticResources':return {semantic:{status:'resource_not_installed',available:false,active:null,records:[],operations:[]}};
    case 'getContextStatus':return {context_engine:{ready:true,files:2,symbols:3,revision:1}};
    case 'listSettings':return {settings:{items:[{key:'auto_index',value:false}]}};
    default:throw Error('Unexpected synthetic action: '+action);
   }
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
 function Harness(){
   const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'lake notes',strategy});
   return <ContextEngineView projectRoot={root} engine={undefined} draft={draft} updateDraft={setDraft} updateEngine={()=>{}}/>;
 }
 render(<Harness/>);
 const area=within(screen.getByRole('heading',{name:'检索工作区'}).closest('section')!);
 return {area,request,change:(value:string)=>fireEvent.change(area.getByRole('textbox',{name:'检索问题'}),{target:{value}}),
   submit:()=>fireEvent.click(area.getByRole('button',{name:'检索'}))};
}
it('does not present old evidence or confirmed empty under a failed new query',async()=>{
 let newer=0;
 const {area,request,change,submit}=mount(query=>{
   if(query==='lake notes')return success(hit('lake.md','Old lake note evidence'));
   if(++newer===1)throw Error('Synthetic ridge query failed');
   return success();
 });
 submit();
 expect(await area.findByText('Old lake note evidence')).toBeTruthy();
 change('ridge notes');
 expect(area.queryByText('Old lake note evidence')).toBeNull();
 submit();
 expect(await screen.findByText('Synthetic ridge query failed')).toBeTruthy();
 expect(area.queryByText('Old lake note evidence')).toBeNull();
 expect(area.queryByText('本次检索未返回工作区证据。')).toBeNull();
 submit();
 expect(await area.findByText('本次检索未返回工作区证据。')).toBeTruthy();
 expect(screen.queryByText('Synthetic ridge query failed')).toBeNull();
 expect(request.mock.calls.filter(([name])=>name==='queryContext').map(([,p])=>p.query)).toEqual(['lake notes','ridge notes','ridge notes']);
});
it('ignores a delayed successful list and its fallback notice after the search text was edited',async()=>{
 let release!:(value:ReturnType<typeof success>)=>void;
 const held=new Promise<ReturnType<typeof success>>(resolve=>{release=resolve;});
 const automaticFallback={strategy:'basic',semantic_unavailable:'resource_or_index_missing'};
 const {area,request,change,submit}=mount(query=>query==='lake notes'
   ?held:success(hit('ridge.md','Current ridge note evidence')),'auto');
 submit();
 await waitFor(()=>expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(1));
 const editor=area.getByRole('textbox',{name:'检索问题'});
 editor.focus();
 change('ridge notes');
 fireEvent.submit(editor.closest('form')!);
 expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(1);
 await act(async()=>{
   const delayed={...success(hit('lake.md','Delayed lake note evidence')),retrieval:automaticFallback};
   release(delayed);
 });
 expect(area.queryByText(/改用基础检索/)).toBeNull();
 expect(area.queryByText('Delayed lake note evidence')).toBeNull();
 expect(area.queryByText('本次检索未返回工作区证据。')).toBeNull();
 expect(document.activeElement).toBe(editor);
 submit();
 expect(await area.findByText('Current ridge note evidence')).toBeTruthy();
 expect(area.queryByText('Delayed lake note evidence')).toBeNull();
 const queryCalls=request.mock.calls.filter(([name])=>name==='queryContext').map(([,p])=>p);
 expect(queryCalls).toEqual(['lake notes','ridge notes'].map(query=>({query,strategy:'auto',projectRoot:root,operationId:expect.any(String)})));
 expect(document.activeElement).toBe(editor);
});


it('discards a failed old read after editing and shows only the explicitly retried query outcome',async()=>{
 let rejectOld!:(reason:Error)=>void;
 const held=new Promise<never>((_resolve,reject)=>{rejectOld=reject;});
 let reads=0;
 const {area,request,change,submit}=mount(query=>{
   if(query==='lake notes')return held;
   if(++reads===1)throw Error('Current ridge read failed');
   return success();
 });
 submit();
 await waitFor(()=>expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(1));
 change('ridge notes');
 await act(async()=>rejectOld(Error('Late lake read failed')));
 expect(screen.queryByText('Late lake read failed')).toBeNull();
 expect(area.queryByText('本次检索未返回工作区证据。')).toBeNull();
 expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(1);
 submit();
 expect(await area.findByText('Current ridge read failed')).toBeTruthy();
 expect(area.queryByText('本次检索未返回工作区证据。')).toBeNull();
 submit();
 expect(await area.findByText('本次检索未返回工作区证据。')).toBeTruthy();
 expect(screen.queryByText('Current ridge read failed')).toBeNull();
});
it('does not resurrect a confirmed old result after editing away and back',async()=>{
 let reads=0;
 const {area,request,change,submit}=mount(()=>++reads===1
   ?success(hit('lake.md','First lake note'))
   :success(hit('lake.md','Reread lake note')));
 submit();
 expect(await area.findByText('First lake note')).toBeTruthy();
 change('ridge notes');
 expect(area.queryByText('First lake note')).toBeNull();
 change('lake notes');
 expect(area.queryByText('First lake note')).toBeNull();
 expect(area.queryByText('本次检索未返回工作区证据。')).toBeNull();
 expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(1);
 submit();
 expect(await area.findByText('Reread lake note')).toBeTruthy();
 expect(request.mock.calls.filter(([name])=>name==='queryContext')).toHaveLength(2);
});


it('reports automatic search fallback alongside basic evidence; editing clears the earlier search diagnostic',async()=>{
 const {area,change,submit}=mount(query=>query==='lake notes'
   ?{...success(hit('lake.md','Basic result is still readable')),retrieval:{strategy:'basic',semantic_unavailable:'Synthetic private diagnostic /not-for-the-UI'}}
   :{...success(),retrieval:{strategy:'hybrid'}},'auto');
 submit();
 expect(await area.findByText('Basic result is still readable')).toBeTruthy();
 expect(area.getByText('本次仅使用基础检索。')).toBeTruthy();
 expect(area.queryByText(/not-for-the-UI/)).toBeNull();
 change('ridge notes');
 expect(area.queryByText(/使用基础检索|改用基础检索/)).toBeNull();
 submit();
 expect(await area.findByText('本次检索未返回工作区证据。')).toBeTruthy();
 expect(area.queryByText(/使用基础检索|改用基础检索/)).toBeNull();
});

it('does not report a complete no-match after automatic search used only basic retrieval',async()=>{
 const {area,submit}=mount(()=>({...success(),retrieval:{strategy:'basic',semantic_unavailable:'resource_or_index_missing'}}),'auto');
 submit();
 expect(await area.findByText('没有可用的语义资源或匹配的语义索引，已改用基础检索。')).toBeTruthy();
 expect(area.getByText('基础检索未返回证据。')).toBeTruthy();
 expect(area.queryByText('本次检索未返回工作区证据。',{exact:true})).toBeNull();
});

it('does not warn about intentionally disabled semantic retrieval on an explicit basic query',async()=>{
 const {area,submit}=mount(()=>({...success(),retrieval:{strategy:'basic',semantic_unavailable:'disabled_for_query'}}));
 submit();
 expect(await area.findByText('本次检索未返回工作区证据。')).toBeTruthy();
 expect(area.queryByText(/使用基础检索|改用基础检索/)).toBeNull();
});
it.each([
  ['no usage metadata',{}],
  ['zero-sized optional usage fields',{usage:{max_tokens:0,estimated_tokens:0}}],
  ['unconfirmed tiny usage fields',{usage:{max_tokens:1,estimated_tokens:'synthetic-usage-not-shown'}}],
])('reports no returned evidence without inferring an absent match: %s',async(_label,optional)=>{
 const {area,request,submit}=mount(()=>({...success(),...optional,
   retrieval:{strategy:'basic',semantic_unavailable:'disabled_for_query'}}));
 submit();
 expect(await area.findByText('本次检索未返回工作区证据。')).toBeTruthy();
 expect(area.queryByText('没有匹配的工作区条目。')).toBeNull();
 expect(area.queryByText(/synthetic-usage-not-shown|0 tokens/)).toBeNull();
 const calls=request.mock.calls.filter(([action])=>action==='queryContext');
 expect(calls).toHaveLength(1);
 expect(calls[0][1]).not.toHaveProperty('estimatedTokens');
});
