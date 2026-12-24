// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import {I18nProvider} from './i18n';

afterEach(cleanup);
const projectRoot='C:/synthetic-preview';
const replies=[{"memory":{"write_allowed":true,"plan":{"automatic_import":false,"can_import":false,"destination_conflicts":[],"diagnostic":{"issues":[],"owner_evidence":[],"ownership":"absent","present":false,"record_count":0,"revision":null,"schema_version":null,"source_digest":""},"would_import":0,"would_preserve_history":0},"native_available":false},"type":"memory.import-plan"},{"memory":{"write_allowed":true,"plan":{"automatic_import":false,"can_import":false,"destination_conflicts":[],"diagnostic":{"issues":["Only the verified frozen Python schema 2 can be inspected for import; original preserved."],"owner_evidence":[],"ownership":"unreadable","present":true,"record_count":0,"revision":null,"schema_version":77,"source_digest":"b0cca30d97ddd3b6c0e27abfea512b2cb7e298098e71797c04198b7d1aefb51e"},"would_import":0,"would_preserve_history":0},"native_available":false},"type":"memory.import-plan"},{"memory":{"write_allowed":true,"plan":{"automatic_import":false,"can_import":true,"destination_conflicts":[],"diagnostic":{"issues":[],"owner_evidence":[],"ownership":"verified","present":true,"record_count":0,"revision":9,"schema_version":2,"source_digest":"4abef32baa7360938393ae180fc405864ff46512484541e6e461d7eb4b18b3e3"},"would_import":0,"would_preserve_history":0},"native_available":false},"type":"memory.import-plan"}];
// Captured Windows SDK responses (FCA4F5FD), with synthetic paths and owner evidence omitted.
it.each([
  [0,false,false,'absent'],
  [1,false,false,'unsupported'],
  [2,true,true,'verified empty']
] as const)('distinguishes native preview %s (%s, %s, %s)',async (index,hasZero,canReview,state)=>{
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='previewLegacyMemoryImport')throw Error('Unexpected '+action);
    const reply=replies[index];
    return {...reply,operation_id:payload.operationId,memory:{...reply.memory,project_root:projectRoot}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language="en-US"><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:'Preview legacy import'}));
  const plan=await screen.findByLabelText('Legacy import plan');
  expect(JSON.parse(plan.textContent??'')).toEqual(replies[index].memory.plan);
  expect(!!screen.queryByText('Legacy records found: 0.')).toBe(hasZero);
  expect(!!screen.queryByRole('button',{name:'Review import'})).toBe(canReview);
  if(state==='unsupported'){
    expect(screen.getByRole('status').textContent).toContain('See diagnostics');
    expect(plan.textContent).toContain('Only the verified frozen Python schema 2');
  }
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
});

it('reports a destination conflict without blaming the verified source',async()=>{
  const eligible=replies[2];
  const blocked={...eligible.memory.plan,can_import:false,diagnostic:{...eligible.memory.plan.diagnostic,database_path:"C:/synthetic-preview/legacy.sqlite3",json_path:"C:/synthetic-preview/legacy.json",record_count:1},destination_conflicts:['synthetic-collision-id'],would_import:1};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='previewLegacyMemoryImport')throw Error('Unexpected '+action);
    return {...eligible,operation_id:payload.operationId,memory:{...eligible.memory,project_root:projectRoot,native_available:true,plan:blocked}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language="en-US"><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:'Preview legacy import'}));
  const plan=await screen.findByLabelText('Legacy import plan');
  expect(JSON.parse(plan.textContent??'')).toEqual(blocked);
  expect(screen.getByText('Legacy records found: 1.')).toBeTruthy();
  const status=screen.getByRole('status').textContent??'';
  expect(status).not.toContain('synthetic-collision-id');
  expect(status).toBe('The destination reports a conflicting memory ID (an existing record or a deletion marker). Nothing was imported. See diagnostics.');
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
});
