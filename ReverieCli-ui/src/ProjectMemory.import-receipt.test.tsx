// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});

const projectRoot='C:/synthetic-memory';
const digest='a'.repeat(64);
const revision=1;
const plan={
  can_import:true,
  diagnostic:{source_digest:digest,present:true,ownership:'verified',issues:[],record_count:0,schema_version:2},
  would_import:0,would_preserve_history:0,destination_conflicts:[],automatic_import:false
};
const receipt={
  source_digest:digest,legacy_revision:0,imported:0,revision,source_format:'sqlite_schema2',
  backup:{complete:true,source:'synthetic-before.sqlite3',backup_path:'synthetic-backup.sqlite3',sha256:'b'.repeat(64)}
};
const committed='Legacy memory import committed.';
const unconfirmed='Could not confirm the memory operation result. Read the project memory again to check.';
const readAgain='Read again to verify the outcome. Do not retry automatically.';

async function explicitlyConfirm(returned:unknown,nativeRevision:unknown=revision) {
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==projectRoot)throw Error('Unexpected synthetic owner');
    if(action==='previewLegacyMemoryImport')return {
      type:'memory.import-plan',operation_id:payload.operationId,
      memory:{project_root:projectRoot,native_available:false,write_allowed:true,plan}
    };
    if(action==='importLegacyMemory')return {
      type:'memory.mutation',operation_id:payload.operationId,
      memory:{project_root:projectRoot,native_revision:nativeRevision,receipt:returned}
    };
    if(action==='getMemoryManagement')return {type:'memory.management',operation_id:payload.operationId,
      memory:{project_root:projectRoot,native_available:true,snapshot:{native_revision:0,native_items:[]}}};
    throw Error('Unexpected synthetic operation: '+action);
  });
  vi.stubGlobal('reverie',{request});
  render(<I18nProvider language="en-US"><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:'Preview legacy import'}));
  fireEvent.click(await screen.findByRole('button',{name:'Review import'}));
  const dialog=screen.getByRole('dialog');
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
  fireEvent.click(within(dialog).getByRole('button',{name:'Confirm import'}));
  await waitFor(()=>expect(screen.getByRole<HTMLButtonElement>('button',{name:'Preview legacy import'}).disabled).toBe(false));
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport','importLegacyMemory']);
  const attempted=request.mock.calls[1]?.[1];
  expect(attempted).toEqual({projectRoot,operationId:expect.any(String),sourceDigest:digest,confirmed:true});
  expect(attempted?.operationId).not.toEqual(request.mock.calls[0]?.[1].operationId);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
}

it('does not release a confirmed import floor on a stale management read',async()=>{
  await explicitlyConfirm(receipt);
  fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
  expect((await screen.findByRole('alert')).textContent).toContain('older than the confirmed operation');
  expect(screen.queryByLabelText('Raw memory snapshot')).toBeNull();
});

it('recognizes a matching native-shaped import receipt for a verified empty legacy source',async()=>{
  await explicitlyConfirm(receipt);
  expect(screen.getByText(committed)).toBeTruthy();
  const output=screen.getByLabelText('Memory operation receipt');
  expect(JSON.parse(output.textContent??'').receipt).toEqual(receipt);
  expect(screen.queryByRole('alert')).toBeNull();
});

it.each([
  ['contradictory imported count',{...receipt,imported:1},revision],
  ['missing receipt fields',{},revision],
  ['non-object receipt','not a native receipt',revision],
  ['another source digest',{...receipt,source_digest:'c'.repeat(64)},revision],
  ['disagreeing native revisions',receipt,revision+1],
  ['non-integer imported count',{...receipt,imported:0.5},revision]
] as const)('does not call an import committed with %s',async(_description,returned,nativeRevision)=>{
  await explicitlyConfirm(returned,nativeRevision);
  expect(screen.queryByText(committed)).toBeNull();
  expect(screen.getByRole('alert').textContent).toBe(unconfirmed);
  expect(screen.getByText(readAgain)).toBeTruthy();
  expect(screen.queryByLabelText('Memory operation receipt')).toBeNull();
});
