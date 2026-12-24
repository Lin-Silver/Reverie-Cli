// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);

const projectRoot='C:/synthetic-memory';
const digest='b'.repeat(64);
const plan={can_import:true,diagnostic:{source_digest:digest,ownership:'verified',issues:['synthetic compatibility detail']}};
function panel(fields:Record<string,unknown>,canImport=true) {
 const mock=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
  if(action==='previewLegacyMemoryImport')return {type:'memory.import-plan',operation_id:payload.operationId,memory:{project_root:projectRoot,plan:{...plan,can_import:canImport},...fields}};
  if(action==='importLegacyMemory')return {type:'memory.mutation',operation_id:payload.operationId,memory:{project_root:projectRoot,native_revision:1,receipt:{source_digest:payload.sourceDigest,imported:1,revision:1}}};
  throw Error('unexpected '+action);
 });
 window.reverie={request:mock} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={projectRoot}/>);return mock;
}
async function preview(){
 fireEvent.click(screen.getByRole('button',{name:'预览旧库导入'}));
 const diagnostic=await screen.findByLabelText('旧库导入计划');
 expect(diagnostic.textContent).toContain('synthetic compatibility detail');
}
const actions=(mock:ReturnType<typeof panel>)=>mock.mock.calls.map(c=>c[0]);

it('retains diagnostics for an explicitly read-only kernel without an import route',async()=>{
 const request=panel({write_allowed:false});await preview();
 expect(screen.getByText('当前项目可预览旧库，但不允许写入。')).toBeTruthy();
 expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();
 expect(screen.queryByRole('dialog')).toBeNull();expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
});
it.each([{write_allowed:'true'}, {write_allowed:null}, {write_allowed:undefined}])('does not treat malformed authorization as write permission',async(fields)=>{
 const request=panel(fields);await preview();
 expect(screen.getByText('无法确认写入权限，仅可预览旧库。')).toBeTruthy();
 expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
});
it('keeps the explicit two-step review when the write grant and compatible plan are both true',async()=>{
 const request=panel({write_allowed:true});await preview();
 fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));
 const dialog=await screen.findByRole('dialog');expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
 fireEvent.keyDown(dialog,{key:'Escape'});expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
 fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));const review=await screen.findByRole('dialog');
 fireEvent.click(within(review).getByRole('button',{name:'确认导入'}));
 await screen.findByLabelText('记忆操作回执');
 expect(request.mock.calls[1]).toEqual(['importLegacyMemory',{projectRoot,operationId:expect.any(String),confirmed:true,sourceDigest:digest}]);
});
it('does not allow an incompatible plan even with explicit write permission',async()=>{
 const request=panel({write_allowed:true},false);await preview();
 expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
});
it('keeps the older kernel confirmation and does not promise that it may write',async()=>{
 const request=panel({});await preview();
 expect(screen.getByText('旧内核未提供预览权限，确认时由内核检查。')).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));
 const dialog=await screen.findByRole('dialog');expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
 fireEvent.keyDown(dialog,{key:'Escape'});expect(actions(request)).toEqual(['previewLegacyMemoryImport']);
 fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));
 fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认导入'}));
 await screen.findByLabelText('记忆操作回执');
 expect(request.mock.calls[1]).toEqual(['importLegacyMemory',{projectRoot,operationId:expect.any(String),confirmed:true,sourceDigest:digest}]);
});