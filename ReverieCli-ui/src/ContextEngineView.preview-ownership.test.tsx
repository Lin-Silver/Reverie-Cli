// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
const alpha='fixture/preview-alpha',beta='fixture/preview-beta';
const digestA='a'.repeat(64),digestB='b'.repeat(64);
const denied='当前项目可预览旧库，但不允许写入。';
const legacy='旧内核未提供预览权限，确认时由内核检查。';
type Policy='read-only'|'legacy';
const plan=(digest:string,items:number)=>({can_import:true,would_import:items,destination_conflicts:[],automatic_import:false,
  diagnostic:{source_digest:digest,ownership:'verified',issues:[]}});
function setup(){
  const pending=new Map<string,{payload:Record<string,unknown>;resolve:(value:unknown)=>void}>();
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    const project=String(payload.projectRoot);
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',models:{},records:[],operations:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:false,files:0,symbols:0}};
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:project,servers:[],runtime:{project_root:project,servers:[]}};
    if(action==='previewLegacyMemoryImport')return new Promise(resolve=>{if(pending.has(project))throw Error('Duplicated mock preview');pending.set(project,{payload,resolve});});
    throw Error('Unexpected state-changing mock action '+action);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  const view=(projectRoot:string)=><ContextEngineView projectRoot={projectRoot} engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>;
  const handle=render(view(alpha));
  const select=(project:string)=>handle.rerender(view(project));
  const begin=async(project:string)=>{
    fireEvent.click(screen.getByRole('button',{name:'预览旧库导入'}));
    await waitFor(()=>expect(pending.has(project)).toBe(true));
    const payload=pending.get(project)!.payload;
    expect(payload).toEqual({projectRoot:project,operationId:expect.any(String)});
    return payload.operationId;
  };
  const deliver=async(project:string,policy:Policy,digest:string,items:number)=>{
    const {payload,resolve}=pending.get(project)!;pending.delete(project);
    const flags=policy==='read-only'?{write_allowed:false,write_denial:'permission_or_settings'}:{};
    await act(async()=>resolve({type:'memory.import-plan',operation_id:payload.operationId,memory:{
      project_root:project,native_available:false,plan:plan(digest,items),...flags,
    }}));
  };
  const onlyPreviewAndReads=()=>expect(request.mock.calls.every(([a])=>[
      'getSemanticResources','getContextStatus','listSettings','getLspStatus','previewLegacyMemoryImport',
  ].includes(a))).toBe(true);
  return {select,begin,deliver,onlyPreviewAndReads};
}
function assertCurrentPlan(digest:string,count:number,policy:Policy){
  const node=screen.getByLabelText('旧库导入计划');
  expect(JSON.parse(node.textContent!)).toEqual(plan(digest,count));
  expect(screen.getByText(policy==='read-only'?denied:legacy)).toBeTruthy();
  expect(screen.queryByText(policy==='read-only'?legacy:denied)).toBeNull();
  expect(Boolean(screen.queryByRole('button',{name:'审阅导入'}))).toBe(policy==='legacy');
}
it.each([
  ['read-only','legacy'],['legacy','read-only'],
] as const)('keeps the selected project’s %s→%s preview and never combines the late plan or policy',async(oldPolicy,newPolicy)=>{
  const h=setup();
  const a=await h.begin(alpha);
  h.select(beta);
  expect(screen.queryByLabelText('旧库导入计划')).toBeNull();
  expect(screen.queryByText(denied)).toBeNull();
  expect(screen.queryByText(legacy)).toBeNull();
  const b=await h.begin(beta);expect(a).not.toBe(b);
  await h.deliver(beta,newPolicy,digestB,8);assertCurrentPlan(digestB,8,newPolicy);
  await h.deliver(alpha,oldPolicy,digestA,3);assertCurrentPlan(digestB,8,newPolicy);
  expect(screen.queryByRole('dialog')).toBeNull();
  h.onlyPreviewAndReads();
});
it('closes an unconfirmed older-kernel review when choosing another project, then shows only the new read-only preview',async()=>{
  const h=setup();await h.begin(alpha);
  await h.deliver(alpha,'legacy',digestA,3);assertCurrentPlan(digestA,3,'legacy');
  fireEvent.click(screen.getByRole('button',{name:'审阅导入'}));
  const dialog=await screen.findByRole('dialog');
  const proposal=JSON.parse(within(dialog).getByLabelText('确认提案').textContent!);
  expect(proposal).toMatchObject({projectRoot:alpha,sourceDigest:digestA,plan:plan(digestA,3)});
  expect(document.activeElement).toBe(within(dialog).getByRole('button',{name:'取消'}));
  // Simulate selecting another workspace outside this panel; never press its confirm button.
  h.select(beta);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.queryByLabelText('旧库导入计划')).toBeNull();
  expect(screen.queryByText(legacy)).toBeNull();
  await h.begin(beta);
  await h.deliver(beta,'read-only',digestB,8);assertCurrentPlan(digestB,8,'read-only');
  h.onlyPreviewAndReads();
});
