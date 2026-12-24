// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/correction-tip-fixture', label='查看上次纠正', at='2026-01-01T00:00:00.000000002Z';
type Row=Record<string,unknown>;
const tip={id:'tip',scope:'project',type:'fact',status:'active',version:1,provenance:'observed',content:'Synthetic tip',
  metadata:{workspace_id:'fixture-owner'},valid_from:at,valid_to:'',supersedes:[],superseded_by:'',tags:[]};
const predecessor={...tip,id:'previous',status:'superseded',content:'Synthetic prior',superseded_by:'tip',
  valid_from:'2026-01-01T00:00:00.000000001Z',valid_to:at,source_event_ids:[]};
const corrected={...tip,version:2,provenance:'explicit_correction',supersedes:['previous'],source_event_ids:['proof'],
  evidence:[{event_id:'proof',event_type:'memory_corrected',timestamp:at}]};
const proof={id:'proof',workspace_id:'fixture-owner',event_type:'memory_corrected',timestamp:at,payload:{memory_id:'previous'}};
async function open(nativeItems:Row[]){
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='getMemoryManagement')throw Error('Unexpected synthetic route: '+action);
    return {type:'memory.management',operation_id:payload.operationId,memory:{project_root:root,native_available:true,snapshot:{
      native_items:nativeItems,native_revision:2,linked_events:{proof},native_model_projection_applied:false,native_payloads_returned_as_stored:true}}};
  });
  window.reverie={request} as unknown as Window['reverie'];
  render(<ProjectMemory projectRoot={root}/>);
  fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));
  fireEvent.click(await screen.findByRole('button',{name:label+' tip'}));
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement']);
  expect(JSON.parse(screen.getByLabelText('原始记忆快照').textContent!).native_items).toEqual(nativeItems);
  return within(screen.getByRole('region',{name:label}));
}
it('recognizes a complete v1 record as having no previous correction',async()=>{
  expect((await open([tip])).getByText('这条记忆没有纠正记录。')).toBeTruthy();
});
it('continues to verify the immediate v2 lineage when the selected active record is its consistent tip',async()=>{
  const history=await open([predecessor,corrected]);
  expect(history.getByText('Synthetic prior')).toBeTruthy();
  expect(history.getByText('Synthetic tip')).toBeTruthy();
});
it.each([
  ['missing provenance',((row:Row)=>{delete row.provenance;})],
  ['malformed provenance',(row:Row)=>{row.provenance=1;}],
  ['blank provenance',(row:Row)=>{row.provenance=' ';}],
  ['missing version',(row:Row)=>{delete row.version;}],
] as const)('does not claim no previous correction when an otherwise v1 row has %s',async(_,corrupt)=>{
  const changed:Row={...tip};corrupt(changed);
  const history=await open([changed]);
  expect(history.getByText('无法核实上次纠正。')).toBeTruthy();
  expect(history.queryByText('这条记忆没有纠正记录。')).toBeNull();
});
it.each([
  ['the active tip declares another successor',[predecessor,{...corrected,superseded_by:'different-record'}]],
  ['the active tip omits its successor field',[predecessor,Object.fromEntries(Object.entries(corrected).filter(([k])=>k!=='superseded_by'))]],
  ['the previous record ID is duplicated',[predecessor,{...predecessor,content:'Conflicting prior content'},corrected]],
] as const)('does not verify disputed correction lineage when %s',async(_,rows)=>{
  const history=await open([...rows]);
  expect(history.getByText('无法核实上次纠正。')).toBeTruthy();
  expect(history.queryByText('Synthetic prior')).toBeNull();
  expect(history.queryByText('Conflicting prior content')).toBeNull();
});
