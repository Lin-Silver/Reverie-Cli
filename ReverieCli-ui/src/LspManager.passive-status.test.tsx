// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { LspManager } from './LspManager';

const pageRoot='synthetic/active-project';
const canonical='C:/synthetic/active-project';
const id='manual:owned-fixture';
const readFailure='Temporary status read failed (synthetic)';
function state(runtime:'configured'|'ready'|'closed'){
  return {type:'lsp.status',project_root:canonical,
    servers:[{project_root:canonical,server_id:id,configuration_sha256:'c'.repeat(64),executable:'fixture-do-not-start.exe',
      executable_sha256:'e'.repeat(64),argument_files:[],identity_sha256:'a'.repeat(64),authorization_revision:7,trusted:true,
      enabled:true,status:'approved',command:'fixture-do-not-start.exe',args:[],cwd:canonical,env_keys:[]}],
    runtime:{project_root:canonical,servers:[{id,status:runtime},{id:'plugin:synthetic-separate',origin:'plugin',
      name:'Independent plugin status',status:'failed',error:'Independent runtime error (synthetic)'}]}};
}
function deferred(){
  let resolve!: (value:ReturnType<typeof state>)=>void;
  let reject!: (reason:unknown)=>void;
  const promise=new Promise<ReturnType<typeof state>>((done,fail)=>{resolve=done;reject=fail;});
  return {promise,resolve,reject};
}
const request=vi.fn();
const events=new Set<(message:{event:unknown})=>void>();
function mount(permitInertDisableReceipt=false){
  Object.defineProperty(window,'reverie',{configurable:true,value:{
    request:(action:string,payload:unknown)=>{
      // vi.fn is the only destination: never forward to a real bridge or authorization store.
      if(action==='getLspStatus')return request(action,payload);
      if(permitInertDisableReceipt&&action==='setLspEnabled'&&typeof payload==='object'&&payload!==null&&'enabled' in payload&&payload.enabled===false){
        return request(action,payload);
      }
      throw new Error('This mock forbids every other bridge action.');
    },
    onEvent:(listener:(message:{event:unknown})=>void)=>{events.add(listener);return()=>events.delete(listener);},
  }});
  render(<LspManager projectRoot={pageRoot}/>);
}
const emit=async (project_root=canonical,type='lsp.notification')=>{
  await act(async()=>{for(const listener of [...events])listener({event:{type,project_root}});});
};
const row=()=>within(screen.getByRole('article',{name:id}));
const expectOnlyReads=(n:number)=>{
  expect(request.mock.calls).toEqual(Array.from({length:n},()=>[ 'getLspStatus',{projectRoot:pageRoot} ]));
};
afterEach(()=>{cleanup();request.mockReset();events.clear();});

it('clears a stale passive read error when a newer same-project status replaces it',async()=>{
  request.mockResolvedValueOnce(state('configured'))
    .mockRejectedValueOnce(new Error(readFailure))
    .mockResolvedValueOnce(state('ready'));
  mount();
  await screen.findByRole('article',{name:id});
  expect(row().getByText('运行状态 · 等待首次查询')).toBeTruthy();
  await emit();
  expect((await screen.findByText(readFailure)).getAttribute('role')).toBe('alert');
  expect(row().getByText('运行状态 · 等待首次查询')).toBeTruthy();
  expectOnlyReads(2);
  await emit();
  await waitFor(()=>expect(row().getByText('运行状态 · 已就绪')).toBeTruthy());
  expect(screen.queryByText(readFailure)).toBeNull();
  expect(screen.getByText('Independent runtime error (synthetic)').getAttribute('role')).toBe('alert');
  expectOnlyReads(3);
});

it('ignores foreign notifications and obsolete same-project read failures',async()=>{
  const old=deferred();
  request.mockResolvedValueOnce(state('configured')).mockReturnValueOnce(old.promise)
    .mockResolvedValueOnce(state('closed'));
  mount();
  await screen.findByRole('article',{name:id});
  await emit('C:/synthetic/different-project');
  await emit(canonical,'other.notification');
  expectOnlyReads(1);
  await emit();
  await emit();
  await waitFor(()=>expect(row().getByText('运行状态 · 已关闭')).toBeTruthy());
  await act(async()=>old.reject(new Error('Old response from previous read')));
  expect(screen.queryByText('Old response from previous read')).toBeNull();
  expect(row().getByText('运行状态 · 已关闭')).toBeTruthy();
  expectOnlyReads(3);
});

it('discards the earlier read error only after a successful current-owner action receipt',async()=>{
  const lateRead=deferred(), receipt=deferred();
  request.mockResolvedValueOnce(state('configured')).mockRejectedValueOnce(new Error(readFailure))
    .mockReturnValueOnce(receipt.promise).mockReturnValueOnce(lateRead.promise);
  mount(true);
  await screen.findByRole('article',{name:id});
  await emit();
  expect((await screen.findByText(readFailure)).getAttribute('role')).toBe('alert');

  fireEvent.click(row().getByRole('button',{name:'停用'}));
  expect(request.mock.calls[2]).toEqual(['setLspEnabled',{
    projectRoot:pageRoot,serverId:id,identitySha256:'a'.repeat(64),authorizationRevision:7,enabled:false,
  }]);
  await emit();
  expect(request.mock.calls[3]).toEqual(['getLspStatus',{projectRoot:pageRoot}]);
  expect(screen.getByText(readFailure)).toBeTruthy();
  const updated=state('closed');
  updated.servers[0]={...updated.servers[0],enabled:false,status:'disabled',authorization_revision:8};
  await act(async()=>receipt.resolve(updated));
  expect(row().getByRole('button',{name:'在项目中启用'})).toBeTruthy();
  expect(screen.queryByText(readFailure)).toBeNull();
  expect(screen.getByText('Independent runtime error (synthetic)').getAttribute('role')).toBe('alert');
  await act(async()=>lateRead.reject(new Error('Obsolete pre-receipt read (synthetic)')));
  expect(screen.queryByText('Obsolete pre-receipt read (synthetic)')).toBeNull();
  expect(screen.queryByText(readFailure)).toBeNull();
  expect(request).toHaveBeenCalledTimes(4);
});

it('keeps an independent mock action failure and runtime warning after a successful passive read',async()=>{
  const actionFailure='Independent mocked action failure';
  const retryFailure='After-action read failed (synthetic)';
  request.mockResolvedValueOnce(state('configured')).mockRejectedValueOnce(new Error(readFailure))
    .mockRejectedValueOnce(new Error(actionFailure)).mockRejectedValueOnce(new Error(retryFailure))
    .mockResolvedValueOnce(state('ready'));
  mount(true);
  await screen.findByRole('article',{name:id});
  await emit();
  expect(await screen.findByText(readFailure)).toBeTruthy();
  fireEvent.click(row().getByRole('button',{name:'停用'}));
  expect(await screen.findByText(actionFailure)).toBeTruthy();
  expect(await screen.findByText(retryFailure)).toBeTruthy();
  await emit();
  await waitFor(()=>expect(row().getByText('运行状态 · 已就绪')).toBeTruthy());
  expect(screen.queryByText(retryFailure)).toBeNull();
  expect(screen.queryByText(readFailure)).toBeNull();
  expect(screen.getByText(actionFailure).getAttribute('role')).toBe('alert');
  expect(screen.getByText('Independent runtime error (synthetic)').getAttribute('role')).toBe('alert');
  expect(request.mock.calls.map(([action])=>action)).toEqual([
    'getLspStatus','getLspStatus','setLspEnabled','getLspStatus','getLspStatus',
  ]);
});
