// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/a', at='2026-01-01T00:00:00.000000002Z', label='查看上次纠正';
function make(){
 const before={id:'old',scope:'project',status:'superseded',type:'preference',version:1,content:'Old safe content',superseded_by:'new',metadata:{workspace_id:'owner'},valid_from:'2026-01-01T00:00:00.000000001Z',valid_to:at,source_event_ids:[],supersedes:[],tags:[]};
 const after={...before,id:'new',status:'active',version:2,content:'New safe content',valid_from:at,valid_to:'',superseded_by:'',provenance:'explicit_correction',supersedes:['old'],source_event_ids:['proof'],evidence:[{event_id:'proof',event_type:'memory_corrected',timestamp:at}]};
 const event={id:'proof',workspace_id:'owner',event_type:'memory_corrected',timestamp:at,payload:{memory_id:'old',content:'DO NOT ECHO'}};
 return {type:'memory.management',memory:{project_root:root,native_available:true,snapshot:{native_revision:2,native_items:[before,after,{...after,id:'solo',provenance:'explicit_statement',version:1,supersedes:[]},{...after,id:'private',scope:'session',content:'DO NOT ECHO SESSION'}],linked_events:{proof:event},native_model_projection_applied:false,native_payloads_returned_as_stored:true}}};
}
function mount(reply=make()){
 const request=vi.fn(async(_action:string,payload?:Record<string,unknown>)=>({...reply,operation_id:payload?.operationId}));
 window.reverie={request} as unknown as typeof window.reverie;
 return {request,panel:render(<ProjectMemory projectRoot={root}/>)};
}
const refresh=()=>fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));
const open=async(id='new')=>fireEvent.click(await screen.findByRole('button',{name:label+' '+id}));
const area=()=>screen.getByRole('region',{name:label});
it('discloses selected previous correction with no new IPC, and only one selection',async()=>{
 const {request}=mount();refresh();expect(screen.queryByRole('region',{name:label})).toBeNull();await open();
 expect(within(area()).getByText('Old safe content')).toBeTruthy();expect(within(area()).getByText('New safe content')).toBeTruthy();
 expect(area().textContent).not.toContain('DO NOT ECHO');expect(screen.queryByRole('button',{name:label+' private'})).toBeNull();
 await open('solo');expect(within(area()).getByText('这条记忆没有纠正记录。')).toBeTruthy();await open('solo');
 expect(screen.queryByRole('region',{name:label})).toBeNull();expect(request.mock.calls.map(x=>x[0])).toEqual(['getMemoryManagement']);
});
it('distinguishes incomplete evidence, without any raw content',async()=>{
 const reply=make();reply.memory.snapshot.linked_events.proof.workspace_id='foreign';mount(reply);refresh();await open();
 expect(within(area()).getByText('无法核实上次纠正。')).toBeTruthy();expect(area().textContent).not.toContain('Old safe content');
});
it('refresh or A to B to A clears previously authorized view',async()=>{
 const {request,panel}=mount();refresh();await open();refresh();expect(screen.queryByRole('region',{name:label})).toBeNull();
 await open();panel.rerender(<ProjectMemory projectRoot="C:/b"/>);expect(screen.queryByRole('button',{name:label+' new'})).toBeNull();
 panel.rerender(<ProjectMemory projectRoot={root}/>);expect(screen.queryByRole('region',{name:label})).toBeNull();
 expect(request).toHaveBeenCalledTimes(2);
});

it('does not open history from a late prior-project management reply',async()=>{
 let settle: (value:unknown)=>void=()=>{};
 const request=vi.fn(()=>new Promise(resolve=>{settle=resolve}));
 window.reverie={request} as unknown as typeof window.reverie;
 const panel=render(<ProjectMemory projectRoot={root}/>);refresh();
 panel.rerender(<ProjectMemory projectRoot="C:/b"/>);
 await act(async()=>settle({...make(),operation_id:'late'}));
 expect(screen.queryByRole('button',{name:label+' new'})).toBeNull();
 expect(screen.queryByRole('region',{name:label})).toBeNull();
 expect(request).toHaveBeenCalledTimes(1);
});

it.each(['changed','missing'] as const)('keeps latest correction unavailable after a %s inherited lineage prefix without exposing earlier text',async broken=>{
 const now='2026-01-01T00:00:00.000000003Z';
 const valid=make();
 const snapshot=valid.memory.snapshot;
 const first=structuredClone(snapshot.native_items[0]);
 const storedSecond=snapshot.native_items[1];
 if(!('evidence' in storedSecond))throw new Error('Fixture is missing previous correction evidence');
 const second={...structuredClone(storedSecond),status:'superseded',superseded_by:'latest',valid_to:now};
 const third={...second,id:'latest',version:3,status:'active',superseded_by:'',valid_from:now,valid_to:'',
   content:'Third safe content',supersedes:['old','new'],source_event_ids:['proof','proof-2'],
   evidence:[...second.evidence,{event_id:'proof-2',event_type:'memory_corrected',timestamp:now}]};
 const secondProof={...snapshot.linked_events.proof,id:'proof-2',timestamp:now,payload:{memory_id:'new',content:'DO NOT ECHO'}};
 const response={...valid,memory:{...valid.memory,snapshot:{
   ...snapshot,native_revision:3,native_items:broken==='missing'?[second,third]:[first,second,third],
   linked_events:{...snapshot.linked_events,'proof-2':secondProof},
 }}};
 let current=response;
 const request=vi.fn(async(_action:string,payload?:Record<string,unknown>)=>({...structuredClone(current),operation_id:payload?.operationId}));
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);
 refresh();await open('latest');
 expect(within(area()).getByText('New safe content')).toBeTruthy();
 expect(within(area()).getByText('Third safe content')).toBeTruthy();
 expect(area().textContent).not.toContain('Old safe content');
 const altered=structuredClone(response);
 altered.memory.snapshot.native_revision=4;
 altered.memory.snapshot.native_items.at(-1)!.supersedes=broken==='missing'?['new']:['another-record','new'];
 current=altered;
 refresh();expect(screen.queryByRole('region',{name:label})).toBeNull();
 await open('latest');
 expect(within(area()).getByText('无法核实上次纠正。')).toBeTruthy();
 expect(area().textContent).not.toContain('Old safe content');
 expect(area().textContent).not.toContain('New safe content');
 expect(area().textContent).not.toContain('Third safe content');
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','getMemoryManagement']);
});