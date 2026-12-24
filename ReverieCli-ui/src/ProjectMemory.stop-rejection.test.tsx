// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/fixture-memory-stop';
type Payload={operationId:string;projectRoot:string};
type Deferred={id:string;resolve:(reply:unknown)=>void;reject:(error:Error)=>void};
function fixture(language:'zh-CN'|'en-US'='zh-CN'){
 const origins:Deferred[]=[],stops:Deferred[]=[];
 const request=vi.fn((action:string,p:Payload)=>{
  expect(p.projectRoot).toBe(root);
  const queue=action==='getMemoryManagement'||action==='previewLegacyMemoryImport'||action==='deleteMemory'?origins:action==='stopContextOperation'?stops:null;
  if(!queue)throw Error('Unexpected synthetic action '+action);
  return new Promise((resolve,reject)=>queue.push({id:p.operationId,resolve,reject}));
 });
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 const send=(name:string)=>fireEvent.click(screen.getByRole('button',{name}));
 const calls=()=>request.mock.calls.map(([action,payload])=>[action,payload.operationId]);
 return {origins,stops,send,calls};
}
const native=(operation_id:string,revision=2)=>({type:'memory.management',operation_id,memory:{project_root:root,
 native_available:true,snapshot:{native_revision:revision,native_items:[]}}});
const preview=(operation_id:string)=>({type:'memory.import-plan',operation_id,memory:{project_root:root,native_available:false,write_allowed:false,
 plan:{can_import:false,diagnostic:{present:false,ownership:'absent',record_count:0,issues:[]}}}});
const stopAck=(operation_id:string)=>({type:'context.control',operation_id,state:'stopping'});

it('discards a failed stop transport after the pending deletion actually commits',async()=>{
 const f=fixture();f.send('读取项目记忆');
 const reply=native(f.origins[0].id);
 await act(async()=>f.origins[0].resolve({...reply,memory:{...reply.memory,snapshot:{native_revision:2,
   native_items:[{id:'one',status:'active',scope:'project',version:1,content:'first',tags:[]}]}}}));
 f.send('删除 one');f.send('审阅删除');f.send('确认删除');f.send('停止操作');
 const id=f.origins[1].id;
 await act(async()=>f.stops[0].reject(Error('Stop transport failure')));
 expect((await screen.findByRole('alert')).textContent).toContain('Stop transport failure');
 await act(async()=>f.origins[1].resolve({type:'memory.mutation',operation_id:id,
   memory:{project_root:root,native_revision:3,deleted:true,hard:false}}));
 expect(await screen.findByText('记忆删除已提交。')).toBeTruthy();
 expect(screen.queryByRole('alert')).toBeNull();
 expect(f.calls().filter(([action])=>action==='deleteMemory')).toHaveLength(1);
});

it('does not keep a failed stop transport message beside a successful original memory read',async()=>{
 const f=fixture();f.send('读取项目记忆');f.send('停止读取');
 const id=f.origins[0].id;expect(f.stops[0].id).toBe(id);
 await act(async()=>f.stops[0].reject(Error('Synthetic stop transport failure')));
 const notice=(await screen.findByRole('alert')).textContent;
 expect((screen.getByRole('button',{name:'读取项目记忆'}) as HTMLButtonElement).disabled).toBe(true);
 await act(async()=>f.origins[0].resolve(native(id)));
 expect(JSON.parse((await screen.findByLabelText('原始记忆快照')).textContent!).native_revision).toBe(2);
 expect(screen.queryByRole('alert')).toBeNull();
 expect(notice).toContain('无法确认停止请求；仍在等待原请求结束。');
 expect(notice).toContain('Synthetic stop transport failure');
 expect(f.calls()).toEqual([['getMemoryManagement',id],['stopContextOperation',id]]);
});

it('a preview stop can be retried, and the original cancellation error is not discarded',async()=>{
 const f=fixture('en-US');f.send('Preview legacy import');f.send('Stop preview');
 const id=f.origins[0].id;
 await act(async()=>f.stops[0].reject(Error('Synthetic first stop reply lost')));
 const notice=(await screen.findByRole('alert')).textContent;
 f.send('Stop preview');
 expect(screen.queryByRole('alert')).toBeNull();
 expect(notice).toContain('Could not confirm the stop request. Still waiting for the original request.');
 await act(async()=>f.stops[1].resolve(stopAck(id)));
 expect((screen.getByRole('button',{name:'Preview legacy import'}) as HTMLButtonElement).disabled).toBe(true);
 await act(async()=>f.origins[0].reject(Error('Synthetic original preview cancelled')));
 expect((await screen.findByRole('alert')).textContent).toBe('Synthetic original preview cancelled');
 f.send('Preview legacy import');const next=f.origins[1].id;
 await act(async()=>f.origins[1].resolve(preview(next)));
 expect(await screen.findByLabelText('Legacy import plan')).toBeTruthy();
 expect(screen.queryByRole('alert')).toBeNull();
 expect(next).not.toBe(id);
 expect(f.calls()).toEqual([['previewLegacyMemoryImport',id],['stopContextOperation',id],['stopContextOperation',id],['previewLegacyMemoryImport',next]]);
});

it('ignores a late rejection from a prior Stop after another read starts',async()=>{
 const f=fixture();f.send('读取项目记忆');f.send('停止读取');
 const first=f.origins[0].id;
 await act(async()=>f.origins[0].resolve(native(first,2)));
 await screen.findByLabelText('原始记忆快照');
 f.send('读取项目记忆');const second=f.origins[1].id;
 await act(async()=>f.stops[0].reject(Error('Synthetic stale stop reply')));
 expect(screen.queryByRole('alert')).toBeNull();
 expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
 await act(async()=>f.origins[1].resolve(native(second,3)));
 expect(JSON.parse((await screen.findByLabelText('原始记忆快照')).textContent!).native_revision).toBe(3);
 expect(f.calls()).toEqual([['getMemoryManagement',first],['stopContextOperation',first],['getMemoryManagement',second]]);
});
