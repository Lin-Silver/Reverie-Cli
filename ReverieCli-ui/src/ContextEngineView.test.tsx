// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT} from './ContextEngineView';

const showModalDescriptor=Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype,'showModal');
afterEach(()=>{cleanup();vi.restoreAllMocks();if(showModalDescriptor)Object.defineProperty(HTMLDialogElement.prototype,'showModal',showModalDescriptor);else Reflect.deleteProperty(HTMLDialogElement.prototype,'showModal');});

function setup(integrity='cleanup_pending') {
  const digest='a'.repeat(64);
  let records=[{manifest_sha256:digest,version:'partial-fixture',platform:'windows',architecture:'x86_64',bytes:12,active:false,removal_pending:true,integrity}];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{available:false,status:'resource_not_installed',revision:7,active:null,previous:null,models:{},error:'',pending_restart:integrity==='cleanup_pending'?[]:[digest],records:structuredClone(records),inventory_errors:[],operations:[]}};
    if(action==='getContextStatus')return {type:'context.status',context_engine:{ready:false,files:0,symbols:0}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:'fixture/workspace',servers:[],runtime:{project_root:'fixture/workspace',servers:[]}};
    if(action==='listSettings')return {type:'settings',settings:{items:[]}};
    if(action==='removeSemanticResources'){
      if(payload.manifestSha256!==digest||payload.expectedRevision!==7||payload.confirmed!==true)throw Error('Retry requires the reviewed digest, revision and confirmation.');
      records=[];return {type:'context.resources',removed:true,deactivated:true,pending_restart:false};
    }
    throw Error(`Unexpected action ${action}`);
  });
  window.reverie={platform:'win32',request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  Object.defineProperty(HTMLDialogElement.prototype,'showModal',{configurable:true,value:function(this:HTMLDialogElement){this.open=true;}});
  render(<ContextEngineView projectRoot="fixture/workspace" engine={undefined} draft={{...DEFAULT_CONTEXT_DRAFT}} updateDraft={()=>{}} updateEngine={()=>{}}/>);
  return {request,digest};
}

it('shows pending cleanup after restart without deleting and requires confirmed explicit retry',async()=>{
  const {request,digest}=setup();
  await screen.findByText('partial-fixture');
  expect(screen.getByText(/等待重试删除/)).toBeTruthy();
  expect(screen.queryByText(/等待内核重启/)).toBeNull();
  expect((screen.getByRole('button',{name:'启用'}) as HTMLButtonElement).disabled).toBe(true);
  expect(request.mock.calls.some(([action])=>action==='removeSemanticResources')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'重试删除资源 partial-fixture'}));
  const dialog=await screen.findByRole('dialog');
  expect(dialog.textContent).toContain('重试删除剩余资源？');
  fireEvent.click(within(dialog).getByRole('button',{name:'取消'}));
  expect(request.mock.calls.some(([action])=>action==='removeSemanticResources')).toBe(false);
  fireEvent.click(screen.getByRole('button',{name:'重试删除资源 partial-fixture'}));
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认删除'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('removeSemanticResources',expect.objectContaining({manifestSha256:digest,expectedRevision:7,confirmed:true})));
  await waitFor(()=>expect(screen.queryByText('partial-fixture')).toBeNull());
});

it('keeps mapped-runtime restart removal distinct from cleanup retry',async()=>{
  setup('manifest_verified');await screen.findByText('partial-fixture');
  expect(screen.getByText(/等待内核重启/)).toBeTruthy();
  expect(screen.queryByText(/等待重试删除/)).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'删除资源 partial-fixture'}));
  expect((await screen.findByRole('dialog')).textContent).toContain('删除这个语义资源包？');
});
