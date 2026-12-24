// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {LspManager} from './LspManager';

afterEach(cleanup);
const server={project_root:'project',server_id:'manual:fixture',configuration_sha256:'c'.repeat(64),executable:'fixture.exe',executable_sha256:'e'.repeat(64),argument_files:[{path:'fixture.mjs',sha256:'f'.repeat(64)}],identity_sha256:'a'.repeat(64),authorization_revision:7,trusted:false,enabled:false,status:'untrusted',command:'fixture.exe',args:['--token','[redacted]','fixture.mjs'],cwd:'project',env_keys:['API_KEY']};
function setup(){
  let review={...server};
  const response=()=>({type:'lsp.status',project_root:'project',servers:[{...review}],runtime:{project_root:'project',servers:[{id:server.server_id,status:'configured'},{id:'plugin:fixture',origin:'plugin',status:'failed',name:'Plugin service',error:'Plugin service disconnected'}]}});
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='getLspStatus')return response();
    if(payload.identitySha256!==review.identity_sha256||payload.authorizationRevision!==review.authorization_revision)throw Error('LSP authorization changed. Refresh and review again.');
    if(action==='setLspTrust')review={...review,trusted:payload.trusted===true,enabled:payload.trusted===true&&review.enabled,status:payload.trusted===true?'disabled':'untrusted',authorization_revision:review.authorization_revision+1};
    else if(action==='setLspEnabled')review={...review,enabled:payload.enabled===true,status:payload.enabled===true?'approved':'disabled',authorization_revision:review.authorization_revision+1};
    else throw Error(`Unexpected ${action}`);
    return response();
  });
  window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  return {request,invalidate(){review={...review,identity_sha256:'b'.repeat(64),trusted:false,enabled:false,status:'approval_invalidated',authorization_revision:9};}};
}
it('reviews redacted command identity, then trusts and enables in separate explicit actions',async()=>{
  const {request}=setup();render(<LspManager projectRoot="project"/>);
  const row=await screen.findByRole('article',{name:'manual:fixture'});
  expect(row.textContent).toContain('未信任');expect(row.textContent).toContain('API_KEY');expect(row.textContent).toContain(server.executable_sha256);
  fireEvent.click(within(row).getByRole('button',{name:'审阅并信任'}));
  const dialog=screen.getByRole('alertdialog');
  expect(dialog.textContent).toContain(server.identity_sha256);expect(dialog.textContent).toContain('[redacted]');
  expect(request.mock.calls.some(([action])=>action==='setLspTrust')).toBe(false);
  expect((within(dialog).getByRole('button',{name:'确认信任'}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅命令与固定身份'}));
  fireEvent.click(within(dialog).getByRole('button',{name:'确认信任'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('setLspTrust',{projectRoot:'project',serverId:server.server_id,identitySha256:server.identity_sha256,authorizationRevision:7,trusted:true}));
  await waitFor(()=>expect(within(row).getByRole('button',{name:'在项目中启用'})).toBeTruthy());
  expect(request.mock.calls.some(([action])=>action==='setLspEnabled')).toBe(false);
  fireEvent.click(within(row).getByRole('button',{name:'在项目中启用'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('setLspEnabled',{projectRoot:'project',serverId:server.server_id,identitySha256:server.identity_sha256,authorizationRevision:8,enabled:true}));
  await waitFor(()=>expect(within(row).getByRole('button',{name:'停用'})).toBeTruthy());
  expect(row.textContent).toContain('已授权');expect(row.textContent).toContain('等待首次查询');
  fireEvent.click(within(row).getByRole('button',{name:'撤销信任'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('setLspTrust',expect.objectContaining({authorizationRevision:9,trusted:false})));
  const plugin=screen.getByRole('article',{name:'Plugin service'});expect(plugin.textContent).toContain('Plugin service disconnected');
  expect(within(plugin).queryByRole('button',{name:'审阅并信任'})).toBeNull();
});
it('retains a real CAS error, refreshes invalidation and requires a new review',async()=>{
  const {request,invalidate}=setup();render(<LspManager projectRoot="project"/>);
  await screen.findByRole('article',{name:'manual:fixture'});
  fireEvent.click(screen.getByRole('button',{name:'审阅并信任'}));
  invalidate();fireEvent.click(screen.getByRole('checkbox',{name:'我已审阅命令与固定身份'}));fireEvent.click(screen.getByRole('button',{name:'确认信任'}));
  await screen.findByText('LSP authorization changed. Refresh and review again.');
  await screen.findByText('身份已变更，授权失效');
  expect(screen.queryByRole('alertdialog')).toBeNull();
  expect(request.mock.calls.filter(([action])=>action==='setLspTrust')).toHaveLength(1);
});
it('discards late status from a previous project without offering its trust controls',async()=>{
  let finish:((value:unknown)=>void)|undefined;
  const request=vi.fn(async(_action:string,payload:Record<string,unknown>)=>payload.projectRoot==='project'?await new Promise(resolve=>{finish=resolve;}):{type:'lsp.status',project_root:'other',servers:[],runtime:{servers:[]}});
  window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  const view=render(<LspManager projectRoot="project"/>);view.rerender(<LspManager projectRoot="other"/>);
  await screen.findByText('未配置本地语言服务。');
  finish?.({type:'lsp.status',project_root:'project',servers:[server],runtime:{servers:[]}});
  await waitFor(()=>expect(screen.queryByRole('article',{name:'manual:fixture'})).toBeNull());
});

it('does not let a pending grant from an earlier A visit block or overwrite A after A → B → A',async()=>{
  let resolveOld:((value:unknown)=>void)|undefined;
  let grants=0;
  const a={...server,project_root:'A',server_id:'manual:old'};
  const next={...a,server_id:'manual:current',identity_sha256:'b'.repeat(64),authorization_revision:8};
  const response=(project_root:string,rows:object[])=>({type:'lsp.status',project_root,servers:rows,runtime:{servers:[]}});
  let visitA=0;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='getLspStatus'){
      if(payload.projectRoot==='A')return response('A',[++visitA===1?a:next]);
      return response('B',[]);
    }
    if(action==='setLspTrust'){
      if(++grants===1)return new Promise(resolve=>{resolveOld=resolve;});
      return response('A',[{...next,trusted:true,status:'disabled',authorization_revision:9}]);
    }
    throw Error(`Unexpected ${action}`);
  });
  window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  const startGrant=async(name:string)=>{
    const row=await screen.findByRole('article',{name});
    fireEvent.click(within(row).getByRole('button'));
    const modal=screen.getByRole('alertdialog');
    fireEvent.click(within(modal).getByRole('checkbox'));
    fireEvent.submit(modal);
  };
  const view=render(<LspManager projectRoot="A"/>);
  await startGrant('manual:old');
  expect(grants).toBe(1);
  view.rerender(<LspManager projectRoot="B"/>);
  await waitFor(()=>expect(screen.queryByRole('article',{name:'manual:old'})).toBeNull());
  view.rerender(<LspManager projectRoot="A"/>);
  await startGrant('manual:current');
  expect(grants).toBe(2);
  await waitFor(()=>expect(within(screen.getByRole('article',{name:'manual:current'})).getAllByRole('button')).toHaveLength(2));
  await act(async()=>{resolveOld?.(response('A',[{...a,trusted:true,status:'disabled'}]));});
  expect(screen.queryByRole('article',{name:'manual:old'})).toBeNull();
  expect(screen.getByRole('article',{name:'manual:current'})).toBeTruthy();
});

it('keeps the granted state when an older runtime refresh resolves after the grant',async()=>{
  let finishGrant:((value:unknown)=>void)|undefined;
  let finishRefresh:((value:unknown)=>void)|undefined;
  let notify:((message:unknown)=>void)|undefined;
  let reads=0;
  const response=(review:object)=>({type:'lsp.status',project_root:'project',servers:[review],runtime:{servers:[]}});
  const request=vi.fn(async(action:string)=>{
    if(action==='getLspStatus')return ++reads===1?response(server):new Promise(resolve=>{finishRefresh=resolve;});
    if(action==='setLspTrust')return new Promise(resolve=>{finishGrant=resolve;});
    throw Error(`Unexpected ${action}`);
  });
  window.reverie={request,onEvent:(callback:(message:unknown)=>void)=>{notify=callback;return ()=>{};}} as unknown as typeof window.reverie;
  render(<LspManager projectRoot="project"/>);
  const row=await screen.findByRole('article',{name:server.server_id});
  fireEvent.click(within(row).getByRole('button'));
  const modal=screen.getByRole('alertdialog');
  fireEvent.click(within(modal).getByRole('checkbox'));
  fireEvent.submit(modal);
  await act(async()=>{notify?.({event:{type:'lsp.notification',project_root:'project'}});});
  expect(reads).toBe(2);
  await act(async()=>{finishGrant?.(response({...server,trusted:true,status:'disabled',authorization_revision:8}));});
  await act(async()=>{finishRefresh?.(response(server));});
  expect(within(row).getAllByRole('button')).toHaveLength(2);
  expect(within(row).getAllByRole('button').every(button=>!(button as HTMLButtonElement).disabled)).toBe(true);
});
