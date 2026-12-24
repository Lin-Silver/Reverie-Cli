// @vitest-environment jsdom
import {useState} from 'react';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {PluginsView} from './PluginsView';
import {usePlugins} from './plugin-state';
import {I18nProvider} from './i18n';
import type {PluginCandidate} from './generated/core-types';
import type {PluginRecord,PluginsState} from './types';

afterEach(cleanup);
const first:PluginCandidate={sha256:'a'.repeat(64),name:'Native fixture',version:'1.0',source:{kind:'directory',location:'fixture'},bytes:1234,signing_key:null,verification:'candidate_approval_required',approval_profile_sha256:'b'.repeat(64),approval_required:true,components:[{kind:'command',name:'fixture-command',path:'commands/one.md',description:'Registered fixture',policy:{permissions:['files.read']},requires_platform:false},{kind:'hook',name:'PreToolUse:0',path:'hooks/hooks.json',description:'PreToolUse',policy:{event:'PreToolUse',matcher:'Write',entries:[{type:'command',command:'node fixture-hook.mjs',permissions:['files.read'],env_keys:['TOKEN_NAME']}]},requires_platform:false}],license:'MIT',license_files:['LICENSE'],approval:{permissions:['files.read'],components:[{kind:'hook',event:'PreToolUse',command:'node fixture-hook.mjs'}]}};
const second:PluginCandidate={...first,sha256:'c'.repeat(64),version:'2.0',approval_profile_sha256:'d'.repeat(64),approval:{permissions:['files.read','files.write'],components:first.approval}};
const base:PluginRecord={id:'plugin-1',name:'Native fixture',family:'extension',version:'1.0',status:'trust_required',status_label:'trust_required',enabled:false,trusted:false,protocol_status:'compatible',protocol_label:'compatible',tool_count:0,command_count:1,skill_count:0,entry_path:'',install_dir:'fixture/package',active_sha256:first.sha256,approval_profile_sha256:first.approval_profile_sha256,hooks_enabled:false,auto_update:false,previous_sha256:'',source:first.source,candidates:[first,second]};
function setup(options:{trusted?:boolean;held?:boolean;activeOnly?:boolean;stagedOnly?:boolean;inspectActive?:PluginCandidate|null;cancelMessage?:string;deferStop?:boolean;failAction?:string;failMessage?:string;invalidCandidate?:boolean}={}) {
  let state:PluginsState={revision:1,summary:{},records:[{...base,candidates:options.activeOnly?[]:options.stagedOnly?[second]:base.candidates,trusted:Boolean(options.trusted),status:options.trusted?'disabled':'trust_required'}]};
  let rejectPrepare:((error:Error)=>void)|undefined;
  if(options.invalidCandidate)state.records[0].candidates=[first,{...second,version:'',verification:'invalid_descriptor',source:{status:'unavailable',reason:'invalid_descriptor'},approval_profile_sha256:'',components:[],approval:{available:false,error:'Invalid retained version descriptor: malformed JSON.'}}];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listPlugins'||action==='refreshPlugins')return {type:'plugins',plugins:structuredClone(state)};
    if(action==='inspectPlugin')return {type:'plugin.inspect',plugin_id:'plugin-1',record:structuredClone(state.records[0]),active:structuredClone(options.inspectActive===undefined?(state.records[0].active_sha256===second.sha256?second:first):options.inspectActive),revision:state.revision};
    if(action===options.failAction)throw new Error(options.failMessage||'Plugin operation failed.');
    if(action==='preparePlugin'&&options.held)return await new Promise((_resolve,reject)=>{rejectPrepare=reject;});
    if(action==='stopPluginOperation'){if(!options.deferStop)rejectPrepare?.(new Error(options.cancelMessage||'Extension preparation cancelled.'));return {type:'plugin.control',operation_id:payload.operation_id,cancelled:true};}
    if(action==='activatePlugin')state={...state,revision:state.revision!+1,records:state.records.map(record=>({...record,version:'2.0',active_sha256:String(payload.candidate_sha256),approval_profile_sha256:second.approval_profile_sha256,previous_sha256:record.active_sha256,trusted:Boolean(record.trusted),hooks_enabled:false}))};
    else if(action==='removePlugin')state={...state,revision:state.revision!+1,records:[]};
    else if(['setPluginTrust','setPluginEnabled','setPluginHooks','setPluginAutoUpdate'].includes(action)) {
      const field=action==='setPluginTrust'?'trusted':action==='setPluginEnabled'?'enabled':action==='setPluginHooks'?'hooks_enabled':'auto_update';
      state={...state,revision:state.revision!+1,records:state.records.map(record=>({...record,[field]:Boolean(payload[field]),...(action==='setPluginTrust'?{auto_update:Boolean(payload.trusted)}:{})}))};
    } else throw new Error(`Unexpected request ${action}`);
    return {type:'plugin.updated',plugin_id:'plugin-1',plugins:structuredClone(state),settings:{items:[],config_path:'fixture',workspace_mode:true}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function Harness(){const [visible,setVisible]=useState(true);const c=usePlugins(visible,'fixture/workspace',()=>{});return <><button onClick={()=>setVisible(current=>!current)}>切页</button>{visible&&<PluginsView controller={c}/>}</>;}
  return {request,Harness,cancelPreparation:()=>rejectPrepare?.(new Error('Extension preparation cancelled.'))};
}
it('shows native identity and requires a separate exact-profile trust confirmation',async()=>{
  const {request,Harness}=setup();render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  const trust=screen.getByRole('checkbox',{name:'信任执行范围'});
  fireEvent.click(trust);const dialog=await screen.findByRole('alertdialog');
  expect(request.mock.calls.some(([action])=>action==='setPluginTrust')).toBe(false);
  expect(dialog.textContent).toContain(first.sha256);expect(dialog.textContent).toContain(first.approval_profile_sha256);
  expect((within(dialog).getByRole('button',{name:'确认操作'}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));fireEvent.click(within(dialog).getByRole('button',{name:'确认操作'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('setPluginTrust',{pluginId:'plugin-1',projectRoot:'fixture/workspace',expected_revision:1,trusted:true,candidate_sha256:first.sha256,approval_profile_sha256:first.approval_profile_sha256}));
  await waitFor(()=>expect((screen.getByRole('checkbox',{name:'信任执行范围'}) as HTMLInputElement).checked).toBe(true));
  expect((screen.getByRole('checkbox',{name:'在当前项目启用'}) as HTMLInputElement).checked).toBe(false);
});
it('keeps Hooks disabled until inspected event, entry and permissions are confirmed',async()=>{
  const {request,Harness}=setup({trusted:true});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.click(screen.getByRole('checkbox',{name:'Hooks'}));let dialog=await screen.findByRole('alertdialog');
  expect(dialog.textContent).toContain('PreToolUse');expect(dialog.textContent).toContain('node fixture-hook.mjs');expect(dialog.textContent).toContain('files.read');
  fireEvent.click(within(dialog).getByRole('button',{name:'取消'}));
  expect(request.mock.calls.some(([action])=>action==='setPluginHooks')).toBe(false);
  fireEvent.click(screen.getByRole('checkbox',{name:'Hooks'}));dialog=await screen.findByRole('alertdialog');
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));fireEvent.click(within(dialog).getByRole('button',{name:'确认操作'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('setPluginHooks',{pluginId:'plugin-1',projectRoot:'fixture/workspace',expected_revision:1,hooks_enabled:true,approval_profile_sha256:first.approval_profile_sha256}));
});
it('requires content and changed-profile approvals for the selected immutable candidate',async()=>{
  const {request,Harness}=setup({trusted:true});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByRole('combobox',{name:'查看版本候选'}),{target:{value:second.sha256}});
  fireEvent.click(screen.getByRole('button',{name:'审阅并激活'}));const dialog=await screen.findByRole('alertdialog');
  expect(dialog.textContent).toContain(second.sha256);expect(dialog.textContent).toContain('files.write');
  const confirm=within(dialog).getByRole('button',{name:'确认操作'}) as HTMLButtonElement;
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));expect(confirm.disabled).toBe(true);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'批准上述候选 SHA-256'}));expect(confirm.disabled).toBe(true);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'批准上述执行范围变化'}));fireEvent.click(confirm);
  await waitFor(()=>expect(request).toHaveBeenCalledWith('activatePlugin',{plugin_id:'plugin-1',candidate_sha256:second.sha256,expected_revision:1,approved_sha256:second.sha256,approved_profile_sha256:second.approval_profile_sha256}));
});

it('retains invalid candidate identity and reason while prohibiting activation review',async()=>{
  const {request,Harness}=setup({trusted:true,invalidCandidate:true});render(<Harness/>);
  await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByRole('combobox',{name:'查看版本候选'}),{target:{value:second.sha256}});
  expect(screen.getByText('校验失败：候选描述不可用')).toBeTruthy();
  expect(screen.getByRole('alert').textContent).toContain('Invalid retained version descriptor: malformed JSON.');
  expect(screen.getByText(second.sha256)).toBeTruthy();
  const activate=screen.getByRole('button',{name:'审阅并激活'});
  expect((activate as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(activate);
  expect(screen.queryByRole('alertdialog')).toBeNull();
  expect(request.mock.calls.some(([action])=>action==='activatePlugin')).toBe(false);
});
it('retains installation drafts and the cancellable operation across navigation',async()=>{
  const {request,Harness}=setup({held:true});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByLabelText('来源地址、目录或市场条目 ID'),{target:{value:'independent/plugin source😀'}});
  fireEvent.click(screen.getByRole('button',{name:'准备候选'}));await screen.findByRole('button',{name:'停止'});
  const payload=request.mock.calls.find(([action])=>action==='preparePlugin')![1];
  expect(payload.source).toEqual({kind:'directory',location:'independent/plugin source😀',entry_id:undefined,revision:undefined,subdirectory:undefined,sha256:undefined,signing_key:undefined,require_signature:false});
  expect(payload.operation_id).toEqual(expect.any(String));
  fireEvent.click(screen.getByRole('button',{name:'切页'}));fireEvent.click(screen.getByRole('button',{name:'切页'}));
  expect((screen.getByLabelText('来源地址、目录或市场条目 ID') as HTMLInputElement).value).toBe('independent/plugin source😀');
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('stopPluginOperation',{operation_id:payload.operation_id}));
  await waitFor(()=>expect(screen.queryByRole('button',{name:'停止'})).toBeNull());
  expect((await screen.findByText('插件操作已停止')).getAttribute('role')).toBe('status');
  expect(screen.queryByRole('alert')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'准备候选'}));await screen.findByRole('button',{name:'停止'});
  expect(screen.queryByText('插件操作已停止')).toBeNull();
  expect((screen.getByLabelText('来源地址、目录或市场条目 ID') as HTMLInputElement).value).toBe('independent/plugin source😀');
  fireEvent.click(screen.getByRole('button',{name:'停止'}));await screen.findByText('插件操作已停止');
  expect(request.mock.calls.some(([action])=>['activatePlugin','setPluginTrust','setPluginEnabled'].includes(action))).toBe(false);
});
it.each([
  'Extension source acquisition cancelled.',
  'Extension download cancelled.',
  'Extension archive import cancelled.',
  'Extension preparation cancelled.',
  'Extension verification cancelled.',
  'Extension import cancelled.',
  'Extension extraction cancelled.',
  'Extension operation cancelled while waiting for activation.',
  'Extension operation cancelled before activation.',
  'Extension operation cancelled before activation commit.',
  'Extension operation cancelled before execution.',
  'Operation cancelled before configuration commit.',
].flatMap(diagnostic=>[diagnostic,`Error invoking remote method 'core:request': Error: ${diagnostic}`]))('shows completed cancellation as status and preserves details: %s',async cancelMessage=>{
  const {Harness}=setup({held:true,cancelMessage});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByLabelText('来源地址、目录或市场条目 ID'),{target:{value:'fixture'}});
  fireEvent.click(screen.getByRole('button',{name:'准备候选'}));await screen.findByRole('button',{name:'停止'});
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  expect((await screen.findByText('插件操作已停止')).getAttribute('role')).toBe('status');
  expect(screen.queryByRole('alert')).toBeNull();
  const summary=screen.getByText('技术详情'),details=summary.closest('details')!;
  expect(details.open).toBe(false);fireEvent.click(summary);expect(details.open).toBe(true);
  expect(within(details).getByText(cancelMessage).tagName).toBe('PRE');
});
it.each([
  'Extension preparation cancelled. New extension files could not be returned to staging: Access is denied.',
  "Error invoking remote method 'core:request': Error: Extension operation cancelled before activation commit. New extension files could not be returned to staging: Access is denied.",
  'Extension preparation cancelled.\nCleanup failed.',
  'Extension preparation cancelled',
  'Extension update cancelled.',
  'Failed: Extension preparation cancelled.',
])('keeps incomplete or failed cancellation diagnostics as errors: %s',async cancelMessage=>{
  const {Harness}=setup({held:true,cancelMessage});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByLabelText('来源地址、目录或市场条目 ID'),{target:{value:'fixture'}});
  fireEvent.click(screen.getByRole('button',{name:'准备候选'}));await screen.findByRole('button',{name:'停止'});
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  const alert=await screen.findByRole('alert');expect(alert.textContent).toContain('插件操作失败，请展开技术详情查看原因。');
  expect(screen.queryByText('插件操作已停止')).toBeNull();
  const summary=screen.getByText('技术详情'),details=summary.closest('details')!;
  expect(details.open).toBe(false);fireEvent.click(summary);
  expect(details.querySelector('pre')?.textContent).toBe(cancelMessage);
});
it('localizes completed cancellation and technical details in English',async()=>{
  const {Harness}=setup({held:true});render(<I18nProvider language="en-US"><Harness/></I18nProvider>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByLabelText('Source URL, directory or market entry ID'),{target:{value:'fixture'}});
  fireEvent.click(screen.getByRole('button',{name:'Prepare candidate'}));await screen.findByRole('button',{name:'Stop'});
  fireEvent.click(screen.getByRole('button',{name:'Stop'}));
  expect((await screen.findByText('Plugin operation stopped')).getAttribute('role')).toBe('status');
  expect(screen.getByText('Technical details').tagName).toBe('SUMMARY');expect(screen.queryByRole('alert')).toBeNull();
});
it.each([
  {language:'zh-CN' as const,enableLabel:'在当前项目启用',failureLabel:'插件操作失败，请展开技术详情查看原因。',detailsLabel:'技术详情'},
  {language:'en-US' as const,enableLabel:'Enable in this project',failureLabel:'Plugin operation failed. Expand technical details for the reason.',detailsLabel:'Technical details'},
])('localizes plugin operation failures and keeps the raw diagnostic folded in $language',async({language,enableLabel,failureLabel,detailsLabel})=>{
  const diagnostic='Access denied while writing plugin state.';
  const {Harness}=setup({trusted:true,failAction:'setPluginEnabled',failMessage:diagnostic});
  render(language==='en-US'?<I18nProvider language={language}><Harness/></I18nProvider>:<Harness/>);
  await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.click(screen.getByRole('checkbox',{name:enableLabel}));
  const alert=await screen.findByRole('alert');
  expect(alert.textContent).toBe(failureLabel);
  expect(alert.textContent).not.toContain(diagnostic);
  const summary=screen.getByText(detailsLabel),details=summary.closest('details')!;
  expect(details.open).toBe(false);fireEvent.click(summary);
  expect(details.querySelector('pre')?.textContent).toBe(diagnostic);
});
it('waits for the operation result after the stop acknowledgement',async()=>{
  const {Harness,cancelPreparation,request}=setup({held:true,deferStop:true});render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.change(screen.getByLabelText('来源地址、目录或市场条目 ID'),{target:{value:'fixture'}});
  fireEvent.click(screen.getByRole('button',{name:'准备候选'}));await screen.findByRole('button',{name:'停止'});
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('stopPluginOperation',expect.any(Object)));
  expect(screen.getByText('正在准备插件候选 · fixture').closest('[role="status"]')).toBeTruthy();
  expect(screen.queryByText('插件操作已停止')).toBeNull();
  cancelPreparation();await waitFor(()=>expect(screen.queryByRole('button',{name:'停止'})).toBeNull());
});
it('requires explicit removal confirmation and keeps the request revision bound',async()=>{
  const {request,Harness}=setup();render(<Harness/>);await screen.findByRole('heading',{name:'Native fixture'});
  fireEvent.click(screen.getByRole('button',{name:'移除'}));const dialog=await screen.findByRole('alertdialog');
  expect(request.mock.calls.some(([action])=>action==='removePlugin')).toBe(false);
  fireEvent.click(within(dialog).getByRole('checkbox',{name:'我已审阅并确认本次操作'}));fireEvent.click(within(dialog).getByRole('button',{name:'确认操作'}));
  await waitFor(()=>expect(request).toHaveBeenCalledWith('removePlugin',{pluginId:'plugin-1',projectRoot:'fixture/workspace',expected_revision:1,confirmed:true}));
});
it('keeps the inspected active version visible when no inactive candidate remains',async()=>{
  const {request,Harness}=setup({activeOnly:true});render(<Harness/>);
  // The inventory digest can be visible before inspectPlugin returns.
  expect(await screen.findByRole('heading',{name:'当前版本'})).toBeTruthy();
  expect(screen.getByText(first.sha256)).toBeTruthy();
  const details=document.querySelector('.plugin-detail .plugin-candidate-details')!;
  expect(details.textContent).toContain(first.approval_profile_sha256);expect(details.textContent).toContain('MIT');
  expect(details.textContent).toContain('fixture-command');expect(details.textContent).toContain('hooks/hooks.json');
  expect(screen.queryByRole('button',{name:'审阅并激活'})).toBeNull();
  expect(request.mock.calls.some(([action])=>!['listPlugins','inspectPlugin'].includes(action))).toBe(false);
});

it('keeps the inspected current version separate from a staged update without changing selection or sending IPC',async()=>{
  const {request,Harness}=setup({trusted:true,stagedOnly:true});render(<Harness/>);
  const current=await screen.findByText('当前版本 · 1.0',{selector:'summary'});
  const details=current.closest('details')!;
  const choice=screen.getByRole('combobox',{name:'查看版本候选'}) as HTMLSelectElement;
  expect(choice.value).toBe(second.sha256);
  expect(details.open).toBe(false);
  fireEvent.click(current);
  expect(details.open).toBe(true);
  expect(within(details).getByText(first.sha256)).toBeTruthy();
  expect(within(details).getByText('未提供签名')).toBeTruthy();
  expect(within(details).queryByRole('button',{name:'审阅并激活'})).toBeNull();
  expect(choice.value).toBe(second.sha256);
  expect((screen.getByRole('button',{name:'审阅并激活'}) as HTMLButtonElement).disabled).toBe(false);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listPlugins','inspectPlugin']);
});

it.each([null,{...first,sha256:'e'.repeat(64)}])('does not invent current details from a missing or mismatched active record',async inspectActive=>{
  const {request,Harness}=setup({trusted:true,stagedOnly:true,inspectActive});render(<Harness/>);
  const choice=await screen.findByRole('combobox',{name:'查看版本候选'}) as HTMLSelectElement;
  await waitFor(()=>expect(request).toHaveBeenCalledWith('inspectPlugin',{pluginId:'plugin-1',projectRoot:'fixture/workspace'}));
  await waitFor(()=>expect(screen.queryByText('正在读取插件详情')).toBeNull());
  expect(choice.value).toBe(second.sha256);
  expect(screen.queryByText(/当前版本 · /,{selector:'summary'})).toBeNull();
  expect(screen.queryByText(first.sha256)).toBeNull();
});
it("does not display a different inspected SHA as current when the catalogue has no candidates",async()=>{
  const {request,Harness}=setup({activeOnly:true,inspectActive:second});
  const original=request.getMockImplementation()!;
  request.mockImplementation(async(action,payload)=>{
    // A passive inspection can observe a newer snapshot than the earlier list.
    if(action==="inspectPlugin")return {type:"plugin.inspect",plugin_id:base.id,
      record:{...base,active_sha256:second.sha256,candidates:[]},active:second,revision:2};
    return original(action,payload);
  });
  const {container}=render(<Harness/>);
  await screen.findByRole("heading",{name:base.name});
  await waitFor(()=>expect(request).toHaveBeenCalledWith("inspectPlugin",{pluginId:base.id,projectRoot:"fixture/workspace"}));
  await waitFor(()=>expect(screen.queryByText(/\u6b63\u5728\u68c0\u67e5/)).toBeNull());
  expect(container.querySelector(".plugin-candidate-details")).toBeNull();
  expect(screen.queryByText(second.sha256)).toBeNull();
  const summary=screen.getByRole("group",{name:"上次确认的清单摘要"});
  expect(within(summary).getByText(first.sha256)).toBeTruthy();
  expect(screen.getByText(base.install_dir)).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(["listPlugins","inspectPlugin"]);
});
it("keeps the exact inspected active manifest's explicit unavailability distinct from missing details",async()=>{
  const reason="Synthetic exact active descriptor was unavailable";
  const invalid:PluginCandidate={...first,verification:"invalid_descriptor",source:{status:"unavailable",reason:"invalid_descriptor"},components:[],approval:{available:false,error:reason}};
  const {request,Harness}=setup({activeOnly:true,inspectActive:invalid});
  render(<Harness/>);
  expect((await screen.findByRole("alert")).textContent).toContain(reason);
  expect(screen.getByText(first.sha256)).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(["listPlugins","inspectPlugin"]);
});
