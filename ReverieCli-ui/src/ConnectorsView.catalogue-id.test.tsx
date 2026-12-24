// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import {useConnectors} from './connector-state';
import type {McpServerRecord} from './generated/core-types';

afterEach(cleanup);
const root='C:/catalogue-owner-fixture';
const server=(name:string):McpServerRecord=>({
 id:'manual:'+name,name:'Fixture '+name,origin:'manual',type:'stdio',enabled:true,trust:true,command:'',args_count:0,url:'',cwd:'',timeout:1000,
 env_keys:[],header_keys:[],credential_configured:false,includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:name.repeat(64),
});
const a=server('a'),b=server('b');
const detail=()=>within(document.querySelector<HTMLElement>('.connector-detail')!);
const select=(name:string)=>fireEvent.click(screen.getByRole('button',{name:new RegExp('^Fixture '+name)}));
const health=()=>document.querySelector<HTMLElement>('.connector-detail > header > span')?.textContent;
const ready=(id:string)=>({id,enabled:true,trust:true,status:'ready'});
async function refresh(servers:unknown[],resources:unknown[]=[]){
 const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
  if(payload.projectRoot!==root)throw Error('Unexpected synthetic scope');
  if(action==='listMcp')return {type:'mcp',mcp:{path:'fixture',revision:1,readable:true,servers:[],diagnostics:[]},
   servers:[a,b],effective_server_ids:[a.id,b.id]};
  if(action==='refreshMcp')return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:[],
   mcp:{servers,resources,tools:[],prompts:[],resource_templates:[],client_capabilities:{}}};
  throw Error('Unexpected synthetic action '+action);
 });
 Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
 function Fixture(){return <ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/>;}
 render(<Fixture/>);await screen.findByRole('heading',{name:'Fixture a'});
 const button=screen.getByRole<HTMLButtonElement>('button',{name:'连接并刷新能力'});
 fireEvent.click(button);await waitFor(()=>expect(button.disabled).toBe(false));
 expect(request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
}

it('uses canonical ownership for resource rows and only accepts compatibility labels when canonical ownership is absent',async()=>{
 await refresh([ready(a.id),ready(b.id)],[
  {server_id:a.id,server:b.id,uri:'fixture://a/canonical'},
  {server_id:b.id,uri:'fixture://b/canonical'},
  {server:b.id,uri:'fixture://b/legacy'},
  {server_id:'',server:b.id,uri:'fixture://not-owned'},
  {server_id:null,server:b.id,uri:'fixture://invalid-owner'},
 ]);
 expect(detail().getByText('资源 · 1',{exact:true})).toBeTruthy();
 expect(detail().getByText(/fixture:\/\/a\/canonical/)).toBeTruthy();
 select('b');
 expect(detail().getByText('资源 · 2',{exact:true})).toBeTruthy();
 expect(detail().getByText(/fixture:\/\/b\/canonical/)).toBeTruthy();
 expect(detail().getByText(/fixture:\/\/b\/legacy/)).toBeTruthy();
 expect(detail().queryByText(/fixture:\/\/a\/canonical|fixture:\/\/not-owned|fixture:\/\/invalid-owner/)).toBeNull();
});
it('does not lend one server a conflicting health row and preserves valid legacy-id-only health',async()=>{
 await refresh([{...ready(a.id),server_id:b.id,status:'partial',errors:['resources/templates/list: MCP JSON-RPC error -32603: fixture']},
  {server_id:b.id,enabled:true,trust:true,status:'ready'}]);
 select('b');
 expect(health()).toBe('连接正常');
 expect(detail().queryByText('JSON-RPC -32603')).toBeNull();
 expect(detail().getByText('资源模板 · 0',{exact:true})).toBeTruthy();
 select('a');expect(health()).toBe('部分能力可用');
});
it('does not certify a selected server when duplicated canonical health rows disagree',async()=>{
 await refresh([ready(a.id),ready(b.id),{...ready(b.id),status:'error'}]);
 select('b');expect(health()).toBe('无法确认连接状态');
 expect(detail().queryByText('资源 · 0',{exact:true})).toBeNull();
 select('a');expect(health()).toBe('连接正常');
});
