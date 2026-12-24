// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import {I18nProvider,type UiLanguage} from './i18n';
import {useConnectors} from './connector-state';
import type {McpServerRecord} from './generated/core-types';

afterEach(cleanup);
const root='C:/synthetic-protocol-version';
const server=(name:string):McpServerRecord=>({id:'manual:'+name,name:'Fixture '+name,origin:'manual',type:'stdio',enabled:true,trust:true,command:'',args_count:0,url:'',cwd:'',timeout:1000,env_keys:[],header_keys:[],credential_configured:false,includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:name.repeat(64)});
const a=server('a'),b=server('b');
const ready=(id:string,protocol_version:unknown,extra:Record<string,unknown>={})=>({id,enabled:true,trust:true,status:'ready',protocol_version,...extra});
const detail=()=>within(document.querySelector<HTMLElement>('.connector-detail')!);
const row=(label:string)=>detail().getByText(label,{exact:true}).parentElement?.querySelector('dd')?.textContent;
async function setup(rows:unknown[],language:UiLanguage='zh-CN',configured=[a,b]){
 let refreshCount=0,fail=false;
 const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
  expect(payload.projectRoot).toBe(root);
  if(action==='listMcp')return {type:'mcp',mcp:{path:'fixture',revision:1,readable:true,servers:[],diagnostics:[]},servers:configured,effective_server_ids:configured.filter(s=>s.enabled&&s.trust).map(s=>s.id)};
  if(action==='refreshMcp') {
   refreshCount++;if(fail)throw Error('Synthetic refresh failed');
   return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:[],mcp:{servers:rows,resources:[],tools:[],prompts:[],resource_templates:[],client_capabilities:{}}};
  }
  throw Error('Unexpected synthetic request '+action);
 });
 Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{},openExternal:()=>{throw Error('Unexpected external opening');}}});
 function Fixture(){return <I18nProvider language={language}><ConnectorsView controller={useConnectors(true,root,true)} mcpOnly/></I18nProvider>;}
 render(<Fixture/>);await screen.findByRole('heading',{name:a.name});
 const refresh=async(expected:number)=>{const button=screen.getByRole<HTMLButtonElement>('button',{name:language==='en-US'?'Connect and Refresh Capabilities':'连接并刷新能力'});fireEvent.click(button);await waitFor(()=>{expect(refreshCount).toBe(expected);expect(button.disabled).toBe(false);});};
 return {request,refresh,fail:()=>{fail=true;}};
}

it('shows the two returned negotiated versions for their own ready and partial service, without extra requests',async()=>{
 const f=await setup([ready(a.id,'2025-06-18'),ready(b.id,'2025-11-25',{status:'partial'})]);
 expect(row('协商协议版本')).toBe('未确认');
 await f.refresh(1);expect(row('协商协议版本')).toBe('2025-06-18');
 fireEvent.click(screen.getByRole('button',{name:/^Fixture b/}));expect(row('协商协议版本')).toBe('2025-11-25');
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
});

it.each([
 ['missing',ready(a.id,undefined)],['number',ready(a.id,20251125)],['unknown',ready(a.id,'1900-01-01')],['disabled inventory',ready(a.id,'2025-11-25',{enabled:false})],['untrusted inventory',ready(a.id,'2025-11-25',{trust:false})],['failed inventory',ready(a.id,'2025-11-25',{status:'error'})],
] as const)('does not certify protocol version from %s',async(_name,receipt)=>{
 const f=await setup([receipt,ready(b.id,'2025-06-18')]);await f.refresh(1);
 expect(row('协商协议版本')).toBe('未确认');expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
});

it('keeps duplicate-owned protocol rows and disabled configuration unconfirmed',async()=>{
 const f=await setup([ready(a.id,'2025-06-18'),ready(a.id,'2025-11-25'),ready(b.id,'2025-11-25')],'zh-CN',[a,{...b,enabled:false}]);await f.refresh(1);
 expect(row('协商协议版本')).toBe('未确认');fireEvent.click(screen.getByRole('button',{name:/^Fixture b/}));expect(row('协商协议版本')).toBe('未确认');
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp']);
});

it('labels a previously negotiated version as last confirmed after refresh failure',async()=>{
 const f=await setup([ready(a.id,'2025-11-25')]);await f.refresh(1);expect(row('协商协议版本')).toBe('2025-11-25');
 f.fail();await f.refresh(2);expect(row('协商协议版本')).toBe('上次确认：2025-11-25');
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','refreshMcp','listMcp']);
});

it('displays the unknown version in English without connecting',async()=>{
 const f=await setup([],'en-US');expect(row('Negotiated protocol version')).toBe('Unconfirmed');
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMcp']);
});
