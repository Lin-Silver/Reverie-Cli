// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {PluginsView} from './PluginsView';
import {usePlugins} from './plugin-state';
import type {PluginsState,PluginRecord} from './types';

afterEach(cleanup);
const record:PluginRecord={id:'plugin-1',name:'Update fixture',family:'extension',version:'1',status:'ready',status_label:'ready',enabled:true,trusted:true,protocol_status:'compatible',protocol_label:'compatible',tool_count:0,command_count:0,skill_count:0,entry_path:'',install_dir:'fixture',active_sha256:'a'.repeat(64),auto_update:true,candidates:[]};
const state:PluginsState={revision:1,summary:{},records:[record]};
function setup(){
  const listeners=new Set<(event:Record<string,unknown>)=>void>();
  let resolveRefresh:(reply:Record<string,unknown>)=>void=()=>{throw new Error('No refresh is pending.');};
  let rejectRefresh:(failure:Error)=>void=()=>{throw new Error('No refresh is pending.');};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listPlugins')return {type:'plugins',plugins:structuredClone(state)};
    if(action==='inspectPlugin')return {type:'plugin.inspect',plugin_id:record.id,record:structuredClone(record),active:null,revision:1};
    if(action==='refreshPlugins')return await new Promise<Record<string,unknown>>((resolve,reject)=>{resolveRefresh=resolve;rejectRefresh=reject;});
    if(action==='stopPluginOperation')return {type:'plugin.control',operation_id:payload.operation_id,cancelled:true};
    throw new Error(`Unexpected request ${action}`);
  });
  window.reverie={request,onEvent:(listener:(event:Record<string,unknown>)=>void)=>{listeners.add(listener);return()=>listeners.delete(listener);}} as unknown as typeof window.reverie;
  const publish=vi.fn();
  function Harness({root='project-a',active=true,startupEvents}:{root?:string;active?:boolean;startupEvents?:Record<string,unknown>[]}){const controller=usePlugins(active,root,publish,startupEvents);return active?<PluginsView controller={controller}/>:null;}
  const emit=(event:Record<string,unknown>)=>act(()=>{for(const listener of listeners)listener({type:'prompt.event',event});});
  const finish=async(reply:Record<string,unknown>)=>{await act(async()=>resolveRefresh({type:'plugins',plugins:structuredClone(state),...reply}));};
  const fail=async(message:string)=>{await act(async()=>rejectRefresh(new Error(message)));};
  const begin=async()=>{await screen.findByRole('heading',{name:record.name});fireEvent.click(screen.getByRole('button',{name:'重新扫描'}));await waitFor(()=>expect(request.mock.calls.some(([action])=>action==='refreshPlugins')).toBe(true));return request.mock.calls.find(([action])=>action==='refreshPlugins')![1];};
  return {Harness,request,publish,emit,finish,fail,begin,listeners};
}

it('retains automatic startup before the project resolves and waits for its actual terminal result after Stop',async()=>{
  const x=setup(),view=render(<x.Harness root="" active={false}/>);
  x.emit({type:'extension.progress',automatic:true,project_root:'project-a',operation_id:'startup-1',phase:'started'});
  x.emit({type:'plugin.update_check',automatic:true,project_root:'project-a',operation_id:'startup-1',plugin_id:'plugin-1',phase:'health'});
  view.rerender(<x.Harness/>);await screen.findByRole('heading',{name:record.name});
  expect(screen.getByText(/正在检查插件更新/)).toBeTruthy();
  expect(screen.getByText('健康检查')).toBeTruthy();fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(x.request).toHaveBeenCalledWith('stopPluginOperation',{operation_id:'startup-1'}));
  x.emit({type:'extension.progress',automatic:true,project_root:'project-a',operation_id:'startup-1',phase:'completed'});
  expect(screen.getByRole('button',{name:'停止'})).toBeTruthy();
  x.emit({type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'plugins',operation_id:'startup-1',status:'cancelled',plugins:{...state,revision:2},checks:[{plugin_id:'plugin-1',status:'activated',sha256:'c'.repeat(64)}]}});
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();expect(screen.getByText('已激活')).toBeTruthy();expect(screen.getByText('插件更新检查已取消')).toBeTruthy();
});

it('replays only native startup presentation and does not regress a terminal result to late started',async()=>{
  const x=setup(),started={type:'extension.progress',automatic:true,project_root:'project-a',operation_id:'startup-2',phase:'started'};
  render(<x.Harness startupEvents={[started,{type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'plugins',operation_id:'startup-2',status:'completed',plugins:{...state,revision:2},checks:[{plugin_id:'plugin-1',status:'unchanged'}]}}]}/>);
  expect(await screen.findByText('插件更新检查已完成')).toBeTruthy();expect(screen.getByText('无变化')).toBeTruthy();
  x.emit(started);expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
  expect(x.request.mock.calls.some(([action])=>action==='refreshPlugins'||action==='stopPluginOperation')).toBe(false);
});

it('keeps automatic checks scoped to their project and rejects a mismatched final operation',async()=>{
  const x=setup();render(<x.Harness/>);await screen.findByRole('heading',{name:record.name});
  x.emit({type:'extension.progress',automatic:true,project_root:'project-b',operation_id:'other-project',phase:'started'});
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
  x.emit({type:'extension.progress',automatic:true,project_root:'project-a',operation_id:'startup-3',phase:'started'});
  x.emit({type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'plugins',operation_id:'wrong',status:'completed',plugins:{...state,revision:99},checks:[]}});
  expect(screen.getByRole('button',{name:'停止'})).toBeTruthy();expect(x.publish.mock.calls.some(([plugins])=>plugins.revision===99)).toBe(false);
  x.emit({type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'error',error:'STARTUP_SOURCE_FAILURE'}});
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();expect(screen.getByRole('alert')).toBeTruthy();
  fireEvent.click(screen.getByText('技术详情'));expect(screen.getByText('STARTUP_SOURCE_FAILURE')).toBeTruthy();
});

it('binds refresh to a cancellable operation and waits beyond Stop and completed events for its final reply',async()=>{
  const x=setup();render(<x.Harness/>);const payload=await x.begin();
  expect(payload).toEqual({projectRoot:'project-a',operation_id:expect.any(String)});
  expect((screen.getByRole('button',{name:'重新扫描'}) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText(/正在检查插件更新/)).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(x.request).toHaveBeenCalledWith('stopPluginOperation',{operation_id:payload.operation_id}));
  expect(screen.getByText(/正在检查插件更新/)).toBeTruthy();
  expect(screen.queryByText('插件更新检查已取消')).toBeNull();
  x.emit({type:'extension.progress',operation_id:payload.operation_id,project_root:'project-a',phase:'completed'});
  expect(screen.getByText(/正在检查插件更新/)).toBeTruthy();
  await x.finish({operation_id:payload.operation_id,status:'cancelled',checks:[]});
  expect(screen.getByText('插件更新检查已取消')).toBeTruthy();
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
});

it('shows only matching project and operation phases and keeps activated results after cancellation',async()=>{
  const x=setup();render(<x.Harness/>);const payload=await x.begin(),id=payload.operation_id;
  x.emit({type:'plugin.update_check',operation_id:'wrong',project_root:'project-a',plugin_id:'WRONG_OPERATION',phase:'checking'});
  x.emit({type:'plugin.update_check',operation_id:id,project_root:'project-b',plugin_id:'WRONG_PROJECT',phase:'checking'});
  expect(screen.queryByText('WRONG_OPERATION')).toBeNull();expect(screen.queryByText('WRONG_PROJECT')).toBeNull();
  x.emit({type:'plugin.update_check',operation_id:id,project_root:'project-a',plugin_id:'plugin-1',phase:'health',candidate_sha256:'c'.repeat(64)});
  expect(screen.getByText('健康检查')).toBeTruthy();
  x.emit({type:'plugin.update_check',operation_id:id,project_root:'project-a',plugin_id:'plugin-1',status:'activated',previous_sha256:record.active_sha256,sha256:'c'.repeat(64)});
  expect(screen.getByText('已激活')).toBeTruthy();
  await x.finish({operation_id:id,status:'cancelled',checks:[{plugin_id:'plugin-1',status:'activated',previous_sha256:record.active_sha256,sha256:'c'.repeat(64)},{plugin_id:'plugin-2',status:'cancelled_before_activation',error:'Cancelled before activation commit.'}]});
  expect(screen.getByText('已激活')).toBeTruthy();expect(screen.getByText('激活前已取消')).toBeTruthy();
  expect(screen.getByText('c'.repeat(64))).toBeTruthy();
  const stops=x.request.mock.calls.filter(([action])=>action==='stopPluginOperation').length;
  x.emit({type:'plugin.update_check',operation_id:id,project_root:'project-a',plugin_id:'LATE_EVENT',status:'failed'});
  expect(screen.queryByText('LATE_EVENT')).toBeNull();expect(x.request.mock.calls.filter(([action])=>action==='stopPluginOperation')).toHaveLength(stops);
});

it('retains refresh and progress across page navigation',async()=>{
  const x=setup(),view=render(<x.Harness/>);const payload=await x.begin();
  view.rerender(<x.Harness active={false}/>);
  x.emit({type:'plugin.update_check',operation_id:payload.operation_id,project_root:'project-a',plugin_id:'plugin-1',phase:'preparing'});
  view.rerender(<x.Harness/>);
  expect(within(screen.getByRole('region',{name:'插件更新检查'})).getByText('准备候选')).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'停止'}));
  await waitFor(()=>expect(x.request).toHaveBeenCalledWith('stopPluginOperation',{operation_id:payload.operation_id}));
  await x.finish({operation_id:payload.operation_id,status:'cancelled',checks:[]});
});

it('does not show old project pending, progress, result or failure in another project',async()=>{
  const x=setup(),view=render(<x.Harness/>);const payload=await x.begin();
  view.rerender(<x.Harness root="project-b"/>);
  await waitFor(()=>expect(x.request).toHaveBeenCalledWith('listPlugins',{projectRoot:'project-b'}));
  expect(screen.queryByText(/正在检查插件更新/)).toBeNull();expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
  x.emit({type:'plugin.update_check',operation_id:payload.operation_id,project_root:'project-a',plugin_id:'OLD_PROJECT_EVENT',phase:'health'});
  await x.fail('OLD_PROJECT_FAILURE');
  expect(screen.queryByText('OLD_PROJECT_EVENT')).toBeNull();expect(screen.queryByText('OLD_PROJECT_FAILURE')).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
});

it.each(['awaiting_approval','awaiting_project_enable','failed'])('retains the actual %s item and its technical reason',async status=>{
  const x=setup();render(<x.Harness/>);const payload=await x.begin();
  await x.finish({operation_id:payload.operation_id,status:'completed',checks:[{plugin_id:'plugin-1',status,reason:'REVIEW_OR_FAILURE_REASON',candidate_sha256:'d'.repeat(64)}]});
  expect(screen.getByText({awaiting_approval:'等待审阅批准',awaiting_project_enable:'等待项目启用',failed:'检查失败'}[status]!)).toBeTruthy();
  expect(screen.getByText(/REVIEW_OR_FAILURE_REASON/)).toBeTruthy();expect(screen.getByText('d'.repeat(64))).toBeTruthy();
});

it('presents already_checking separately without claiming completion',async()=>{
  const x=setup();render(<x.Harness/>);const payload=await x.begin();
  await x.finish({operation_id:payload.operation_id,status:'already_checking',checks:[]});
  expect(screen.getByText('已有更新检查正在进行')).toBeTruthy();expect(screen.queryByText('插件更新检查已完成')).toBeNull();
});

it('keeps committed results but marks unfinished checks as unconfirmed after a failed request',async()=>{
  const x=setup();render(<x.Harness/>);const payload=await x.begin();
  x.emit({type:'plugin.update_check',operation_id:payload.operation_id,project_root:'project-a',plugin_id:'plugin-1',status:'activated',sha256:'c'.repeat(64)});
  x.emit({type:'plugin.update_check',operation_id:payload.operation_id,project_root:'project-a',plugin_id:'plugin-2',phase:'health'});
  await x.fail('Connection closed before the operation result.');
  expect(screen.queryByRole('button',{name:'停止'})).toBeNull();
  expect(screen.getByText('已激活')).toBeTruthy();
  expect(screen.getByText('插件更新检查未能完成')).toBeTruthy();
  expect(screen.getByText('结果未确认')).toBeTruthy();
});

it('rejects a final reply with another operation identity before publishing its plugin state',async()=>{
  const x=setup();render(<x.Harness/>);await x.begin();
  await x.finish({operation_id:'OTHER_OPERATION',status:'completed',checks:[],plugins:{...state,revision:99,records:[{...record,active_sha256:'WRONG_REPLY_HASH'}]}});
  expect(x.publish.mock.calls.some(([plugins])=>plugins.revision===99)).toBe(false);
  expect(screen.getByRole('alert')).toBeTruthy();
  expect(screen.queryByText('插件更新检查已完成')).toBeNull();
});
