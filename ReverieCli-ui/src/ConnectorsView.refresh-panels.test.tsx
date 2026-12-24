// @vitest-environment jsdom
import { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ConnectorsView } from './ConnectorsView';
import { useConnectors } from './connector-state';
import type { McpServerRecord } from './generated/core-types';

const projectRoot='fixture/workspace-only';
const alternateRoot='fixture/other-workspace';
const server=(letter:'A'|'B'):McpServerRecord=>({
  id:'manual:fixture-'+letter, name:'Fixture '+letter, origin:'manual', type:'stdio',
  enabled:true, trust:true, command:'', args_count:0, url:'', cwd:'', timeout:1000,
  env_keys:[], header_keys:[], credential_configured:false, includeTools:[], excludeTools:[],
  includeModes:[], excludeModes:[], fingerprint:(letter==='A'?'a':'b').repeat(64),
});
const a=server('A'),b=server('B');
const configured=[a,b];
const failed='resources/templates/list: MCP JSON-RPC error -32603: synthetic A private hint';
const detail=()=>within(document.querySelector<HTMLElement>('.connector-detail')!);
const expand=(kind:string)=>{
  const summary=detail().getByText(kind,{exact:true});
  const panel=summary.closest('details')!;
  expect(panel.open).toBe(false);
  fireEvent.click(summary);
  expect(panel.open).toBe(true);
  return panel;
};
const select=(letter:'A'|'B')=>fireEvent.click(screen.getByRole('button',{name:new RegExp('^Fixture '+letter)}));
function setup(options:{unverifiedFailure?:boolean;disabledInventory?:boolean}={}){
  let refreshes=0,replaced=false;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    const currentServers=replaced&&payload.projectRoot===projectRoot
      ? [{...a,fingerprint:'c'.repeat(64)},b] : configured;
    if(action==='listMcp')return {
      type:'mcp',operation_id:'synthetic-list',mcp:{revision:replaced&&payload.projectRoot===projectRoot?2:1,path:'fixture',readable:true,servers:[],diagnostics:[]},
      servers:currentServers,effective_server_ids:currentServers.map(item=>item.id),
    };
    if(action!=='refreshMcp')throw new Error('Unexpected fixture action '+action);
    expect([projectRoot,alternateRoot]).toContain(payload.projectRoot);
    expect(payload).not.toHaveProperty('server_id');
    refreshes++;
    const partial=refreshes===2;
    return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:[],
      mcp:{servers:currentServers.map(({id,enabled,trust})=>({id,enabled:options.disabledInventory&&id===a.id?false:enabled,trust:partial&&id===a.id&&options.unverifiedFailure?undefined:trust,status:partial&&id===a.id?'partial':'ready',
          errors:partial&&id===a.id?[failed]:[]})),
        tools:[],prompts:[],client_capabilities:{},
        resources:[{server_id:a.id,uri:'fixture://a/stable-resource'},{server_id:b.id,uri:'fixture://b/stable-resource'}],
        resource_templates:[
          ...partial?[]:[{server_id:a.id,uriTemplate:refreshes===1?'fixture://a/first/{id}':'fixture://a/renewed/{id}'}],
          {server_id:b.id,uriTemplate:'fixture://b/unchanged/{id}'},
        ],
      }};
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Harness(){
    const [project,setProject]=useState(projectRoot);
    const controller=useConnectors(true,project,true);
    return <><button onClick={()=>setProject(alternateRoot)}>打开合成项目 B</button><ConnectorsView controller={controller} mcpOnly/></>;
  }
  render(<Harness/>);
  return {request,count:()=>refreshes,replaceIdentity:()=>{replaced=true;},refresh:async(expected:number)=>{
    const button=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
    fireEvent.click(button);
    await waitFor(()=>{
      expect(refreshes).toBe(expected);
      expect(button.disabled).toBe(false);
    });
  }};
}
afterEach(cleanup);

it('keeps the unaffected source available and clears the partial error only on the next explicit refresh',async()=>{
  const f=setup();
  await screen.findByRole('heading',{name:a.name});
  await f.refresh(1);
  select('B');
  const other=expand('资源模板 · 1');
  expect(other.querySelector('pre')?.textContent).toContain('fixture://b/unchanged/{id}');
  await f.refresh(2);
  expect(detail().getByText('资源模板 · 1',{exact:true}).closest('details')).toBe(other);
  expect(other.open).toBe(true);
  expect(other.querySelector('pre')?.textContent).toContain('fixture://b/unchanged/{id}');
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();

  select('A');
  expect(detail().getByText('资源模板 · 不可用')).toBeTruthy();
  expect(detail().getByText('JSON-RPC -32603')).toBeTruthy();
  expect(detail().queryByText(/synthetic A private hint|fixture:\/\/b\/unchanged/)).toBeNull();
  expect(f.count()).toBe(2);
  await f.refresh(3);
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
  expect(detail().getByText('资源模板 · 1',{exact:true}).closest('details')?.querySelector('pre')?.textContent).toContain('fixture://a/renewed/{id}');
  expect(f.request.mock.calls.every(([action])=>action==='listMcp'||action==='refreshMcp')).toBe(true);
});

it.each([true,false])('restores the affected section without exposing stale entries (initially expanded: %s)',async(openInitially)=>{
  const f=setup();
  await screen.findByRole('heading',{name:a.name});
  await f.refresh(1);
  const resources=expand('资源 · 1');
  if(openInitially) expand('资源模板 · 1');
  expect(detail().getByText('资源模板 · 1',{exact:true}).closest('details')?.open).toBe(openInitially);

  await f.refresh(2);
  expect(detail().getByText('资源模板 · 不可用')).toBeTruthy();
  expect(detail().getByText('JSON-RPC -32603')).toBeTruthy();
  expect(detail().queryByText(/fixture:\/\/a\/first/)).toBeNull();
  expect(detail().getByText('资源 · 1',{exact:true}).closest('details')).toBe(resources);
  expect(resources.open).toBe(true);
  expect(f.count()).toBe(2);

  await f.refresh(3);
  const recovered=detail().getByText('资源模板 · 1',{exact:true}).closest('details');
  expect(recovered?.querySelector('pre')?.textContent).toContain('fixture://a/renewed/{id}');
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
  expect(recovered?.open).toBe(openInitially);
});

it.each(['workspace','fingerprint'] as const)('does not carry expansion to a replacement %s with the same server ID',async(change)=>{
  const f=setup();
  await screen.findByRole('heading',{name:a.name});
  await f.refresh(1);
  expand('资源模板 · 1');

  await f.refresh(2);
  expect(detail().getByText('JSON-RPC -32603')).toBeTruthy();
  if(change==='workspace'){
    fireEvent.click(screen.getByRole('button',{name:'打开合成项目 B'}));
  }else{
    f.replaceIdentity();
    fireEvent.click(screen.getByRole('button',{name:'刷新状态'}));
  }
  await waitFor(()=>expect(detail().getByText('资源模板 · 尚未加载')).toBeTruthy());
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
  await f.refresh(3);
  const panel=detail().getByText('资源模板 · 1',{exact:true}).closest('details');
  expect(panel?.open).toBe(false);
  expect(panel?.querySelector('pre')?.textContent).toContain('fixture://a/renewed/{id}');
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
  const last=f.request.mock.calls.filter(([action])=>action==='refreshMcp').at(-1)?.[1];
  expect(last?.projectRoot).toBe(change==='workspace'?alternateRoot:projectRoot);
});

it('keeps only the failure notice when the selected runtime identity is not independently trusted',async()=>{
  const f=setup({unverifiedFailure:true});
  await screen.findByRole('heading',{name:a.name});
  await f.refresh(1);
  expand('资源模板 · 1');
  await f.refresh(2);
  expect(detail().getByText('资源模板 · 不可用')).toBeTruthy();
  expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
  expect(detail().queryByText(/fixture:\/\/a\/first/)).toBeNull();
  expect(document.querySelector('.connector-detail details[hidden]')).toBeNull();
  await f.refresh(3);
  expect(detail().getByText('资源模板 · 1',{exact:true}).closest('details')?.open).toBe(false);
});

it('does not treat entries attached to an explicitly disabled inventory row as current',async()=>{
  const {request,refresh}=setup({disabledInventory:true});
  await screen.findByRole('heading',{name:'Fixture A'});
  await refresh(1);
  expect(detail().queryByText('资源 · 1',{exact:true})).toBeNull();
  expect(detail().queryByText('资源模板 · 1',{exact:true})).toBeNull();
  expect(detail().queryByText(/fixture:\/\/a\/first/)).toBeNull();
  expect(detail().getByText('资源模板 · 尚未加载',{exact:true})).toBeTruthy();
  select('B');
  const b=expand('资源模板 · 1');
  expect(b.querySelector('pre')?.textContent).toContain('fixture://b/unchanged/{id}');
  expect(request.mock.calls.every(([action])=>['listMcp','refreshMcp'].includes(action))).toBe(true);
});

it.each([
  {name:'confirmed effective-set exclusion', effectiveIds:[b.id], excluded:true},
  {name:'legacy response without effective-set evidence', effectiveIds:undefined, excluded:false},
  {name:'malformed effective-set evidence', effectiveIds:[b.id,7], excluded:false},
])('fences a late catalogue after $name without reloading on selection',async({effectiveIds,excluded})=>{
  let finalized=false;
  let finish:((reply:unknown)=>void)|undefined;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    expect(payload.projectRoot).toBe(projectRoot);
    if(action==='listMcp')return {
      type:'mcp',operation_id:'synthetic-list',mcp:{revision:1,path:'fixture',readable:true,servers:[],diagnostics:[]},
      servers:configured,
      ...(finalized ? effectiveIds===undefined ? {} : {effective_server_ids:effectiveIds} : {effective_server_ids:[a.id,b.id]}),
    };
    if(action==='refreshMcp')return await new Promise<unknown>(resolve=>{finish=resolve;});
    throw new Error('Unexpected fixture action '+action);
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  function Harness(){
    const controller=useConnectors(true,projectRoot,true);
    return <ConnectorsView controller={controller} mcpOnly/>;
  }
  render(<Harness/>);
  await screen.findByRole('heading',{name:a.name});
  const refresh=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
  fireEvent.click(refresh);
  await waitFor(()=>expect(finish).toBeDefined());
  const callsBeforePendingSelection=request.mock.calls.length;
  select('B');
  expect(detail().getByRole('heading',{name:b.name})).toBeTruthy();
  expect(request.mock.calls).toHaveLength(callsBeforePendingSelection);

  finalized=true;
  await act(async()=>{finish!({
    type:'mcp.result',mcp_diagnostics:[],authorization_diagnostics:[],
    mcp:{servers:configured.map(({id,enabled,trust})=>({id,enabled,trust,status:'ready'})),
      tools:[],resources:[{server_id:a.id,uri:'fixture://a/held-result'},{server_id:b.id,uri:'fixture://b/retained-result'}],
      resource_templates:[],prompts:[],client_capabilities:{}},
  });});
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(detail().getByText('资源 · 1',{exact:true})).toBeTruthy();
  expect(detail().getByText(/fixture:\/\/b\/retained-result/)).toBeTruthy();
  expect(detail().queryByText(/fixture:\/\/a\/held-result/)).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
  const callsAfterRefresh=request.mock.calls.length;
  select('A');
  expect(detail().getByRole('heading',{name:a.name})).toBeTruthy();
  const rosterEntry=within(screen.getByRole('button',{name:/^Fixture A/}));
  const detailHeaderStatus=()=>document.querySelector('.connector-detail > header > span')?.textContent;
  if(excluded){
    expect(rosterEntry.getByText('不在当前执行集合')).toBeTruthy();
    expect(detail().getByText('资源 · 尚未加载')).toBeTruthy();
    expect(detail().queryByText('资源 · 0',{exact:true})).toBeNull();
    expect(detail().queryByText('资源 · 1',{exact:true})).toBeNull();
    expect(detail().queryByText(/fixture:\/\/a\/held-result/)).toBeNull();
    // The detail must explain why its catalogue is intentionally absent.
    expect(detailHeaderStatus()).toBe('不在当前执行集合');
  }else{
    expect(rosterEntry.queryByText('不在当前执行集合')).toBeNull();
    expect(detailHeaderStatus()).toBe('连接正常');
    expect(detail().getByText('资源 · 1',{exact:true})).toBeTruthy();
    expect(detail().getByText(/fixture:\/\/a\/held-result/)).toBeTruthy();
  }
  select('B');
  expect(detail().getByText(/fixture:\/\/b\/retained-result/)).toBeTruthy();
  expect(request.mock.calls).toHaveLength(callsAfterRefresh);
});