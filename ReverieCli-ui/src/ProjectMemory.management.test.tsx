// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import fixture from './fixtures/native-c08-memory-management.json';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
const projectRoot='C:/memory-client',item={...fixture.native.memory.snapshot.native_items[0],tags:['stable','原标签']},revision=fixture.native.memory.snapshot.native_revision;
const plan={diagnostic:{source_digest:'a'.repeat(64),ownership:'owned',issues:[]},can_import:true,would_import:1,would_preserve_history:1,destination_conflicts:[],automatic_import:false};
function setup() {
  const request=vi.fn(async(action:string,payload?:Record<string,unknown>):Promise<Record<string,unknown>>=>{
    const base={operation_id:payload?.operationId,memory:{project_root:projectRoot,native_revision:revision+1}};
    if(action==='getMemoryManagement')return {...structuredClone(fixture.native),operation_id:payload?.operationId,memory:{...structuredClone(fixture.native.memory),project_root:projectRoot,snapshot:{...structuredClone(fixture.native.memory.snapshot),native_items:[structuredClone(item)]}}};
    if(action==='previewLegacyMemoryImport')return {type:'memory.import-plan',operation_id:payload?.operationId,memory:{project_root:projectRoot,native_available:true,write_allowed:true,plan:structuredClone(plan)}};
    if(action==='correctMemory')return {...base,type:'memory.mutation',memory:{...base.memory,changed:true,item:{...item,id:'corrected',content:payload?.content}}};
    if(action==='deleteMemory')return {...base,type:'memory.mutation',memory:{...base.memory,deleted:true,hard:payload?.hard??false}};
    if(action==='importLegacyMemory')return {...base,type:'memory.mutation',memory:{...base.memory,receipt:{source_digest:payload?.sourceDigest,imported:1,revision:revision+1,backup:{complete:true,sha256:'b'.repeat(64)}}}};
    if(action==='stopContextOperation')return {type:'context.control',state:'stopping',operation_id:payload?.operationId};
    throw Error('Unexpected action '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={projectRoot}/>);return request;
}
async function read(){fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));await screen.findByLabelText('原始记忆快照');}
async function edit(){await read();fireEvent.click(screen.getByRole('button',{name:'修正 '+item.id}));}
const calls=(request:ReturnType<typeof setup>,action:string)=>request.mock.calls.filter(r=>r[0]===action);

it('reviews exact correction bytes, preserved tags and revision before an explicit default-cancel confirmation',async()=>{
  const request=setup();await edit();let content='  \ufeffreplacement\r\n中😀  ';
  const textarea=screen.getByLabelText('替换正文') as HTMLTextAreaElement;textarea.setSelectionRange(0,textarea.value.length);
  fireEvent.paste(textarea,{clipboardData:{types:['text/plain'],getData:()=>content}});
  fireEvent.change(textarea,{target:{value:textarea.value+'!'}});content+='!';
  expect(screen.getByLabelText('标签 JSON')).toHaveProperty('value',JSON.stringify(item.tags));
  fireEvent.click(screen.getByRole('button',{name:'审阅修正'}));
  const dialog=await screen.findByRole('dialog');expect(dialog.classList.contains('form-modal')).toBe(true);expect(document.activeElement).toBe(within(dialog).getByRole('button',{name:'取消'}));
  expect(JSON.parse(within(dialog).getByLabelText('确认提案').textContent!)).toMatchObject({projectRoot,memoryId:item.id,expectedNativeRevision:revision,content,tags:item.tags});
  expect(calls(request,'correctMemory')).toHaveLength(0);fireEvent.keyDown(dialog,{key:'Escape'});expect(screen.queryByRole('dialog')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'审阅修正'}));fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认修正'}));
  await screen.findByLabelText('记忆操作回执');expect(calls(request,'correctMemory')).toEqual([['correctMemory',{projectRoot,operationId:expect.any(String),memoryId:item.id,expectedNativeRevision:revision,content,tags:item.tags,confirmed:true}]]);
  expect(calls(request,'getMemoryManagement')).toHaveLength(1);expect(screen.queryByRole('button',{name:'修正 '+item.id})).toBeNull();
});

it.each([false,true])('requires explicit reviewed deletion and sends hard=%s without inventing an actor',async hard=>{
  const request=setup();await read();fireEvent.click(screen.getByRole('button',{name:'删除 '+item.id}));
  const checkbox=screen.getByRole('checkbox',{name:'硬删除'});expect(checkbox).toHaveProperty('checked',false);if(hard)fireEvent.click(checkbox);
  expect(screen.getByText('硬删除不是安全擦除，不删除会话原文或来源事件。')).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'审阅删除'}));const dialog=await screen.findByRole('dialog');
  expect(JSON.parse(within(dialog).getByLabelText('确认提案').textContent!)).toMatchObject({projectRoot,memoryId:item.id,expectedNativeRevision:revision,hard});
  expect(calls(request,'deleteMemory')).toHaveLength(0);fireEvent.click(within(dialog).getByRole('button',{name:'确认删除'}));
  await screen.findByLabelText('记忆操作回执');expect(calls(request,'deleteMemory')[0]?.[1]).toEqual({projectRoot,operationId:expect.any(String),memoryId:item.id,expectedNativeRevision:revision,hard,confirmed:true});
});

it('keeps a mutation pending after Stop acknowledgement and honors its actual late committed result',async()=>{
  const request=setup(),original=request.getMockImplementation()!;let finish!:(value:Record<string,unknown>)=>void;
  request.mockImplementation((action,payload)=>action==='deleteMemory'?new Promise(resolve=>{finish=resolve;}):original(action,payload));
  await read();fireEvent.click(screen.getByRole('button',{name:'删除 '+item.id}));fireEvent.click(screen.getByRole('button',{name:'审阅删除'}));fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认删除'}));
  const payload=calls(request,'deleteMemory')[0]?.[1];fireEvent.click(await screen.findByRole('button',{name:'停止操作'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('stopContextOperation',{projectRoot,operationId:payload?.operationId}));
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();expect(screen.getByRole('button',{name:'读取项目记忆'})).toHaveProperty('disabled',true);
  await act(async()=>{finish({type:'memory.mutation',operation_id:payload?.operationId,memory:{project_root:projectRoot,native_revision:2,deleted:true,hard:false}});});
  expect(await screen.findByText('记忆删除已提交。')).toBeTruthy();expect(calls(request,'deleteMemory')).toHaveLength(1);
});

it('invalidates a stale snapshot on a native revision conflict without automatic rebasing or retry',async()=>{
  const request=setup(),original=request.getMockImplementation()!;request.mockImplementation((action,payload)=>action==='correctMemory'?Promise.reject(Error('Memory revision conflict: expected 1, current 2')):original(action,payload));
  await edit();fireEvent.click(screen.getByRole('button',{name:'审阅修正'}));fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认修正'}));
  expect(await screen.findByRole('alert')).toHaveProperty('textContent',expect.stringContaining('expected 1, current 2'));
  expect(calls(request,'correctMemory')).toHaveLength(1);expect(calls(request,'getMemoryManagement')).toHaveLength(1);expect(screen.queryByRole('button',{name:'修正 '+item.id})).toBeNull();
  expect(screen.getByText('请重新读取核对结果，不要自动重试。')).toBeTruthy();
});

it.each([['correctMemory','changed'],['deleteMemory','deleted']] as const)('does not report an unchanged %s response as a committed change',async(action,field)=>{
  const request=setup(),original=request.getMockImplementation()!;request.mockImplementation((a,p)=>a===action?Promise.resolve({type:'memory.mutation',operation_id:p?.operationId,memory:{project_root:projectRoot,native_revision:revision,[field]:false,item:null}}):original(a,p));
  await read();const verb=action==='correctMemory'?'修正':'删除';fireEvent.click(screen.getByRole('button',{name:verb+' '+item.id}));fireEvent.click(screen.getByRole('button',{name:'审阅'+verb}));fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认'+verb}));
  expect(await screen.findByText('内核没有修改该记忆。')).toBeTruthy();expect(screen.queryByText('记忆'+verb+'已提交。')).toBeNull();
});

it('previews the complete native import plan and sends its exact digest only after explicit review',async()=>{
  const request=setup();fireEvent.click(screen.getByRole('button',{name:'预览旧库导入'}));
  expect(JSON.parse((await screen.findByLabelText('旧库导入计划')).textContent!)).toEqual(plan);expect(calls(request,'importLegacyMemory')).toHaveLength(0);
  fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));const dialog=await screen.findByRole('dialog');expect(document.activeElement).toBe(within(dialog).getByRole('button',{name:'取消'}));
  expect(within(dialog).getByLabelText('确认提案').textContent).toContain(plan.diagnostic.source_digest);fireEvent.click(within(dialog).getByRole('button',{name:'确认导入'}));
  await screen.findByLabelText('记忆操作回执');expect(calls(request,'importLegacyMemory')[0]?.[1]).toEqual({projectRoot,operationId:expect.any(String),sourceDigest:plan.diagnostic.source_digest,confirmed:true});
});

it('shows a blocked ownership plan without granting import or initializing a store',async()=>{
  const request=setup(),original=request.getMockImplementation()!;request.mockImplementation((action,payload)=>action==='previewLegacyMemoryImport'?Promise.resolve({type:'memory.import-plan',operation_id:payload?.operationId,memory:{project_root:projectRoot,native_available:false,plan:{...plan,can_import:false,diagnostic:{...plan.diagnostic,ownership:'unknown',issues:['owner unresolved']}}}}):original(action,payload));
  fireEvent.click(screen.getByRole('button',{name:'预览旧库导入'}));expect((await screen.findByLabelText('旧库导入计划')).textContent).toContain('owner unresolved');expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();
  expect(calls(request,'importLegacyMemory')).toHaveLength(0);expect(calls(request,'getMemoryManagement')).toHaveLength(0);
});

it('rejects invalid tag JSON before review and preserves the replacement draft',async()=>{
  const request=setup();await edit();fireEvent.change(screen.getByLabelText('标签 JSON'),{target:{value:'[true]'}});fireEvent.click(screen.getByRole('button',{name:'审阅修正'}));
  expect(await screen.findByRole('alert')).toHaveProperty('textContent','标签必须是 JSON 字符串数组。');expect(screen.queryByRole('dialog')).toBeNull();expect(calls(request,'correctMemory')).toHaveLength(0);expect(screen.getByLabelText('替换正文')).toHaveProperty('value',item.content);
});

it.each(['deleted','superseded'])('allows explicit hard deletion of a %s raw item while correction remains disabled',async status=>{
  const request=setup(),original=request.getMockImplementation()!;
  request.mockImplementation(async(action,payload)=>{const response=await original(action,payload);if(action==='getMemoryManagement'){const memory=response.memory as typeof fixture.native.memory;memory.snapshot.native_items[0].status=status;}return response;});
  await read();expect(screen.getByRole('button',{name:'修正 '+item.id})).toHaveProperty('disabled',true);
  expect(screen.getByRole('button',{name:'删除 '+item.id})).toHaveProperty('disabled',false);fireEvent.click(screen.getByRole('button',{name:'删除 '+item.id}));
  fireEvent.click(screen.getByRole('checkbox',{name:'硬删除'}));fireEvent.click(screen.getByRole('button',{name:'审阅删除'}));
  const dialog=await screen.findByRole('dialog');expect(JSON.parse(within(dialog).getByLabelText('确认提案').textContent!)).toMatchObject({hard:true,original:{status},expectedNativeRevision:revision});
  expect(calls(request,'deleteMemory')).toHaveLength(0);fireEvent.click(within(dialog).getByRole('button',{name:'确认删除'}));
  await screen.findByLabelText('记忆操作回执');expect(calls(request,'deleteMemory')[0]?.[1]).toMatchObject({memoryId:item.id,hard:true,confirmed:true,expectedNativeRevision:revision});
});

it('does not claim a new deletion commit when native reports an already deleted item at the same revision',async()=>{
  const request=setup(),original=request.getMockImplementation()!;request.mockImplementation(async(action,payload)=>{
    if(action==='deleteMemory')return {type:'memory.mutation',operation_id:payload?.operationId,memory:{project_root:projectRoot,native_revision:revision,deleted:true,hard:false}};
    if(action==='getMemoryManagement')return {...structuredClone(fixture.native),operation_id:payload?.operationId,memory:{...structuredClone(fixture.native.memory),project_root:projectRoot,snapshot:{...structuredClone(fixture.native.memory.snapshot),native_items:[{...item,status:'deleted'}]}}};
    return original(action,payload);
  });
  await read();fireEvent.click(screen.getByRole('button',{name:'删除 '+item.id}));fireEvent.click(screen.getByRole('button',{name:'审阅删除'}));fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认删除'}));
  expect(await screen.findByText('内核没有修改该记忆。')).toBeTruthy();expect(screen.queryByText('记忆删除已提交。')).toBeNull();expect(calls(request,'deleteMemory')).toHaveLength(1);
});
