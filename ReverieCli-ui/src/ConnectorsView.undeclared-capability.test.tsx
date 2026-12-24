// @vitest-environment jsdom
import {cleanup,render,screen} from '@testing-library/react';
import {afterEach,expect,it} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import type {ConnectorsController} from './connector-state';
import type {McpServerRecord} from './generated/core-types';

afterEach(cleanup);
const root='fixture',id='manual:fixture';
const configured:McpServerRecord={id,name:'Fixture',origin:'manual',type:'stdio',enabled:true,trust:true,
  command:'',args_count:0,url:'',cwd:'',timeout:1000,env_keys:[],header_keys:[],credential_configured:false,
  includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:'a'.repeat(64)};
type Held='refreshing'|'refresh-failed'|'reading-configuration'|'configuration-read-failed';
function show(capabilities:unknown,options:{resources?:unknown[];errors?:string[];verified?:boolean;held?:Held}={}){
  const row={id,status:options.errors?'partial':'ready',enabled:true,trust:options.verified!==false,
    capabilities,errors:options.errors??[]};
  const c={draft:{name:'',serverId:id,query:''},selected:configured,
    state:{root,management:{mcp:{diagnostics:[],readable:true},servers:[configured],effective_server_ids:[id]},
      health:{servers:[row],resources:options.resources??[],tools:[],prompts:[],resource_templates:[],client_capabilities:{}},
      healthRefreshFailed:options.held==='refresh-failed',managementReadFailed:options.held==='configuration-read-failed',
      diagnostics:[],configurationDiagnostics:[]},pending:null,inventoryRefreshPending:options.held==='refreshing',loading:options.held==='reading-configuration',
    error:'',notice:'',result:null,review:null,oauth:null} as unknown as ConnectorsController;
  render(<ConnectorsView controller={c} mcpOnly/>);
}

it('distinguishes unadvertised lists from an advertised list that returned zero entries',()=>{
  show({tools:{}});
  expect(screen.getByText('工具 · 0')).toBeTruthy();
  for(const label of ['资源','资源模板','提示词']){
    expect(screen.getByText(label+' · 未声明')).toBeTruthy();
    expect(screen.queryByText(label+' · 0')).toBeNull();
  }
});
it('uses the single native resources capability for both lists, without requiring an invented templates flag',()=>{
  show({resources:{},prompts:{}});
  for(const label of ['资源','资源模板','提示词'])expect(screen.getByText(label+' · 0')).toBeTruthy();
  expect(screen.getByText('工具 · 未声明')).toBeTruthy();
});
it('does not mark an explicitly failed list as unadvertised or hide other usable lists',()=>{
  show({resources:{}},{errors:['resources/list: synthetic failure']});
  expect(screen.getByText('资源 · 不可用')).toBeTruthy();
  expect(screen.getByText('资源模板 · 0')).toBeTruthy();
  expect(screen.getByText('提示词 · 未声明')).toBeTruthy();
});
it('does not erase returned data when the handshake and the list contradict one another',()=>{
  show({},{resources:[{server_id:id,uri:'fixture:read-only-label'}]});
  expect(screen.getByText('资源 · 1')).toBeTruthy();
  expect(screen.queryByText('资源 · 未声明')).toBeNull();
});
for(const missing of [undefined,null,[],'invalid']){
  it('does not infer an absent declaration from a missing or malformed handshake: '+String(missing),()=>{
    show(missing);
    expect(screen.getByText('资源 · 0')).toBeTruthy();
    expect(screen.queryByText('资源 · 未声明')).toBeNull();
  });
}
it('does not certify declarations from an unverified runtime row',()=>{
  show({},{verified:false});
  expect(screen.queryByText('资源 · 未声明')).toBeNull();
});
for(const key of ['[redacted]','res[redacted]s']){
  it('does not infer an absent capability when a top-level declaration key was redacted: '+key,()=>{
    show({[key]:{},tools:{}});
    expect(screen.queryByText('资源 · 未声明')).toBeNull();
    expect(screen.getByText('资源 · 0')).toBeTruthy();
    expect(screen.getByText('工具 · 0')).toBeTruthy();
  });
}
for(const held of ['refreshing','refresh-failed','reading-configuration','configuration-read-failed'] as const){
  it('reports an absent declaration as last read, not current, while '+held,()=>{
    show({tools:{}},{held});
    expect(screen.getByText('资源 · 上次读取：未声明')).toBeTruthy();
    expect(screen.queryByText('资源 · 未声明')).toBeNull();
  });
}
