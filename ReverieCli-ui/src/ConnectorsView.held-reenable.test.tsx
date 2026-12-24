// @vitest-environment jsdom
import {act, cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import {useConnectors} from './connector-state';
import {I18nProvider} from './i18n';

afterEach(cleanup);
const root='fixture/project';
const id='manual:fixture-A';
const oldUri='fixture://retired-capability';
const newUri='fixture://fresh-capability';

async function exercise(reportRevision:boolean,scenario:'late success'|'late error'|'lagging re-list'='late success') {
  let revision=1;
  let enabled=true;
  let refreshes=0,lists=0;
  let resolveOld:((reply:unknown)=>void)|undefined; let rejectOld:((reason:Error)=>void)|undefined;
  let oldOperationId:unknown;
  const server=()=>({id, name:'Ordinary fixture A', origin:'manual', type:'stdio',
    enabled, trust:true, command:'', args_count:0, url:'', cwd:'', timeout:1000,
    env_keys:[], header_keys:[], credential_configured:false, includeTools:[], excludeTools:[],
    includeModes:[], excludeModes:[], fingerprint:'a'.repeat(64),
  });
  const reply=(operation_id:unknown, uri:string)=>({type:'mcp.result', operation_id,
    mcp_diagnostics:[], authorization_diagnostics:[], mcp:{
      servers:[{id, enabled:true, trust:true, status:'ready'}], tools:[], resources:[{server_id:id,uri}],
      resource_templates:[], prompts:[], client_capabilities:{},
    },
  });
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(root);
    if(action==='listMcp'){lists++;if(lists===4&&scenario==='lagging re-list')return {type:'mcp',operation_id:'older-list',mcp:{revision:2,path:'fixture',readable:true,servers:[],diagnostics:[]},servers:[{...server(),enabled:false}],effective_server_ids:[]};return {type:'mcp',operation_id:'fixture-list',
      mcp:{...(reportRevision?{revision}:{}),path:'fixture',readable:true,servers:[],diagnostics:[]},
      servers:[server()],effective_server_ids:enabled?[id]:[]};}
    if(action!=='refreshMcp')throw new Error('Unexpected mocked operation '+action);
    refreshes++;
    if(refreshes===1){
      oldOperationId=payload.operation_id;
      return await new Promise<unknown>((resolve,reject)=>{resolveOld=resolve;rejectOld=reject;});
    }
    return reply(payload.operation_id,newUri);
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Fixture(){
    const ctl=useConnectors(true,root,true);
    return <I18nProvider language="en-US"><output aria-label="fixture revision">{ctl.state?.management?.mcp.revision}</output><ConnectorsView controller={ctl} mcpOnly/></I18nProvider>;
  }
  const {container}=render(<Fixture/>);
  await screen.findByRole('heading',{name:'Ordinary fixture A'});
  const detail=within(container.querySelector<HTMLElement>('.connector-detail')!);
  const detailHeader=()=>container.querySelector('.connector-detail > header > span')?.textContent;
  const readStatus=container.querySelector<HTMLButtonElement>('.page-heading button.secondary-button')!;
  const refresh=container.querySelector<HTMLButtonElement>('.page-heading button.primary-button')!;
  const expectRevision=(n:number)=>waitFor(()=>expect(screen.getByLabelText('fixture revision').textContent).toBe(reportRevision?String(n):''));
  fireEvent.click(refresh);
  await waitFor(()=>expect(resolveOld).toBeDefined());
  expect(refresh.disabled).toBe(true);
  expect(readStatus.disabled).toBe(false);
  expect(detailHeader()).not.toMatch(/^(Connection healthy|连接正常)$/);
  const checkbox=detail.getAllByRole<HTMLInputElement>('checkbox')[1]!;

  revision=2; enabled=false;  // State from another writer, represented only in the mock.
  fireEvent.click(readStatus);
  await expectRevision(2);
  await waitFor(()=>expect(checkbox.checked).toBe(false));
  expect(detailHeader()).toMatch(/Disabled|已禁用/);

  revision=3; enabled=true;
  fireEvent.click(readStatus);
  await expectRevision(3);
  await waitFor(()=>expect(checkbox.checked).toBe(true));
  expect(detailHeader()).not.toMatch(/^(Connection healthy|连接正常)$/);

  await act(async()=>{if(scenario==='late error')rejectOld!(new Error('Obsolete refresh error'));else resolveOld!(reply(oldOperationId,oldUri));});
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','listMcp','listMcp']);
  await expectRevision(3);
  expect(detailHeader()).not.toMatch(/^(Connection healthy|连接正常)$/);
  expect(detail.queryByText(/fixture:\/\/retired-capability/)).toBeNull(); expect(screen.queryByText(/Obsolete refresh error/)).toBeNull(); expect(checkbox.checked).toBe(true);
  fireEvent.click(refresh);
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(detailHeader()).toMatch(/^(Connection healthy|连接正常)$/);
  expect(detail.getByText(/fixture:\/\/fresh-capability/)).toBeTruthy();
  expect(detail.queryByText(/fixture:\/\/retired-capability/)).toBeNull(); expect(screen.queryByText(/Obsolete refresh error/)).toBeNull(); expect(checkbox.checked).toBe(true);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','listMcp','listMcp','refreshMcp','listMcp']);
}
it.each([true,false])('does not expose retired capabilities after an observed disable/re-enable (has revision: %s)',reportRevision=>exercise(reportRevision));
it('does not overwrite current diagnostics with an old rejected refresh',()=>exercise(true,'late error'));
it('does not replace a newer accepted enabled revision with a lagging post-refresh list',()=>exercise(true,'lagging re-list'));

it.each([true,false])('stages a first successful refresh until the obligatory status re-list settles (list succeeds: %s)',async(succeeds)=>{
  let lists=0;
  let finishList:((value:unknown)=>void)|undefined;
  let failList:((reason:Error)=>void)|undefined;
  const server={id, name:'Ordinary fixture A', origin:'manual', type:'stdio',
    enabled:true, trust:true, command:'', args_count:0, url:'', cwd:'', timeout:1000,
    env_keys:[], header_keys:[], credential_configured:false, includeTools:[], excludeTools:[],
    includeModes:[], excludeModes:[], fingerprint:'a'.repeat(64),
  };
  // Older runtime replies can omit the revision for an unchanged catalogue.
  const management={type:'mcp',operation_id:'fixture-list',
    mcp:{path:'fixture',readable:true,servers:[],diagnostics:[]},servers:[server]};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(root);
    if(action==='listMcp'){
      lists++;
      if(lists===2)return await new Promise<unknown>((resolve,reject)=>{finishList=resolve;failList=reject;});
      return management;
    }
    if(action!=='refreshMcp')throw new Error('Unexpected mocked operation '+action);
    return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:[],
      mcp:{servers:[{id,enabled:true,trust:true,status:'ready'}],tools:[],resources:[{server_id:id,uri:newUri}],
        resource_templates:[],prompts:[],client_capabilities:{}}};
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Fixture(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
  const {container}=render(<Fixture/>);
  await screen.findByRole('heading',{name:server.name});
  const header=()=>container.querySelector('.connector-detail > header > span')?.textContent;
  const refresh=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
  fireEvent.click(refresh);
  await waitFor(()=>expect(finishList).toBeTruthy());
  expect(refresh.disabled).toBe(true);
  expect(header()).not.toBe('连接正常');
  expect(screen.queryByText(/fixture:\/\/fresh-capability/)).toBeNull();
  await act(async()=>{if(succeeds)finishList!(management);else failList!(new Error('Synthetic status re-list failed'));});
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  if(succeeds){
    expect(header()).toBe('连接正常');
    expect(screen.getByText(/fixture:\/\/fresh-capability/)).toBeTruthy();
  }else{
    expect(header()).not.toBe('连接正常');
    expect(screen.queryByText(/fixture:\/\/fresh-capability/)).toBeNull();
    expect(screen.getByRole('alert').textContent).toContain('Synthetic status re-list failed');
  }
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
});
it.each(['list failure','different operation'] as const)('keeps the prior catalogue, not a staged second reply, after $0',async(failure)=>{
  let lists=0, refreshes=0;
  const server={id,name:'Ordinary fixture A',origin:'manual',type:'stdio',enabled:true,trust:true,
    command:'',args_count:0,url:'',cwd:'',timeout:1000,env_keys:[],header_keys:[],credential_configured:false,
    includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:'a'.repeat(64)};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(root);
    if(action==='listMcp'){
      lists++;
      if(lists===3&&failure==='list failure')throw new Error('Synthetic second re-list failed');
      return {type:'mcp',operation_id:'fixture-list',mcp:{revision:1,path:'fixture',readable:true,servers:[],diagnostics:[]},
        servers:[server],effective_server_ids:[id]};
    }
    if(action!=='refreshMcp')throw new Error('Unexpected mocked operation '+action);
    refreshes++;
    return {type:'mcp.result',operation_id:refreshes===2&&failure==='different operation'?'unrelated-operation':payload.operation_id,
      mcp_diagnostics:[],authorization_diagnostics:[],
      mcp:{servers:[{id,enabled:true,trust:true,status:'ready'}],tools:[],resources:[{server_id:id,uri:refreshes===1?newUri:oldUri}],
        resource_templates:[],prompts:[],client_capabilities:{}}};
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Fixture(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
  const {container}=render(<Fixture/>);
  await screen.findByRole('heading',{name:server.name});
  const header=()=>container.querySelector('.connector-detail > header > span')?.textContent;
  const refresh=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
  fireEvent.click(refresh);
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(header()).toBe('连接正常');
  expect(screen.getByText(/fixture:\/\/fresh-capability/)).toBeTruthy();
  fireEvent.click(refresh);
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(header()).toBe('上次确认：连接正常');
  expect(screen.getByText('刷新失败；当前显示上次成功读取的目录。')).toBeTruthy();
  expect(screen.getByText(/fixture:\/\/fresh-capability/)).toBeTruthy();
  expect(screen.queryByText(/fixture:\/\/retired-capability/)).toBeNull();
  expect(screen.getByRole('alert').textContent).toContain(failure==='list failure'?'Synthetic second re-list failed':'MCP refresh result does not match the current operation.');
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','refreshMcp','listMcp']);
});

it('shows a genuinely unreadable configuration but never lets the null receipt erase the last numeric floor',async()=>{
  let revision:number|null=3,readable=true;
  const server={id,name:'Ordinary fixture A',origin:'manual',type:'stdio',enabled:true,trust:true,
    command:'',args_count:0,url:'',cwd:'',timeout:1000,env_keys:[],header_keys:[],credential_configured:false,
    includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:'a'.repeat(64)};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(root);
    if(action!=='listMcp')throw new Error('Unexpected mocked action '+action);
    return {type:'mcp',operation_id:'fixture-list',
      mcp:{revision,path:'fixture',readable,servers:[],diagnostics:readable?[]:[{scope:'document',error:'Synthetic configuration unreadable',original_preserved:true}]},
      servers:readable?[server]:[],effective_server_ids:readable?[id]:[]};
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Fixture(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
  render(<Fixture/>);
  await screen.findByRole('heading',{name:server.name});
  const status=screen.getByRole<HTMLButtonElement>('button',{name:'刷新状态'});
  const read=async()=>{fireEvent.click(status);await waitFor(()=>expect(status.disabled).toBe(false));};
  revision=null;readable=false;
  await read();
  expect(screen.getByText(/Synthetic configuration unreadable/)).toBeTruthy();
  expect(screen.queryByRole('heading',{name:server.name})).toBeNull();
  revision=2;readable=true;
  await read();
  expect(screen.getByText(/Synthetic configuration unreadable/)).toBeTruthy();
  expect(screen.queryByRole('heading',{name:server.name})).toBeNull();
  revision=4;
  await read();
  expect(screen.queryByText(/Synthetic configuration unreadable/)).toBeNull();
  expect(screen.getByRole('heading',{name:server.name})).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','listMcp','listMcp','listMcp']);
});

it('a readable versionless list after a versioned receipt cannot certify a health acknowledgement',async()=>{
  let versioned=true;
  const server={id,name:'Ordinary fixture A',origin:'manual',type:'stdio',enabled:true,trust:true,
    command:'',args_count:0,url:'',cwd:'',timeout:1000,env_keys:[],header_keys:[],credential_configured:false,
    includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:'a'.repeat(64)};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(root);
    if(action==='listMcp')return {type:'mcp',operation_id:'fixture-list',
      mcp:{...(versioned?{revision:3}:{}),path:'fixture',readable:true,servers:[],diagnostics:[]},
      servers:[server],effective_server_ids:[id]};
    if(action!=='refreshMcp')throw new Error('Unexpected mocked operation '+action);
    return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:[],
      mcp:{servers:[{id,enabled:true,trust:true,status:'ready'}],tools:[],resources:[{server_id:id,uri:newUri}],
        resource_templates:[],prompts:[],client_capabilities:{}}};
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Fixture(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
  const {container}=render(<Fixture/>);
  await screen.findByRole('heading',{name:server.name});
  const read=screen.getByRole<HTMLButtonElement>('button',{name:'刷新状态'});
  const refresh=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
  versioned=false;
  fireEvent.click(read);
  await waitFor(()=>expect(read.disabled).toBe(false));
  expect(screen.getByRole('heading',{name:server.name})).toBeTruthy();
  fireEvent.click(refresh);
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(container.querySelector('.connector-detail > header > span')?.textContent).not.toBe('连接正常');
  expect(screen.queryByText(/fixture:\/\/fresh-capability/)).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','listMcp','refreshMcp','listMcp']);
});
