// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import {I18nProvider} from './i18n';
import {useConnectors} from './connector-state';
import type {McpServerRecord} from './generated/core-types';

afterEach(cleanup);
const root='C:/synthetic-mcp-passive';
const server=(name:string,enabled=true):McpServerRecord=>({
 id:'manual:'+name,name:'Synthetic '+name,origin:'manual',type:'stdio',enabled,trust:true,command:'',args_count:0,url:'',cwd:'',timeout:1000,
 env_keys:[],header_keys:[],credential_configured:false,includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:name.repeat(64),
});
const a=server('a'),b=server('b'),off=server('c',false);
const config=(servers:McpServerRecord[])=>({type:'mcp',mcp:{path:'fixture',revision:1,readable:true,servers:[],diagnostics:[]},
 servers,effective_server_ids:servers.filter(s=>s.enabled).map(s=>s.id)});
const inventory=(operation_id:unknown)=>({type:'mcp.result',operation_id,mcp_diagnostics:[],authorization_diagnostics:[],mcp:{
 servers:[a,b].map(s=>({id:s.id,enabled:true,trust:true,status:s===a?'partial':'ready',
  errors:s===a?['resources/templates/list: MCP JSON-RPC error -32603: synthetic diagnostic']:[]})),
 tools:[],prompts:[],client_capabilities:{},resources:[{server_id:b.id,uri:'fixture://b/read-only'}],resource_templates:[]}});
const statusButton=()=>screen.getByRole<HTMLButtonElement>('button',{name:'刷新状态'});
const select=(name:string)=>fireEvent.click(screen.getByRole('button',{name:new RegExp('^Synthetic '+name)}));
const detail=()=>within(document.querySelector<HTMLElement>('.connector-detail')!);
const draw=(request:unknown)=>{
 Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
 function Harness(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
 return render(<Harness/>);
};
it('reports a failed initial configuration read instead of implying an empty list',async()=>{
 let failing=true;
 const request=vi.fn(async(action:string)=>{
  if(action!=='listMcp')throw Error('Unexpected synthetic action '+action);
  if(failing)throw Error('Synthetic transport failed');
  return config([]);
 });
 draw(request);await screen.findByRole('alert');
 const list=within(screen.getByRole('region',{name:'MCP 服务列表'}));
 expect(list.getByText('无法确认 MCP 服务列表。')).toBeTruthy();
 expect(list.queryByText('尚无匹配的 MCP 服务。')).toBeNull();
 failing=false;fireEvent.click(statusButton());await list.findByText('尚无匹配的 MCP 服务。');
 expect(list.queryByText('无法确认 MCP 服务列表。')).toBeNull();
 expect(screen.queryByRole('alert')).toBeNull();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','listMcp']);
});
it('retains the correct service catalogue while a passive read is held, fails, and then succeeds',async()=>{
 let hold=false,reject:((reason:Error)=>void)|undefined;
 const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
  if(payload.projectRoot!==root)throw Error('Unexpected synthetic root');
  if(action==='listMcp')return hold?await new Promise<unknown>((_resolve,fail)=>{reject=fail;}):config([a,b,off]);
  if(action==='refreshMcp')return inventory(payload.operation_id);
  throw Error('Unexpected synthetic action '+action);
 });
 draw(request);await screen.findByRole('heading',{name:'Synthetic a'});
 fireEvent.click(screen.getByRole('button',{name:'连接并刷新能力'}));
 await detail().findByText('部分能力可用',{exact:true});
 expect(detail().getByText('JSON-RPC -32603')).toBeTruthy();
 hold=true;fireEvent.click(statusButton());await waitFor(()=>expect(reject).toBeTruthy());
 select('b');expect(detail().getByText('上次确认：连接正常',{exact:true})).toBeTruthy();
 await act(async()=>reject!(new Error('Synthetic passive list unavailable')));
 expect((await screen.findByRole('alert')).textContent).toContain('Synthetic passive list unavailable');
 expect(screen.getByText('无法读取 MCP 配置；当前显示上次已读取的状态。')).toBeTruthy();
 expect(detail().getByText('上次确认：连接正常',{exact:true})).toBeTruthy();
 expect(detail().queryByText('连接正常',{exact:true})).toBeNull();
 expect(detail().getByText('资源 · 1',{exact:true})).toBeTruthy();
 expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
 select('c');expect(detail().getByText('上次读取：已禁用',{exact:true})).toBeTruthy();
 expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
 expect(detail().queryByText('资源 · 1',{exact:true})).toBeNull();
 hold=false;fireEvent.click(statusButton());await detail().findByText('已禁用',{exact:true});
 expect(screen.queryByText('无法读取 MCP 配置；当前显示上次已读取的状态。')).toBeNull();
 select('b');expect(detail().getByText('连接正常',{exact:true})).toBeTruthy();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','listMcp','listMcp']);
});

it('keeps the English enabled-but-outside-execution-set status distinct from a passive transport failure',async()=>{
 let failing=false;
 const request=vi.fn(async(action:string)=>{
  if(action!=='listMcp')throw Error('Unexpected synthetic action '+action);
  if(failing)throw Error('Synthetic English transport failure');
  return {...config([a]),effective_server_ids:[]};
 });
 Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
 function Fixture(){return <I18nProvider language="en-US"><ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/></I18nProvider>;}
 render(<Fixture/>);
 await detail().findByText('Not in the current execution set',{exact:true});
 failing=true;
 fireEvent.click(statusButton());
 await screen.findByRole('alert');
 expect(detail().getByText('Last read: Not in the current execution set',{exact:true})).toBeTruthy();
 expect(screen.getByText('Could not read the MCP configuration; showing the last read status.')).toBeTruthy();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','listMcp']);
});