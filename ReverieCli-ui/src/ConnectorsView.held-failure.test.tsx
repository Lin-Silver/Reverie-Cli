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
// The view receives completed or retained synthetic catalogues directly. No bridge
// exists in this fixture: exercising presentation must not connect to a service.
function show(status:string|null,stage:'current'|'pending'|'failed',effective=true){
  const row={...configured,status,error:'Synthetic previous diagnostic'};
  const c={draft:{name:'',serverId:id,query:''},selected:configured,
    state:{root,management:{mcp:{diagnostics:[],readable:true},servers:[configured],effective_server_ids:effective?[id]:[]},
      health:status===null?null:{servers:[row],resources:[],tools:[],prompts:[],resource_templates:[],client_capabilities:{}},
      healthRefreshFailed:stage==='failed'&&status!==null,diagnostics:[],configurationDiagnostics:[]},
    pending:stage==='pending'?{root,serverId:'',action:'refreshMcp'}:null,
    inventoryRefreshPending:stage==='pending',loading:false,error:stage==='failed'?'Synthetic refresh failed':'',
    notice:'',result:null,review:null,oauth:null} as unknown as ConnectorsController;
  render(<ConnectorsView controller={c} mcpOnly/>);
}

for(const [status,label] of [['error','连接失败'],['authorization_required','需要授权']] as const){
  for(const stage of ['pending','failed'] as const){
    it('marks '+status+' as last read while the next refresh is '+stage,()=>{
      show(status,stage);
      expect(screen.getByText('上次读取：'+label)).toBeTruthy();
      expect(screen.queryByText(label)).toBeNull();
      if(stage==='failed')expect(screen.getByRole('alert').textContent).toBe('Synthetic refresh failed');
    });
  }
  it('leaves a freshly returned '+status+' unqualified',()=>{
    show(status,'current');
    expect(screen.getByText(label)).toBeTruthy();
    expect(screen.queryByText('上次读取：'+label)).toBeNull();
  });
}
it('does not invent a previous failure before any health snapshot exists',()=>{
  show(null,'pending');
  expect(screen.getByText('尚未连接')).toBeTruthy();
  expect(screen.queryByText('上次读取：连接失败')).toBeNull();
});
it('does not replace the authoritative out-of-set status with an old failure',()=>{
  show('error','failed',false);
  expect(screen.getByText('不在当前执行集合',{selector:'span'})).toBeTruthy();
  expect(screen.queryByText('上次读取：连接失败')).toBeNull();
});
