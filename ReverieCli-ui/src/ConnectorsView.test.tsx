// @vitest-environment jsdom
import {useState} from 'react';
import {I18nProvider} from './i18n';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ConnectorsView} from './ConnectorsView';
import {useConnectors, type ConnectorsController} from './connector-state';
import type {ConnectorDiscovery,ConnectorsState,McpServerRecord} from './generated/core-types';

afterEach(cleanup);
const remote:McpServerRecord={id:'manual:remote',name:'Remote fixture',origin:'manual',type:'streamable_http',enabled:true,trust:true,command:'',args_count:0,url:'https://mcp.test/resource',cwd:'',timeout:1000,env_keys:['KEY_NAME'],header_keys:[],credential_configured:false,includeTools:[],excludeTools:[],includeModes:[],excludeModes:[],fingerprint:'a'.repeat(64)};
const disabled:McpServerRecord={...remote,id:'manual:disabled',name:'Disabled fixture',enabled:false,trust:false,includeModes:['writer'],fingerprint:'b'.repeat(64)};
const plugin:McpServerRecord={...remote,id:'plugin:plugin-1:remote',name:'Plugin fixture',origin:'plugin:plugin-1',fingerprint:'c'.repeat(64)};
const discovery:ConnectorDiscovery={discovery_id:'discovery-1',server_id:remote.id,resource:remote.url,metadata_url:'https://mcp.test/.well-known/oauth-protected-resource',created_at:Math.floor(Date.now()/1000),expires_at:Math.floor(Date.now()/1000)+600,required_scopes:['read'],supported_scopes:['read','write'],authorization_servers:[{issuer:'https://issuer.test',authorization_endpoint:'https://issuer.test/authorize',token_endpoint:'https://issuer.test/token',registration_endpoint:'https://issuer.test/register',revocation_endpoint:'https://issuer.test/revoke',token_endpoint_auth_methods_supported:['none','client_secret_basic'],pkce:'S256'}]};
function setup(options:{held?:boolean;orphan?:boolean;credentialProblem?:boolean}={}) {
  let management={type:'mcp',operation_id:'read',mcp:{path:'fixture/mcp.json',revision:1,servers:[],diagnostics:[{scope:'server',id:'manual:bad',name:'bad',origin:'manual',error:'Invalid type'}],readable:true},servers:[remote,disabled,plugin].map(value=>({...value})),effective_server_ids:[remote.id,plugin.id]};
  let connectors:ConnectorsState={connectors:options.orphan?[{server_id:'manual:removed',status:'configuration_missing',credential_configured:true,configuration_current:false,resource:'https://old.test',credential_storage:'system'}]:[{server_id:remote.id,status:'not_authorized',credential_configured:false,enabled:true,trust:true,configuration_current:true}],pending:[],pending_credential_cleanup:0};
  const listeners=new Set<(event:Record<string,unknown>)=>void>();
  let rejectComplete:((failure:Error)=>void)|undefined,controller:ConnectorsController|undefined;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listMcp')return structuredClone(management);
    if(action==='listConnectors')return {type:'connectors',connectors:structuredClone(connectors),mcp_diagnostics:[],operation_id:payload.operation_id||'read'};
    if(action==='setMcpTrust'||action==='setMcpEnabled'){
      management={...management,mcp:{...management.mcp,revision:management.mcp.revision+1},servers:management.servers.map(server=>server.name===payload.name?{...server,...(action==='setMcpTrust'?{trust:Boolean(payload.trusted)}:{enabled:Boolean(payload.enabled)})}:server)};
      return {...structuredClone(management),type:'mcp.updated'};
    }
    if(action==='configureMcp')return {...structuredClone(management),type:'mcp.updated'};
    if(action==='removeMcp'){management={...management,servers:management.servers.filter(server=>server.name!==payload.name),mcp:{...management.mcp,revision:management.mcp.revision+1}};return {...structuredClone(management),type:'mcp.updated'};}
    if(action==='discoverConnector')return {type:'connector.updated',connector:structuredClone(discovery),connectors:structuredClone(connectors),operation_id:payload.operation_id};
    if(action==='authorizeConnector'){
      connectors={...connectors,pending:[{authorization_id:'authorization-1',server_id:remote.id,resource:remote.url,issuer:'https://issuer.test',scopes:['read'],status:'awaiting_authorization',expires_at:Math.floor(Date.now()/1000)+600,configuration_current:true}]};
      return {type:'connector.updated',connector:{...connectors.pending[0],authorization_url:'https://issuer.test/authorize?state=private-flow',client_id:'client',redirect_uri:'http://127.0.0.1:32100/callback'},connectors:structuredClone(connectors),operation_id:payload.operation_id};
    }
    if(action==='completeConnectorAuthorization'&&options.held)return await new Promise((_resolve,reject)=>{rejectComplete=reject;});
    if(action==='completeConnectorAuthorization'){connectors={...connectors,pending:[],connectors:[{server_id:remote.id,status:'authorized',credential_configured:true,configuration_current:true}]};return {type:'connector.updated',connector:connectors.connectors[0],connectors:structuredClone(connectors),operation_id:payload.operation_id};}
    if(action==='cancelConnectorAuthorization'){connectors={...connectors,pending:[]};return {type:'connector.control',authorization_id:payload.authorization_id,cancelled:true};}
    if(action==='stopPluginOperation'){rejectComplete?.(new Error('Connector authorization cancelled.'));return {type:'plugin.control',operation_id:payload.operation_id,cancelled:true};}
    if(action==='setConnectorApiKey'){if(payload.expected_fingerprint!==management.servers.find(server=>server.id===payload.server_id)?.fingerprint)throw new Error('Connector target changed; inspect and confirm the current configuration again.');connectors={...connectors,connectors:[{server_id:remote.id,status:'authorized',credential_configured:true,configuration_current:true,credential_storage:'system'}]};return {type:'connector.updated',connector:{server_id:remote.id,status:'authorized'},connectors:structuredClone(connectors),operation_id:payload.operation_id};}
    if(action==='clearConnectorCredentials'){connectors={...connectors,connectors:connectors.connectors.filter(value=>value.server_id!==payload.server_id)};return {type:'connector.updated',connector:{server_id:payload.server_id,status:'local_credentials_cleared'},connectors:structuredClone(connectors),operation_id:payload.operation_id};}
    if(action==='refreshMcp')return {type:'mcp.result',operation_id:payload.operation_id,mcp_diagnostics:[],authorization_diagnostics:options.credentialProblem?[{server_id:remote.id,name:remote.name,status:'reauthorization_required',error:'Explicit reauthorization is required.',connector:{server_id:remote.id,status:'reauthorization_required'}}]:[],mcp:{servers:options.credentialProblem?[]:[{id:remote.id,status:'ready'}],tools:options.credentialProblem?[]:[{server_id:remote.id,name:'fixture_tool'}],resources:[{server_id:remote.id,uri:'fixture://resource'}],resource_templates:[],prompts:[{server_id:remote.id,name:'fixture_prompt'}],client_capabilities:{}}};
    if(action==='readMcpResource')return {type:'mcp.result',mcp:{contents:[{text:'Actual fixture resource'}]},operation_id:payload.operation_id};
    if(action==='getMcpPrompt')return {type:'mcp.result',mcp:{messages:[{role:'user',content:{type:'text',text:'Actual fixture prompt'}}]},operation_id:payload.operation_id};
    throw new Error(`Unexpected connector action ${action}`);
  });
  const openExternal=vi.fn(async()=>true),openPlugin=vi.fn();
  window.reverie={request,openExternal,onEvent:(listener:(event:Record<string,unknown>)=>void)=>{listeners.add(listener);return()=>listeners.delete(listener);}} as unknown as typeof window.reverie;
  function Harness(){const [active,setActive]=useState(true);controller=useConnectors(active,'fixture/workspace');return <><button onClick={()=>setActive(value=>!value)}>切页</button>{active&&<ConnectorsView controller={controller} onOpenPlugin={openPlugin}/>}</>;}
  return {request,openExternal,openPlugin,Harness,getController:()=>controller!,changeTarget:()=>{management={...management,mcp:{...management.mcp,revision:management.mcp.revision+1},servers:management.servers.map(server=>server.id===remote.id?{...server,url:'https://changed.test',fingerprint:'d'.repeat(64)}:server)};},emit:(event:Record<string,unknown>)=>listeners.forEach(listener=>listener({event}))};
}
it('keeps the 3.0 MCP surface usable without Connector account entry points or reads',async()=>{
  const fixture=setup({orphan:true});
  function McpHarness(){const controller=useConnectors(true,'fixture/workspace',true);return <ConnectorsView controller={controller} mcpOnly/>;}
  render(<McpHarness/>);
  await screen.findByRole('heading',{name:remote.name});
  expect(screen.getByRole('heading',{name:'MCP',level:1})).toBeTruthy();
  expect(screen.getByText('添加或完整替换手动 MCP 配置')).toBeTruthy();
  expect(screen.getByRole('button',{name:'读取资源'})).toBeTruthy();
  expect(screen.getByRole('button',{name:'读取提示词'})).toBeTruthy();
  expect(screen.queryByRole('button',{name:'发现并审阅 OAuth'})).toBeNull();
  expect(screen.queryByRole('button',{name:'设置 API Key'})).toBeNull();
  expect(screen.queryByText('进行中的 Connector 授权')).toBeNull();
  expect(fixture.request.mock.calls.some(([action])=>action==='listConnectors')).toBe(false);
});

it('keeps disabled and out-of-mode configurations visible and delegates plugin controls',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});
  expect(screen.getByText(disabled.name)).toBeTruthy();expect(screen.getByText('配置与连接诊断')).toBeTruthy();expect(screen.getByText('Invalid type',{exact:false})).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:new RegExp(plugin.name)}));await screen.findByRole('heading',{name:plugin.name});
  expect(screen.queryByRole('checkbox',{name:'信任此执行配置'})).toBeNull();fireEvent.click(screen.getByRole('button',{name:'打开所属插件'}));expect(fixture.openPlugin).toHaveBeenCalledWith('plugin-1');
  expect(fixture.request.mock.calls.some(([action])=>action==='refreshMcp')).toBe(false);
});
it('binds first trust to an inspected revision and fingerprint without enabling the server',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:new RegExp(disabled.name)}));
  fireEvent.click(screen.getByRole('checkbox',{name:'信任此执行配置'}));const dialog=await screen.findByRole('alertdialog');
  expect(dialog.textContent).toContain(disabled.fingerprint);expect((within(dialog).getByRole('button',{name:'确认操作'}) as HTMLButtonElement).disabled).toBe(true);
  expect(fixture.request.mock.calls.some(([action])=>action==='setMcpTrust')).toBe(false);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));fireEvent.click(within(dialog).getByRole('button',{name:'确认操作'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('setMcpTrust',expect.objectContaining({name:disabled.name,trusted:true,fingerprint:disabled.fingerprint,expected_revision:1,projectRoot:'fixture/workspace'})));
  expect((screen.getByRole('checkbox',{name:'启用此 MCP 服务'}) as HTMLInputElement).checked).toBe(false);
});
it('requires explicit complete configuration replacement and clears its temporary JSON after sending',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});
  fireEvent.click(screen.getByText('添加或完整替换手动 MCP 配置'));fireEvent.change(screen.getByLabelText('手动 MCP 名称'),{target:{value:'custom'}});
  const raw=JSON.stringify({type:'stdio',command:'node',args:['one','one'],env:{TEMP_SECRET:'fixture-config-secret'},custom:{preserved:true},enabled:false});
  fireEvent.change(screen.getByLabelText('完整 MCP 配置 JSON'),{target:{value:raw}});
  expect((screen.getByRole('button',{name:'保存完整配置'}) as HTMLButtonElement).disabled).toBe(true);
  expect(JSON.stringify(fixture.getController())).not.toContain('fixture-config-secret');
  fireEvent.click(screen.getByRole('checkbox',{name:'我确认新增或完整替换此手动配置'}));fireEvent.click(screen.getByRole('button',{name:'保存完整配置'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('configureMcp',expect.objectContaining({name:'custom',configuration:{...JSON.parse(raw),trust:false},expected_revision:1})));
  expect((screen.getByLabelText('完整 MCP 配置 JSON') as HTMLTextAreaElement).value).toBe('');
  fireEvent.click(screen.getByRole('button',{name:'切页'}));fireEvent.click(screen.getByRole('button',{name:'切页'}));expect((screen.getByLabelText('手动 MCP 名称') as HTMLInputElement).value).toBe('custom');
});
it('discovers OAuth without registration and sends transient client secrets only after review',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'发现并审阅 OAuth'}));
  const dialog=await screen.findByRole('alertdialog');expect(dialog.textContent).toContain(discovery.resource);expect(dialog.textContent).toContain('https://issuer.test/register');
  expect(fixture.request.mock.calls.some(([action])=>action==='authorizeConnector')).toBe(false);expect(fixture.openExternal).not.toHaveBeenCalled();
  fireEvent.change(within(dialog).getByLabelText('客户端注册方式'),{target:{value:'existing'}});fireEvent.change(within(dialog).getByLabelText('客户端认证方式'),{target:{value:'client_secret_basic'}});
  fireEvent.change(within(dialog).getByLabelText('Client ID'),{target:{value:'registered-client'}});fireEvent.input(within(dialog).getByLabelText('Client secret'),{target:{value:'one-use-client-secret'}});
  expect(JSON.stringify(fixture.getController())).not.toContain('one-use-client-secret');fireEvent.click(within(dialog).getByRole('checkbox',{name:'我确认此资源、授权服务器、范围和注册方式'}));fireEvent.click(within(dialog).getByRole('button',{name:'开始浏览器登录'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('authorizeConnector',expect.objectContaining({server_id:remote.id,discovery_id:'discovery-1',choice:expect.objectContaining({issuer:'https://issuer.test',scopes:['read'],client_id:'registered-client',client_secret:'one-use-client-secret',client_auth_method:'client_secret_basic',confirmed:true})})));
  await waitFor(()=>expect(fixture.openExternal).toHaveBeenCalledWith('https://issuer.test/authorize?state=private-flow'));
  expect(JSON.stringify(fixture.getController())).not.toContain('one-use-client-secret');expect(JSON.stringify(fixture.getController())).not.toContain('authorization_url');expect(document.body.textContent).not.toContain('private-flow');
});
it('keeps only public pending authorization across navigation and cancels the completion wait',async()=>{
  const fixture=setup({held:true});render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'发现并审阅 OAuth'}));
  const dialog=await screen.findByRole('alertdialog');fireEvent.click(within(dialog).getByRole('checkbox',{name:'我确认此资源、授权服务器、范围和注册方式'}));fireEvent.click(within(dialog).getByRole('button',{name:'开始浏览器登录'}));
  const complete=await screen.findByRole('button',{name:'等待并完成授权'});fireEvent.click(complete);await screen.findByRole('button',{name:'停止'});
  fireEvent.click(screen.getByRole('button',{name:'切页'}));fireEvent.click(screen.getByRole('button',{name:'切页'}));await screen.findByText('authorization-1');
  expect(JSON.stringify(fixture.getController())).not.toContain('private-flow');fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('cancelConnectorAuthorization',{authorization_id:'authorization-1'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('stopPluginOperation',{operation_id:expect.any(String)}));await waitFor(()=>expect(screen.queryByRole('button',{name:'停止'})).toBeNull());
});
it('keeps API keys outside controller drafts and requires a separate target confirmation',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'设置 API Key'}));const dialog=await screen.findByRole('alertdialog');
  const secret=within(dialog).getByLabelText('完整请求头值') as HTMLInputElement;expect(secret.type).toBe('password');fireEvent.input(secret,{target:{value:'Bearer one-use-api-key'}});
  expect((within(dialog).getByRole('button',{name:'保存凭据'}) as HTMLButtonElement).disabled).toBe(true);expect(JSON.stringify(fixture.getController())).not.toContain('one-use-api-key');
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我确认向上述连接目标使用此请求头凭据'}));fireEvent.click(within(dialog).getByRole('button',{name:'保存凭据'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('setConnectorApiKey',expect.objectContaining({server_id:remote.id,expected_fingerprint:remote.fingerprint,header:'Authorization',secret:'Bearer one-use-api-key',confirmed:true})));
  expect(secret.value).toBe('');expect(JSON.stringify(fixture.getController())).not.toContain('one-use-api-key');
});
it('refuses a credential submission if the server target changed after its review',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'设置 API Key'}));const dialog=await screen.findByRole('alertdialog');
  const secret=within(dialog).getByLabelText('完整请求头值') as HTMLInputElement;fireEvent.input(secret,{target:{value:'Bearer target-bound-secret'}});fireEvent.click(within(dialog).getByRole('checkbox',{name:'我确认向上述连接目标使用此请求头凭据'}));
  fixture.changeTarget();fireEvent.click(within(dialog).getByRole('button',{name:'保存凭据'}));
  await screen.findByRole('alert');expect(screen.getByRole('alert').textContent).toContain('Connector target changed');expect(secret.value).toBe('');
  const submitted=fixture.request.mock.calls.find(([action])=>action==='setConnectorApiKey')![1];expect(submitted.expected_fingerprint).toBe(remote.fingerprint);
  expect(fixture.getController().state?.connectors?.connectors[0].credential_configured).toBe(false);expect(JSON.stringify(fixture.getController())).not.toContain('target-bound-secret');
});
it('allows explicit local credential clearing for a removed configuration without remote revocation',async()=>{
  const fixture=setup({orphan:true});render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:/manual:removed/}));
  fireEvent.click(screen.getByRole('button',{name:'仅清理本地凭据'}));const dialog=await screen.findByRole('alertdialog');expect(dialog.textContent).toContain('https://old.test');
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));fireEvent.click(within(dialog).getByRole('button',{name:'确认操作'}));
  await waitFor(()=>expect(fixture.request).toHaveBeenCalledWith('clearConnectorCredentials',expect.objectContaining({server_id:'manual:removed',confirmed:true,projectRoot:'fixture/workspace'})));
  expect(fixture.request.mock.calls.some(([action])=>action==='revokeConnector')).toBe(false);
});
it('refreshes capabilities explicitly and routes resource and prompt reads through the kernel',async()=>{
  const fixture=setup();render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'连接并刷新能力'}));await screen.findByText('连接正常');
  expect(screen.getByText('工具 · 1')).toBeTruthy();fireEvent.change(screen.getByLabelText('资源 URI'),{target:{value:'fixture://resource'}});fireEvent.click(screen.getByRole('button',{name:'读取资源'}));await screen.findByText(/Actual fixture resource/);
  fireEvent.change(screen.getByLabelText('提示词名称'),{target:{value:'fixture_prompt'}});fireEvent.change(screen.getByLabelText('提示词参数 JSON'),{target:{value:'{"subject":"shared"}'}});fireEvent.click(screen.getByRole('button',{name:'读取提示词'}));await screen.findByText(/Actual fixture prompt/);
  expect(fixture.request).toHaveBeenCalledWith('readMcpResource',expect.objectContaining({server_id:remote.id,uri:'fixture://resource'}));expect(fixture.request).toHaveBeenCalledWith('getMcpPrompt',expect.objectContaining({server_id:remote.id,name:'fixture_prompt',arguments:{subject:'shared'}}));
});
it('retains authorization diagnostics after state reload when a bad credential excludes the runtime server',async()=>{
  const fixture=setup({credentialProblem:true});render(<fixture.Harness/>);await screen.findByRole('heading',{name:remote.name});fireEvent.click(screen.getByRole('button',{name:'连接并刷新能力'}));await screen.findByText('需要重新授权');
  expect(screen.getByText(/Explicit reauthorization is required/)).toBeTruthy();expect(screen.getByRole('heading',{name:remote.name})).toBeTruthy();expect(screen.queryByText('连接正常')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'刷新状态'}));await waitFor(()=>expect(fixture.getController().state?.diagnostics[0].server_id).toBe(remote.id));expect(screen.getByText('需要重新授权')).toBeTruthy();
});
it('ignores a late reply from a previous workspace even when that workspace is revisited',async()=>{
  let finish:((reply:unknown)=>void)|undefined,first=true;
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listConnectors')return {type:'connectors',connectors:{connectors:[],pending:[],pending_credential_cleanup:0},mcp_diagnostics:[],operation_id:'read'};
    if(payload.projectRoot==='first'&&first){first=false;return await new Promise(resolve=>{finish=resolve;});}
    return {type:'mcp',mcp:{revision:2,path:'fixture',servers:[],diagnostics:[],readable:true},servers:[{...remote,name:`Current ${payload.projectRoot}`}],effective_server_ids:[remote.id],operation_id:'read'};
  });window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  function Harness(){const [root,setRoot]=useState('first');const c=useConnectors(true,root);return <><button onClick={()=>setRoot('second')}>第二项目</button><button onClick={()=>setRoot('first')}>第一项目</button><ConnectorsView controller={c}/></>;}
  render(<Harness/>);fireEvent.click(screen.getByRole('button',{name:'第二项目'}));await screen.findByRole('heading',{name:'Current second'});fireEvent.click(screen.getByRole('button',{name:'第一项目'}));await screen.findByRole('heading',{name:'Current first'});
  finish?.({type:'mcp',mcp:{revision:1,path:'fixture',servers:[],diagnostics:[],readable:true},servers:[{...remote,name:'Stale first'}],effective_server_ids:[remote.id],operation_id:'old'});
  await waitFor(()=>expect(screen.queryByRole('heading',{name:'Stale first'})).toBeNull());expect(screen.getByRole('heading',{name:'Current first'})).toBeTruthy();
});

function renderCatalogueFixture(selected:McpServerRecord,status?:string,options:{
  diagnostic?:string;tools?:{server_id:string;name:string}[];resources?:{server_id:string;uri:string}[];errors?:string[];
}={}) {
  const forbid=vi.fn(async()=>{throw new Error('Catalogue fixture must not call the bridge');});
  const controller:ConnectorsController={
    draft:{name:'',serverId:selected.id,query:''},patch:vi.fn(),selected,
    state:{root:'catalogue-only-fixture',management:null,connectors:null,configurationDiagnostics:[],
      diagnostics:options.diagnostic?[{server_id:selected.id,status:options.diagnostic}]:[],
      health:status||options.tools?{servers:status?[{id:selected.id,enabled:selected.enabled,trust:selected.trust,status,...(options.errors?{errors:options.errors}:{})}]:[],
        tools:options.tools??[],resources:options.resources??[],resource_templates:[],prompts:[],client_capabilities:{}}:null},
    review:null,oauth:null,patchReview:vi.fn(),patchOAuth:vi.fn(),closeReview:vi.fn(),closeOAuth:vi.fn(),
    loading:false,error:'',notice:'',pending:null,inventoryRefreshPending:false,result:null,reload:forbid,configure:forbid,control:forbid,
    requestReview:forbid,confirmReview:forbid,discover:forbid,authorize:forbid,complete:forbid,
    cancelAuthorization:forbid,setApiKey:forbid,refresh:forbid,readResource:forbid,getPrompt:forbid,cancel:forbid,
  };
  const view=render(<ConnectorsView controller={controller} mcpOnly/>);
  return {detail:within(view.container.querySelector('.connector-detail') as HTMLElement),forbid};
}

it('shows a cold disabled catalogue as disabled and not loaded, never as zero results',()=>{
  const {detail,forbid}=renderCatalogueFixture(disabled);
  expect(detail.getByText('已禁用',{exact:true})).toBeTruthy();
  expect(detail.queryByText('尚未连接',{exact:true})).toBeNull();
  for(const kind of ['工具','资源','资源模板','提示词']){
    expect(detail.getByText(kind+' · 尚未加载')).toBeTruthy();
    expect(detail.queryByText(kind+' · 0')).toBeNull();
  }
  expect(forbid).not.toHaveBeenCalled();
});

it('does not expose a previous ready inventory after the selected server is disabled',()=>{
  const {detail,forbid}=renderCatalogueFixture(disabled,'ready',{tools:[{server_id:disabled.id,name:'stale-catalogue-item'}]});
  expect(detail.getByText('已禁用',{exact:true})).toBeTruthy();
  expect(detail.getByText('工具 · 尚未加载')).toBeTruthy();
  expect(detail.queryByText('工具 · 1')).toBeNull();
  expect(detail.queryByText(/stale-catalogue-item/)).toBeNull();
  expect(forbid).not.toHaveBeenCalled();
});

it.each([[undefined,undefined,'尚未连接'],[undefined,'error','连接失败'],['error',undefined,'连接失败']] as const)(
  'keeps enabled no-inventory state (runtime %s, diagnostic %s) distinct from an empty successful catalogue',
  (status,diagnostic,label)=>{
    const {detail,forbid}=renderCatalogueFixture(remote,status,{diagnostic});
    expect(detail.getByText(label,{exact:true})).toBeTruthy();
    expect(detail.getByText('工具 · 尚未加载')).toBeTruthy();
    expect(detail.queryByText('工具 · 0')).toBeNull();
    expect(forbid).not.toHaveBeenCalled();
  },
);

it('continues to show an actual zero for an enabled ready, successfully loaded catalogue',()=>{
  const {detail,forbid}=renderCatalogueFixture(remote,'ready');
  expect(detail.getByText('连接正常',{exact:true})).toBeTruthy();
  expect(detail.getByText('工具 · 0').closest('details')).not.toBeNull();
  expect(detail.queryByText('工具 · 尚未加载')).toBeNull();
  expect(forbid).not.toHaveBeenCalled();
});

it('does not turn a partial catalogue list failure into a known empty result',()=>{
  const {detail,forbid}=renderCatalogueFixture(remote,'partial',{errors:['tools/list: mock list failure'],
    resources:[{server_id:remote.id,uri:'fixture://known-resource'}]});
  expect(detail.getByText('部分能力可用',{exact:true})).toBeTruthy();
  expect(detail.getByText('工具 · 不可用')).toBeTruthy();
  expect(detail.queryByText('工具 · 0')).toBeNull();
  expect(detail.getByText('资源 · 1')).toBeTruthy();
  expect(detail.getByText('提示词 · 0')).toBeTruthy();
  expect(forbid).not.toHaveBeenCalled();
});

it('shows only the standard list error code for the selected trusted service',()=>{
  const {detail,forbid}=renderCatalogueFixture(remote,'partial',{errors:[
    'resources/templates/list: MCP JSON-RPC error -32603: fake-secret at C:/fake/private.txt; https://fixture.invalid/?token=do-not-render',
  ]});
  const item=detail.getByText('资源模板 · 不可用').closest('.connector-capabilities') as HTMLElement;
  expect(within(item).getByText('JSON-RPC -32603')).toBeTruthy();
  expect(detail.getByText('资源 · 0')).toBeTruthy();
  expect(detail.getByText('提示词 · 0')).toBeTruthy();
  expect(item.outerHTML).not.toMatch(/fake-secret|private\.txt|fixture\.invalid|do-not-render/);
  expect(forbid).not.toHaveBeenCalled();
});

it.each([
  {trusted:true,detail:'MCP JSON-RPC error 987654321: fake-custom-code'},
  {trusted:true,detail:'invalid or repeated cursor; nested MCP JSON-RPC error -32603: fake-prose'},
  {trusted:true,detail:'MCP JSON-RPC error -32603.5: fake-malformed-code'},
  {trusted:false,detail:'MCP JSON-RPC error -32603: fake-untrusted'},
])('falls back to unavailable without displaying an unverified RPC code (%j)',({trusted,detail:diagnostic})=>{
  const {detail,forbid}=renderCatalogueFixture({...remote,trust:trusted},'partial',{
    errors:['resources/templates/list: '+diagnostic],
  });
  expect(detail.getByText('资源模板 · 不可用')).toBeTruthy();
  expect(detail.queryByText(/JSON-RPC|fake-/)).toBeNull();
  expect(forbid).not.toHaveBeenCalled();
});


it.each(['stay','switch','return'] as const)('keeps a failed refresh message on its originating project generation (%s)',async(route)=>{
  const prior=window.reverie;
  const first='synthetic/project-first',second='synthetic/project-second';
  const oldMessage='Synthetic first-project refresh failed';
  const secondMessage='Synthetic second-project status unavailable';
  let firstReads=0,attempts=0;
  let finishRecheck:((value:unknown)=>void)|undefined;
  const management=(root:unknown)=>{
    const server={...disabled, name:root===first?'Fixture Alpha':'Fixture Beta',type:'stdio',url:''};
    return {type:'mcp',operation_id:'read',mcp:{path:'synthetic-fixture',revision:1,servers:[],diagnostics:[],readable:true},servers:[server],effective_server_ids:[]};
  };
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='refreshMcp'&&payload.projectRoot===first){
      if(++attempts===1)throw new Error(oldMessage);
      return {type:'mcp.result',mcp:{servers:[],tools:[],resources:[],resource_templates:[],prompts:[],client_capabilities:{}},mcp_diagnostics:[],authorization_diagnostics:[]};
    }
    if(action==='listMcp'){
      if(payload.projectRoot===first&&++firstReads===2)return new Promise(resolve=>{finishRecheck=resolve;});
      if(payload.projectRoot===second&&route==='switch')throw new Error(secondMessage);
      return management(payload.projectRoot);
    }
    throw new Error('Unexpected connector action in isolated status fixture');
  });
  window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  function Harness(){
    const [root,setRoot]=useState(first);
    const controller=useConnectors(true,root,true);
    return <><button onClick={()=>setRoot(first)}>打开合成项目 A</button><button onClick={()=>setRoot(second)}>打开合成项目 B</button><ConnectorsView controller={controller} mcpOnly/></>;
  }
  try{
    render(<Harness/>);
    await screen.findByRole('heading',{name:'Fixture Alpha'});
    fireEvent.click(screen.getByRole('button',{name:'连接并刷新能力'}));
    await waitFor(()=>expect(typeof finishRecheck).toBe('function'));
    if(route!=='stay'){
      fireEvent.click(screen.getByRole('button',{name:'打开合成项目 B'}));
      if(route==='switch')await screen.findByText(secondMessage);
      else {
        await screen.findByRole('heading',{name:'Fixture Beta'});
        fireEvent.click(screen.getByRole('button',{name:'打开合成项目 A'}));
        await screen.findByRole('heading',{name:'Fixture Alpha'});
      }
    }
    await act(async()=>{finishRecheck!(management(first));});
    expect(request.mock.calls.filter(([action])=>action==='refreshMcp')).toEqual([['refreshMcp',expect.objectContaining({projectRoot:first})]]);
    const expectedError=route==='stay'?oldMessage:route==='switch'?secondMessage:null;
    expect(screen.queryByRole('alert')?.textContent??null).toBe(expectedError);
    const refresh=screen.getByRole('button',{name:'连接并刷新能力'}) as HTMLButtonElement;
    expect(refresh.disabled).toBe(false);
    if(route==='stay'){
      fireEvent.click(refresh);
      await waitFor(()=>expect(refresh.disabled).toBe(false));
      expect(screen.queryByRole('alert')).toBeNull();
      expect(request.mock.calls.filter(([action])=>action==='refreshMcp')).toHaveLength(2);
    }
  }finally{
    window.reverie=prior;
  }
});
it('replaces the earlier resource result only on a new explicit read, and permits explicit retry',async()=>{
  const fixture=setup();
  const original=fixture.request.getMockImplementation()!;
  let readCount=0,rejectRead:((error:Error)=>void)|undefined;
  fixture.request.mockImplementation(async(action,payload)=>{
    if(action!=='readMcpResource')return original(action,payload);
    readCount++;
    if(readCount===2)return await new Promise((_resolve,reject)=>{rejectRead=reject;});
    return {type:'mcp.result',mcp:{contents:[{text:'Result for '+payload.uri}]},operation_id:payload.operation_id};
  });
  function McpHarness(){const controller=useConnectors(true,'fixture/workspace',true);return <ConnectorsView controller={controller} mcpOnly/>;}
  const {container}=render(<McpHarness/>);
  await screen.findByRole('heading',{name:remote.name});
  const form=container.querySelector<HTMLFormElement>('.connector-capability-forms form')!;
  const input=form.querySelector('input')!;
  fireEvent.change(input,{target:{value:'fixture://one'}});fireEvent.submit(form);
  await screen.findByText(/Result for fixture:\/\/one/);
  await waitFor(()=>expect(form.querySelector('button')!.disabled).toBe(false));
  fireEvent.change(input,{target:{value:'fixture://two'}});
  expect(screen.getByText(/Result for fixture:\/\/one/)).toBeTruthy();
  fireEvent.submit(form);
  await waitFor(()=>expect(rejectRead).toBeTruthy());
  expect(screen.queryByText(/Result for fixture:\/\/one/)).toBeNull();
  await act(async()=>{rejectRead!(new Error('Synthetic resource unavailable'));});
  await screen.findByText(/Synthetic resource unavailable/);
  expect(screen.queryByText(/Result for fixture:\/\/one/)).toBeNull();
  expect(input.value).toBe('fixture://two');
  expect(readCount).toBe(2);
  fireEvent.submit(form);
  await screen.findByText(/Result for fixture:\/\/two/);
  expect(screen.queryByText(/Synthetic resource unavailable/)).toBeNull();
  expect(fixture.request.mock.calls.filter(([action])=>action==='readMcpResource').map(([,p])=>p.uri)).toEqual(['fixture://one','fixture://two','fixture://two']);
});
it('does not render a resource completion after moving away from and back to its project',async()=>{
  const fixture=setup();
  const original=fixture.request.getMockImplementation()!;
  let finishOld:((reply:unknown)=>void)|undefined;
  fixture.request.mockImplementation(async(action,payload)=>{
    if(action!=='readMcpResource')return original(action,payload);
    if(payload.uri==='fixture://old')return await new Promise(resolve=>{finishOld=resolve;});
    return {type:'mcp.result',mcp:{contents:[{text:'Current project receipt'}]},operation_id:payload.operation_id};
  });
  function McpHarness(){
    const [root,setRoot]=useState('A');
    const controller=useConnectors(true,root,true);
    return <><button onClick={()=>setRoot('A')}>Project A</button><button onClick={()=>setRoot('B')}>Project B</button><ConnectorsView controller={controller} mcpOnly/></>;
  }
  const {container}=render(<McpHarness/>);
  const read=async(uri:string)=>{
    await screen.findByRole('heading',{name:remote.name});
    const form=container.querySelector<HTMLFormElement>('.connector-capability-forms form')!;
    fireEvent.change(form.querySelector('input')!,{target:{value:uri}});fireEvent.submit(form);
  };
  await read('fixture://old');
  await waitFor(()=>expect(finishOld).toBeTruthy());
  fireEvent.click(screen.getByRole('button',{name:'Project B'}));
  await screen.findByRole('heading',{name:remote.name});
  fireEvent.click(screen.getByRole('button',{name:'Project A'}));
  await screen.findByRole('heading',{name:remote.name});
  await act(async()=>{finishOld!({mcp:{contents:[{text:'Late old project receipt'}]}});});
  expect(screen.queryByText(/Late old project receipt/)).toBeNull();
  await read('fixture://new');
  await screen.findByText(/Current project receipt/);
  expect(fixture.request.mock.calls.filter(([action])=>action==='readMcpResource').map(([,p])=>[p.projectRoot,p.uri])).toEqual([['A','fixture://old'],['A','fixture://new']]);
});
it('labels last successful empty inventory during a whole refresh and after a failed read',async()=>{
  const fixture=setup();
  const original=fixture.request.getMockImplementation()!;
  let refreshCount=0, rejectRefresh:((error:Error)=>void)|undefined;
  fixture.request.mockImplementation(async(action,payload)=>{
    if(action!=='refreshMcp')return original(action,payload);
    refreshCount++;
    if(refreshCount===2)return await new Promise((_resolve,reject)=>{rejectRefresh=reject;});
    return {type:'mcp.result',mcp:{servers:[{id:remote.id,status:'ready'}],tools:[],resources:[],resource_templates:[],prompts:[],client_capabilities:{}},mcp_diagnostics:[],authorization_diagnostics:[],operation_id:payload.operation_id};
  });
  function McpHarness(){const controller=useConnectors(true,'fixture/workspace',true);return <I18nProvider language="en-US"><ConnectorsView controller={controller} mcpOnly/></I18nProvider>;}
  const {container}=render(<McpHarness/>);
  await screen.findByRole('heading',{name:remote.name});
  const refresh=container.querySelector<HTMLButtonElement>('.page-heading button.primary-button')!;
  const zero=()=>Array.from(container.querySelectorAll('summary')).find(node=>/^(?:Resources|\u8d44\u6e90)\s*\u00b7\s*0$/.test(node.textContent?.trim()||''));
  expect(zero()).toBeUndefined();
  const health = () => container.querySelector(".connector-detail > header > span")?.textContent;
  fireEvent.click(refresh); await waitFor(()=>expect(zero()).toBeTruthy());
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(screen.queryByText(/last successful catalogue/i)).toBeNull();
  const confirmedHealth = health();
  expect(confirmedHealth).toBeTruthy();
  expect(confirmedHealth).not.toContain("Last confirmed:");
  fireEvent.click(refresh); await waitFor(()=>expect(rejectRefresh).toBeTruthy());
  expect(zero()).toBeTruthy();
  expect(screen.getByText(/refresh in progress; showing the last successful catalogue/i)).toBeTruthy();
  expect(health()).toBe("Last confirmed: Connection healthy");
  await act(async()=>{rejectRefresh!(new Error('Synthetic catalogue refresh failed'));});
  await screen.findByText(/Synthetic catalogue refresh failed/);
  expect(zero()).toBeTruthy();
  expect(screen.getByText(/refresh failed; showing the last successful catalogue/i)).toBeTruthy();
  expect(health()).toBe("Last confirmed: Connection healthy");
  expect(refreshCount).toBe(2);
  fireEvent.click(refresh);
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(zero()).toBeTruthy();
  expect(screen.queryByText(/last successful catalogue/i)).toBeNull();
  expect(refreshCount).toBe(3);
  expect(health()).toBe(confirmedHealth);
});
it('does not attribute another server’s last known health to the selected MCP server',async()=>{
  const fixture=setup();
  const listConfiguration=fixture.request.getMockImplementation()!;
  let refreshCount=0;
  fixture.request.mockImplementation(async(action,payload)=>{
    if(action==='listMcp')return listConfiguration(action,payload);
    if(action!=='refreshMcp')throw new Error('Unexpected read-only fixture action '+action);
    refreshCount++;
    if(refreshCount===2)throw new Error('Synthetic cross-server refresh failed');
    return {type:'mcp.result',operation_id:payload.operation_id,
      mcp:{servers:[{id:plugin.id,enabled:true,status:'ready'}],tools:[],resources:[],resource_templates:[],prompts:[],client_capabilities:{}},
      mcp_diagnostics:[],authorization_diagnostics:[]};
  });
  function McpHarness(){const controller=useConnectors(true,'fixture/workspace',true);return <I18nProvider language="en-US"><ConnectorsView controller={controller} mcpOnly/></I18nProvider>;}
  const {container}=render(<McpHarness/>);
  await screen.findByRole('heading',{name:remote.name});
  const refresh=container.querySelector<HTMLButtonElement>('.page-heading button.primary-button')!;
  const health=()=>container.querySelector('.connector-detail > header > span')?.textContent;
  const unloaded=health();
  expect(unloaded).toBeTruthy();
  expect(unloaded).not.toContain('Last confirmed:');
  fireEvent.click(refresh);
  await waitFor(()=>expect(refreshCount).toBe(1));
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  expect(health()).toBe(unloaded);
  fireEvent.click(refresh);
  await screen.findByText(/Synthetic cross-server refresh failed/);
  expect(health()).toBe(unloaded);
  expect(screen.queryByText(/last successful catalogue/i)).toBeNull();
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  // The controller rereads the saved MCP list itself after each explicit refresh.
  expect(fixture.request.mock.calls.map(([action])=>action)).toEqual(['listMcp','refreshMcp','listMcp','refreshMcp','listMcp']);
  const callCountBeforeSelection=fixture.request.mock.calls.length;

  fireEvent.click(screen.getByRole('button',{name:new RegExp(plugin.name)}));
  await screen.findByRole('heading',{name:plugin.name});
  expect(health()).toBe('Last confirmed: Connection healthy');
  expect(screen.getByText(/refresh failed; showing the last successful catalogue/i)).toBeTruthy();
  expect(fixture.request.mock.calls).toHaveLength(callCountBeforeSelection);
});

it('does not claim a previous-generation refresh is current after A to B to A',async()=>{
  const fixture=setup();
  const original=fixture.request.getMockImplementation()!;
  let calls=0, finishOld:((reply:unknown)=>void)|undefined;
  const oldReply=(resources:unknown[])=>({type:'mcp.result',mcp:{servers:[{id:remote.id,status:'ready'}],tools:[],resources,resource_templates:[],prompts:[],client_capabilities:{}},mcp_diagnostics:[],authorization_diagnostics:[]});
  fixture.request.mockImplementation(async(action,payload)=>{
    if(action==='listMcp'&&payload.projectRoot==='B')return await new Promise(()=>{});
    if(action!=='refreshMcp')return original(action,payload);
    calls++;
    if(calls===2)return await new Promise(resolve=>{finishOld=resolve;});
    return oldReply([]);
  });
  function McpHarness(){
    const [root,setRoot]=useState('A');
    const controller=useConnectors(true,root,true);
    return <I18nProvider language="en-US"><button onClick={()=>setRoot('A')}>Scope A</button><button onClick={()=>setRoot('B')}>Scope B</button><ConnectorsView controller={controller} mcpOnly/></I18nProvider>;
  }
  const {container}=render(<McpHarness/>);
  await screen.findByRole('heading',{name:remote.name});
  const refresh=container.querySelector<HTMLButtonElement>('.page-heading button.primary-button')!;
  const zero=()=>Array.from(container.querySelectorAll('summary')).find(node=>/^(?:Resources|\u8d44\u6e90)\s*\u00b7\s*0$/.test(node.textContent?.trim()||''));
  fireEvent.click(refresh); await waitFor(()=>expect(zero()).toBeTruthy());
  await waitFor(()=>expect(refresh.disabled).toBe(false));
  fireEvent.click(refresh); await waitFor(()=>expect(finishOld).toBeTruthy());
  expect(screen.getByText(/refresh in progress; showing the last successful catalogue/i)).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Scope B'}));
  fireEvent.click(screen.getByRole('button',{name:'Scope A'}));
  await screen.findByRole('heading',{name:remote.name});
  expect(zero()).toBeTruthy();
  expect(screen.queryByText(/last successful catalogue/i)).toBeNull();
  expect(refresh.disabled).toBe(true);
  await act(async()=>{finishOld!(oldReply([{server_id:remote.id,uri:'fixture://obsolete'}]));});
  expect(zero()).toBeTruthy();
  expect(screen.queryByText(/fixture:\/\/obsolete|last successful catalogue/i)).toBeNull();
  expect(calls).toBe(2);
  expect(refresh.disabled).toBe(false);
});
