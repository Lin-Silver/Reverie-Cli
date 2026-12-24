// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/fixture-current', alternative='C:/fixture-other';
const label='查看上次纠正', readLabel='读取项目记忆';
const prior='2026-01-01T00:00:00.000000002Z', at='2026-01-01T00:00:00.000000003Z';
function snapshot(projectRoot:string,operation_id:unknown,text:string,ancestor='earlier-not-loaded',native_available=true){
  const owner=projectRoot===root?'fixture-owner-a':'fixture-owner-b';
  const before={id:'previous',scope:'project',type:'preference',status:'superseded',version:2,content:text+' prior',
    metadata:{workspace_id:owner},superseded_by:'selected',supersedes:[ancestor],valid_from:prior,valid_to:at,
    source_event_ids:['earlier-proof'],tags:[]};
  const after={...before,id:'selected',status:'active',version:3,content:text+' latest',valid_from:at,valid_to:'',
    provenance:'explicit_correction',superseded_by:'',supersedes:[ancestor,'previous'],source_event_ids:['earlier-proof','proof'],
    evidence:[{event_id:'proof',event_type:'memory_corrected',timestamp:at}]};
  const event={id:'proof',workspace_id:owner,event_type:'memory_corrected',timestamp:at,payload:{memory_id:'previous'}};
  return {type:'memory.management',operation_id,memory:{project_root:projectRoot,native_available,snapshot:{native_revision:native_available?3:0,
    native_items:native_available?[before,after]:[],linked_events:native_available?{proof:event}:{},
    legacy:native_available?null:{diagnostic:{present:true,ownership:'verified',issues:[]},records:[before,after]},
    native_model_projection_applied:false,native_payloads_returned_as_stored:true}}};
}
const refresh=()=>fireEvent.click(screen.getByRole('button',{name:readLabel}));
const open=async()=>fireEvent.click(await screen.findByRole('button',{name:label+' selected'}));
const view=()=>within(screen.getByRole('region',{name:label}));

it.each([['earlier-not-loaded','完整来源',true],['selected','环路来源',false]] as const)(
  'compares otherwise identical valid and self-inheriting correction lineage: %s',async(ancestor,text,expected)=>{
    const request=vi.fn(async(_action:string,payload?:Record<string,unknown>)=>snapshot(root,payload?.operationId,text,ancestor));
    window.reverie={request} as unknown as typeof window.reverie;
    render(<ProjectMemory projectRoot={root}/>);
    refresh();await open();
    if(expected){
      expect(view().getByText(text+' prior')).toBeTruthy();expect(view().getByText(text+' latest')).toBeTruthy();
    }else{
      expect(view().getByText('无法核实上次纠正。')).toBeTruthy();expect(view().queryByText(text+' prior')).toBeNull();
      expect(view().queryByText(text+' latest')).toBeNull();
    }
    expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
  });

it('late A cannot republish correction history after a verified B and a subsequent fresh A with the same item ID',async()=>{
  const pending:{payload:Record<string,unknown>;resolve:(reply:unknown)=>void}[]=[];
  const request=vi.fn((_action:string,payload:Record<string,unknown>)=>new Promise(resolve=>pending.push({payload,resolve})));
  window.reverie={request} as unknown as typeof window.reverie;
  const panel=render(<ProjectMemory projectRoot={root}/>);refresh();
  panel.rerender(<ProjectMemory projectRoot={alternative}/>);refresh();
  await act(async()=>pending[1].resolve(snapshot(alternative,pending[1].payload.operationId,'verified-B')));
  await open();expect(view().getByText('verified-B latest')).toBeTruthy();
  panel.rerender(<ProjectMemory projectRoot={root}/>);refresh();
  await act(async()=>pending[2].resolve(snapshot(root,pending[2].payload.operationId,'fresh-A')));
  await open();expect(view().getByText('fresh-A latest')).toBeTruthy();
  await act(async()=>pending[0].resolve(snapshot(root,pending[0].payload.operationId,'late-A')));
  expect(view().getByText('fresh-A latest')).toBeTruthy();
  expect(view().queryByText('late-A latest')).toBeNull();
  expect(view().queryByText('verified-B latest')).toBeNull();
  expect(request.mock.calls.map(([name,payload])=>[name,payload.projectRoot])).toEqual([
    ['getMemoryManagement',root],['getMemoryManagement',alternative],['getMemoryManagement',root]]);
});

it('a later legacy-only snapshot with matching IDs provides raw evidence, not a prior native correction view',async()=>{
  let nativeAvailable=true;
  const request=vi.fn(async(_action:string,payload?:Record<string,unknown>)=>snapshot(root,payload?.operationId,nativeAvailable?'native':'legacy','earlier-not-loaded',nativeAvailable));
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={root}/>);
  refresh();await open();expect(view().getByText('native latest')).toBeTruthy();
  nativeAvailable=false;refresh();
  const raw=await screen.findByLabelText('原始记忆快照');
  expect(raw.textContent).toContain('legacy latest');
  expect(screen.queryByRole('region',{name:label})).toBeNull();
  expect(screen.queryByRole('button',{name:label+' selected'})).toBeNull();
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement','getMemoryManagement']);
});
