// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';
import native from './fixtures/native-c08-memory-management.json';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
function setup(reply:Record<string,unknown>=structuredClone(native.native)) {
  const request=vi.fn(async(action:string,_payload?:Record<string,unknown>):Promise<Record<string,unknown>>=>{
    if(action==='getMemoryManagement')return {...reply,operation_id:_payload?.operationId,memory:{...(reply.memory as object),project_root:_payload?.projectRoot}};
    if(action==='stopContextOperation')return {type:'context.control',state:'stopping',operation_id:_payload?.operationId};
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{available:false,status:'resource_not_installed',revision:0,active:null,previous:null,models:{},records:[],inventory_errors:[],operations:[],pending_restart:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{files:0,symbols:0,ready:false}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:'fixture',servers:[],runtime:{project_root:'fixture',servers:[]}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    throw Error('Unexpected action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  return request;
}
const view=(projectRoot='fixture')=><ContextEngineView projectRoot={projectRoot} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>;

it('reads the exact raw management snapshot only after an explicit user action, without model projection or mutation',async()=>{
  const request=setup();render(view(native.native.memory.project_root));
  const read=await screen.findByRole('button',{name:'读取项目记忆'});
  expect(request.mock.calls.some(row=>row[0]==='getMemoryManagement')).toBe(false);
  fireEvent.click(read);await screen.findByLabelText('原始记忆快照');
  const payload=request.mock.calls.find(row=>row[0]==='getMemoryManagement')?.[1];
  expect(payload).toEqual({projectRoot:native.native.memory.project_root,operationId:expect.any(String)});
  expect(JSON.parse(screen.getByLabelText('原始记忆快照').textContent!)).toEqual(native.native.memory.snapshot);
  expect(screen.getByText('原生记忆库可用。')).toBeTruthy();
  expect(request.mock.calls.some(row=>/runPrompt|import|deleteMemory|force/.test(row[0]))).toBe(false);
  expect(screen.getByRole('button',{name:'修正 '+native.native.memory.snapshot.native_items[0].id})).toBeTruthy();
  expect(request.mock.calls.some(row=>['correctMemory','deleteMemory','importLegacyMemory','previewLegacyMemoryImport'].includes(row[0]))).toBe(false);
});

it.each([['absent',native.absent],['legacy',native.legacy]] as const)('shows the actual %s store availability and complete legacy diagnostic without initialization',async(_kind,reply)=>{
  setup(structuredClone(reply));render(view(reply.memory.project_root));
  fireEvent.click(await screen.findByRole('button',{name:'读取项目记忆'}));
  expect(await screen.findByText('原生记忆库尚不存在。')).toBeTruthy();
  expect(JSON.parse(screen.getByLabelText('原始记忆快照').textContent!)).toEqual(reply.memory.snapshot);
});

it('keeps the original read pending after Stop acknowledgement and displays its actual cancellation error',async()=>{
  const request=setup(),original=request.getMockImplementation()!;let rejectRead!:(error:Error)=>void;
  request.mockImplementation(async(action,payload)=>action==='getMemoryManagement'?new Promise((_,reject)=>{rejectRead=reject;}):original(action,payload));
  render(view());fireEvent.click(await screen.findByRole('button',{name:'读取项目记忆'}));
  const payload=request.mock.calls.find(row=>row[0]==='getMemoryManagement')?.[1];
  fireEvent.click(await screen.findByRole('button',{name:'停止读取'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('stopContextOperation',payload));
  expect(await screen.findByText('正在停止记忆读取，等待原请求结束…')).toBeTruthy();
  expect((screen.getByRole('button',{name:'读取项目记忆'}) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
  await act(async()=>{rejectRead(Error('Memory read cancelled'));});
  expect(await within(document.querySelector('.project-memory')!).findByRole('alert')).toHaveProperty('textContent','Memory read cancelled');
  expect((screen.getByRole('button',{name:'读取项目记忆'}) as HTMLButtonElement).disabled).toBe(false);
});

it('does not display an old project snapshot after the user switches projects',async()=>{
  const request=setup(),original=request.getMockImplementation()!;let finish!:(value:Record<string,unknown>)=>void;
  request.mockImplementation(async(action,payload)=>action==='getMemoryManagement'&&payload?.projectRoot==='old'?new Promise(resolve=>{finish=resolve;}):original(action,payload));
  const mounted=render(view('old'));fireEvent.click(await screen.findByRole('button',{name:'读取项目记忆'}));
  mounted.rerender(view('new'));await act(async()=>{finish(structuredClone(native.native));});
  expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));await screen.findByLabelText('原始记忆快照');
  expect(request.mock.calls.filter(row=>row[0]==='getMemoryManagement').at(-1)?.[1]?.projectRoot).toBe('new');
});

it('rejects a management reply from a different project instead of showing its raw data',async()=>{
  const request=setup(),original=request.getMockImplementation()!;
  request.mockImplementation(async(action,payload)=>action==='getMemoryManagement'?structuredClone(native.native):original(action,payload));
  render(view('other'));fireEvent.click(await screen.findByRole('button',{name:'读取项目记忆'}));
  expect(await within(document.querySelector('.project-memory')!).findByRole('alert')).toHaveProperty('textContent','内核返回了其他项目的记忆快照。');
  expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
});
