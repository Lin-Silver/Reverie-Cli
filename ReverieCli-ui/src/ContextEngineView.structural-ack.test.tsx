// @vitest-environment jsdom
import {useState} from 'react';
import {afterEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const root='synthetic-structural-ack';
type Status=NonNullable<WorkspaceState['context_engine']>;
const snapshot=(revision:number,files:number,vectors=42):Status&{backend:string;available:boolean}=>({
 backend:'rust',available:true,ready:true,indexing:false,files,symbols:files*2,progress:100,label:'Ready',
 automatic_retrieval:true,revision,semantic_index:{generation:1,revision:10,resource_digest:'a'.repeat(64),vectors,contract_version:1},
});
const failedStatus='Synthetic follow-up status cannot be read';
function setup(){
 let status:Status|Error=snapshot(10,7),ownId:string|undefined,complete:((value:unknown)=>void)|undefined;
 const request=vi.fn(async(action:string,payload:{projectRoot:string;operationId?:string})=>{
   if(payload.projectRoot!==root)throw Error('Unexpected synthetic project');
   if(action==='getLspStatus')return {type:'lsp.status',project_root:root,servers:[],runtime:{project_root:root,servers:[]}};
   if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,active:null,records:[],operations:[]}};
   if(action==='getContextStatus'){
     if(status instanceof Error)throw status;
     return {type:'context.status',context_engine:status};
   }
   if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
   if(action==='indexWorkspace'){
     ownId=payload.operationId;
     return new Promise(resolve=>{complete=resolve;});
   }
   throw Error('Unexpected synthetic action: '+action);
 });
 vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
 const sharedUpdates=vi.fn();
 function Harness(){
   const [engine,setEngine]=useState<Status>();
   return <ContextEngineView projectRoot={root} engine={engine} draft={DEFAULT_CONTEXT_DRAFT} updateDraft={()=>{}} updateEngine={value=>{sharedUpdates(value);setEngine(value);}}/>;
 }
 render(<Harness/>);
 const section=within(screen.getByRole('heading',{name:'工作区索引'}).closest('section')!);
 return {request,section,sharedUpdates,getMetric:(name:string)=>section.getByText(name,{selector:'dt'}).nextElementSibling?.textContent,
   begin:()=>fireEvent.click(section.getByRole('button',{name:'更新结构索引'})),
   setStatus:(next:Status|Error)=>{status=next;},
   refresh:()=>act(async()=>fireEvent.click(screen.getByRole('button',{name:'刷新'}))),
   confirm:(revision:number,files:number,scope=root,operationId=ownId,readback=snapshot(revision,files,99))=>act(async()=>{
     if(!complete)throw Error('No manual fake request');
     complete({type:'workspace.indexed',operation_id:operationId,
       result:{backend:'rust',revision,scanned:files,indexed:1,skipped:0,removed:0},workspace:{
         project_root:scope,index_ready:true,context_engine:readback,
       }});
   }),
 };
}

it('uses the successful matching structural acknowledgement when the status reread fails, without claiming new semantic counts',async()=>{
 const h=setup();
 expect(await h.section.findByText('已建立索引')).toBeTruthy();
 expect(h.getMetric('文件')).toBe('7');
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(await screen.findByText(failedStatus)).toBeTruthy();
 expect(h.getMetric('文件')).toBe('8');
 expect(h.getMetric('符号')).toBe('16');
 expect(h.getMetric('语义片段')).toBe('42');
 expect(h.sharedUpdates.mock.calls.some(([value])=>value.revision===11)).toBe(false);
 expect(h.request.mock.calls.filter(([action])=>action==='indexWorkspace')).toHaveLength(1);
 expect(new Set(h.request.mock.calls.map(([action])=>action))).toEqual(new Set([
   'getLspStatus','getSemanticResources','getContextStatus','listSettings','indexWorkspace',
 ]));
});

it('retains the confirmed structural measurement against an older reread, then yields to a newer scoped read',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 await h.confirm(11,8);
 expect(h.getMetric('文件')).toBe('8');
 h.setStatus(snapshot(12,9));
 await h.refresh();
 expect(h.getMetric('文件')).toBe('9');
 expect(h.getMetric('符号')).toBe('18');
});

it('does not let an older structural acknowledgement trump a fresher scoped status',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 h.setStatus(snapshot(12,9));
 await h.refresh();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(h.getMetric('文件')).toBe('9');
 expect(await screen.findByText(failedStatus)).toBeTruthy();
});

it.each([
 {name:'another project',project:'synthetic-other-project',operation:undefined},
 {name:'another operation',project:root,operation:'unrelated-operation'},
])('does not treat an acknowledgement for $name as this project’s new measurements',async({project,operation})=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8,project,operation);
 expect(await screen.findByText(failedStatus)).toBeTruthy();
 expect(h.getMetric('文件')).toBe('7');
 expect(h.getMetric('符号')).toBe('14');
});

it('keeps the semantic fragment count unknown when the last scoped status had a semantic diagnostic',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 const semanticError='Synthetic semantic companion catalog could not be read';
 h.setStatus({...snapshot(10,7),semantic_index:null,semantic_index_error:semanticError});
 await h.refresh();
 expect(await screen.findByText(semanticError)).toBeTruthy();
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(await screen.findByText(failedStatus)).toBeTruthy();
 expect(screen.getByText(semanticError)).toBeTruthy();
 expect(h.getMetric('文件')).toBe('8');
 expect(h.getMetric('语义片段')).toBe('—');
 expect(h.section.getByText('本次结构索引回执未确认语义片段数。')).toBeTruthy();
 expect(h.section.queryByText('语义片段数来自上次状态读取。')).toBeNull();
});

it('preserves a real historical zero when scoped native status has a healthy null semantic index',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.setStatus({...snapshot(10,7),semantic_index:null,semantic_index_error:''});
 await h.refresh();
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(await screen.findByText(failedStatus)).toBeTruthy();
 expect(h.getMetric('文件')).toBe('8');
 expect(h.getMetric('语义片段')).toBe('0');
 expect(h.section.getByText('语义片段数来自上次状态读取。')).toBeTruthy();
 expect(h.section.queryByText('本次结构索引回执未确认语义片段数。')).toBeNull();
});

it('labels counts as the attached index status even when its revision is newer than the operation result',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8,root,undefined,snapshot(12,9,99));
 expect(await screen.findByText(failedStatus)).toBeTruthy();
 expect(h.getMetric('文件')).toBe('9');
 expect(h.getMetric('符号')).toBe('18');
 expect(h.section.getByText('结构计数来自此操作随附的索引状态。')).toBeTruthy();
 expect(screen.getByText('操作完成')).toBeTruthy();
});

it('keeps confirmed structure and an unknown semantic count when a fresher scoped status clears the acknowledgement',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(h.getMetric('文件')).toBe('8');
 expect(h.section.getByText('结构计数来自此操作随附的索引状态。')).toBeTruthy();
 const semanticError='Synthetic fresh semantic status read failed';
 h.setStatus({...snapshot(12,9),semantic_index:null,semantic_index_error:semanticError});
 await h.refresh();
 expect(h.getMetric('文件')).toBe('9');
 expect(h.getMetric('符号')).toBe('18');
 expect(h.section.getByText('已建立索引')).toBeTruthy();
 expect(h.section.queryByText('结构计数来自此操作随附的索引状态。')).toBeNull();
 expect(screen.queryByText(failedStatus)).toBeNull();
 expect(screen.getByText(semanticError)).toBeTruthy();
 expect(h.getMetric('语义片段')).toBe('—');
});

it('uses zero for a successful fresh null semantic index, but not for missing legacy semantic fields',async()=>{
 const h=setup();
 await h.section.findByText('已建立索引');
 h.begin();
 h.setStatus(Error(failedStatus));
 await h.confirm(11,8);
 expect(h.getMetric('文件')).toBe('8');
 h.setStatus({...snapshot(12,9),semantic_index:null,semantic_index_error:''});
 await h.refresh();
 expect(h.getMetric('文件')).toBe('9');
 expect(h.getMetric('语义片段')).toBe('0');
 const legacy=snapshot(13,10);
 delete legacy.semantic_index;
 h.setStatus(legacy);
 await h.refresh();
 expect(h.getMetric('文件')).toBe('10');
 expect(h.getMetric('语义片段')).toBe('—');
});
