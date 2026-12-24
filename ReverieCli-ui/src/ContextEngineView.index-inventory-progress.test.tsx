// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import type {ContextOperation as Operation,SemanticResourcesState} from './generated/core-types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});

const root='synthetic-notes';
const semantic=(id:string,completed:number):Operation=>({operation_id:id,project_root:root,action:'indexSemanticWorkspace',phase:'embedding',completed,total:80});
function setup(inventory:Operation[],holdOwnIndex=false) {
 const listeners=new Set<(message:{event:unknown})=>void>();
 let finishIndex:((value:unknown)=>void)|undefined;
 const active={manifest_sha256:'a'.repeat(64),version:'synthetic-inventory',device:'cpu',threads:1} as const;
 const request=vi.fn(async(action:string,payload:{projectRoot:string;operationId?:string})=>{
   if(payload.projectRoot!==root)throw Error('Unexpected project');
   if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}};
   if(action==='getSemanticResources'){
     const semantic:SemanticResourcesState={status:'ready',available:true,active,previous:null,models:{},error:'',pending_restart:[],records:[],operations:inventory};
     return {type:'context.resources',semantic};
   }
   if(action==='indexSemanticWorkspace'&&holdOwnIndex)return new Promise(resolve=>{finishIndex=resolve;});
   if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:true,files:3,symbols:1,revision:2}};
   if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:true}]}};
   throw Error('Unexpected synthetic action: '+action);
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:(listener:(message:{event:unknown})=>void)=>{
   listeners.add(listener);return ()=>listeners.delete(listener);
 }});
 render(<ContextEngineView projectRoot={root} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>);
 return {request,setInventory:(next:Operation[])=>{inventory=next;},finishIndex:()=>finishIndex?.({type:'context.semantic-indexed'}),emit:(value:Operation,automatic=false)=>act(()=>{
   for(const listener of listeners)listener({event:{type:'context.progress',automatic,...value}});
 })};
}
const progress=()=>screen.getByRole('progressbar') as HTMLProgressElement;

it('uses the known phase and count from the current job inventory before any live event',async()=>{
 const {request}=setup([semantic('already-running',36)]);
 await screen.findByRole('button',{name:'停止'});
 expect(screen.getByRole('status').textContent).toContain('正在建立语义索引');
 expect(progress().value).toBe(36);
 expect(progress().max).toBe(80);
 expect(screen.getByRole('button',{name:'更新结构索引'})).toHaveProperty('disabled',true);
 const startupActions=request.mock.calls.map(([action])=>action);
 // LspManager independently reads once on mount; this test guards the index inventory reads.
 expect(startupActions.filter(action=>action==='getLspStatus')).toHaveLength(1);
 expect(startupActions.filter(action=>action!=='getLspStatus').sort()).toEqual(['getContextStatus','getSemanticResources','listSettings']);
});

it('uses a matching event without accepting another job or rolling it back on an older inventory poll',async()=>{
 const {emit,request}=setup([semantic('already-running',36)]);
 await screen.findByRole('button',{name:'停止'});
 emit(semantic('already-running',44));
 expect(progress().value).toBe(44);
 emit(semantic('retired-job',79));
 emit({...semantic('foreign-job',78),project_root:'synthetic-other-notes'});
 expect(progress().value).toBe(44);
 const reads=request.mock.calls.filter(([action])=>action==='getSemanticResources').length;
 fireEvent.click(screen.getByRole('button',{name:'刷新'}));
 await waitFor(()=>expect(request.mock.calls.filter(([action])=>action==='getSemanticResources')).toHaveLength(reads+1));
 expect(progress().value).toBe(44);
});

it('does not borrow old progress when confirmed inventory replaces the tracked job',async()=>{
 const {emit,request,setInventory}=setup([semantic('former-job',36)]);
 await screen.findByRole('button',{name:'停止'});
 emit(semantic('former-job',44));
 expect(progress().value).toBe(44);
 setInventory([{operation_id:'new-job',project_root:root,action:'indexWorkspace',phase:'structure',completed:0,total:0}]);
 const reads=request.mock.calls.filter(([action])=>action==='getSemanticResources').length;
 fireEvent.click(screen.getByRole('button',{name:'刷新'}));
 await waitFor(()=>expect(request.mock.calls.filter(([action])=>action==='getSemanticResources')).toHaveLength(reads+1));
 await waitFor(()=>expect(screen.getByRole('status').textContent).toContain('正在建立结构索引'));
 expect(screen.queryByRole('progressbar')).toBeNull();
 expect(screen.getByRole('status').textContent).not.toContain('/');
 emit(semantic('former-job',45),true);
 expect(screen.queryByRole('progressbar')).toBeNull();
});

it('never prefers a regressing same-job event over a newer known phase or count',async()=>{
 const {emit}=setup([semantic('same-job',36)]);
 await screen.findByRole('button',{name:'停止'});
 emit(semantic('same-job',44));
 expect(progress().value).toBe(44);
 emit(semantic('same-job',41));
 expect(progress().value).toBe(44);
 emit({...semantic('same-job',0),phase:'structure',total:0});
 expect(screen.getByRole('status').textContent).toContain('正在建立语义索引');
 expect(progress().value).toBe(44);
});

it('selects the exact tracked operation when its fresh inventory row is not first in the project',async()=>{
 const {request,setInventory,finishIndex}=setup([],true);
 const button=screen.getByRole('button',{name:'更新语义索引'});
 await waitFor(()=>expect(button).toHaveProperty('disabled',false));
 fireEvent.click(button);
 const ownId=request.mock.calls.find(([action])=>action==='indexSemanticWorkspace')?.[1].operationId;
 expect(ownId).toEqual(expect.any(String));
 setInventory([semantic('different-current-job',78),semantic(ownId!,23)]);
 await act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})));
 expect(progress().value).toBe(23);
 setInventory([semantic('different-current-job',79),semantic(ownId!,55)]);
 await act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})));
 expect(progress().value).toBe(55);
 setInventory([]);
 await act(async()=>finishIndex());
});

it('does not perform another inventory, status or settings read for an unrelated terminal event',async()=>{
 const {request,emit}=setup([semantic('current-job',36)]);
 await screen.findByRole('button',{name:'停止'});
 const reads=request.mock.calls.length;
 emit({...semantic('retired-job',80),phase:'finished'});
 expect(request.mock.calls).toHaveLength(reads);
 expect(progress().value).toBe(36);
});

it('does not surface an unrelated automatic operation after the tracked manual operation settles',async()=>{
 const {request,emit,finishIndex}=setup([],true);
 const button=screen.getByRole('button',{name:'更新语义索引'});
 await waitFor(()=>expect(button).toHaveProperty('disabled',false));
 fireEvent.click(button);
 expect(request.mock.calls.filter(([action])=>action==='indexSemanticWorkspace')).toHaveLength(1);
 emit({operation_id:'other-automatic-job',project_root:root,action:'watchWorkspace',phase:'structure',completed:0,total:0},true);
 expect(screen.getByRole('status').textContent).not.toContain('正在建立结构索引');
 await act(async()=>finishIndex());
 expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
 expect(button).toHaveProperty('disabled',false);
});

it('keeps a matching terminal watch row locked without presenting it as stoppable',async()=>{
 const {request,setInventory}=setup([{operation_id:'watch-completed',project_root:root,action:'watchWorkspace',phase:'finished',completed:1,total:1}]);
 const stop=await screen.findByRole('button',{name:'停止'});
 expect(screen.getByRole('status').textContent).toContain('操作完成');
 expect(screen.getByRole('button',{name:'更新结构索引'})).toHaveProperty('disabled',true);
 expect(stop).toHaveProperty('disabled',true);
 expect(screen.queryByRole('progressbar')).toBeNull();
 const reads=request.mock.calls.length;
 fireEvent.click(stop);
 expect(request.mock.calls).toHaveLength(reads);
 setInventory([{operation_id:'watch-next',project_root:root,action:'watchWorkspace',phase:'structure',completed:0,total:0}]);
 await act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'})));
 expect(screen.getByRole('button',{name:'停止'})).toHaveProperty('disabled',false);
 expect(screen.queryByRole('progressbar')).toBeNull();
});

it.each([
 ['queued','排队中',false],
 ['cancelled','已取消',true],
 ['error','阶段错误',true],
] as const)('names the returned %s index phase without changing control eligibility',async(phase,label,terminal)=>{
 const row={operation_id:'synthetic-returned-phase',project_root:root,action:'watchWorkspace',phase,completed:terminal?1:0,total:terminal?1:0};
 const {request}=setup([row]);
 const stop=await screen.findByRole('button',{name:'停止'});
 expect(screen.getByRole('status').textContent).toContain(label);
 expect(screen.getByRole('status').textContent).not.toContain('运行中');
 expect(stop).toHaveProperty('disabled',terminal);
 expect(screen.queryByRole('progressbar')).toBeNull();
 expect(request.mock.calls.every(([action])=>['getLspStatus','getContextStatus','getSemanticResources','listSettings'].includes(action))).toBe(true);
});

it('replaces a running phase with the matching cancelled event, not an unrelated job',async()=>{
 const {emit}=setup([semantic('local-running',12)]);
 await screen.findByRole('button',{name:'停止'});
 emit({...semantic('unrelated',1),phase:'cancelled',total:1});
 expect(screen.getByRole('status').textContent).toContain('正在建立语义索引');
 emit({...semantic('local-running',1),phase:'cancelled',total:1});
 expect(screen.getByRole('status').textContent).toContain('已取消');
 expect(screen.getByRole('button',{name:'停止'})).toHaveProperty('disabled',true);
 expect(screen.queryByRole('progressbar')).toBeNull();
});
