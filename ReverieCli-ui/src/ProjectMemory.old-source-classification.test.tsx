// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const projectRoot='C:/synthetic-archive-project';
const id='mem_synthetic_duplicate';
const owner=[{source:'project_metadata.json',workspace_id:'a123456789abcdef',project_path:projectRoot}];
type Diagnostic={present:boolean;database_path:string;json_path:string;schema_version:number|null;revision:number|null;source_digest:string;record_count:number;owner_evidence:readonly unknown[];issues:readonly string[];ownership:string};
const base:Diagnostic={present:true,database_path:'C:/synthetic/old/memory.sqlite3',json_path:'C:/synthetic/old/memory_items.json',
  revision:null,schema_version:null,source_digest:'a'.repeat(64),record_count:0,owner_evidence:[],issues:[],ownership:'unreadable'};
const unsupported={...base,schema_version:77,issues:['Only the verified frozen Python schema 2 can be inspected for import; original preserved.']};
const unreadable={...base,issues:['Synthetic malformed JSON; original preserved.']};
const absent={...base,present:false,ownership:'absent',source_digest:''};
const jsonVerified={...base,ownership:'verified',owner_evidence:owner,record_count:1};
const generic='Legacy memory was found, but import is currently unavailable. See diagnostics.';
const duplicateLabel='The destination reports a conflicting memory ID (an existing record or a deletion marker). Nothing was imported. See diagnostics.';
const unreadableLabel='The legacy memory store exists but could not be read.';

function mount(diagnostic:Diagnostic,{mode='preview',collision=false,allow=false,native=collision,writeAllowed=true,language='en-US'}:{mode?:'read'|'preview';collision?:boolean;allow?:boolean;native?:boolean;writeAllowed?:boolean;language?:UiLanguage}={}){
  const snapshot={native_revision:0,native_items:[],retained_event_links:[],linked_events:{},legacy:{diagnostic,records:[]}};
  const plan={diagnostic,can_import:allow,would_import:diagnostic.record_count,would_preserve_history:0,
    destination_conflicts:collision?[id]:[],automatic_import:false};
  const action=mode==='preview'?'previewLegacyMemoryImport':'getMemoryManagement';
  const request=vi.fn(async(actual:string,payload:Record<string,unknown>)=>{
    expect(actual).toBe(action);
    expect(payload.projectRoot).toBe(projectRoot);
    const fields=mode==='preview'?{plan,write_allowed:writeAllowed}:{snapshot};
    return {type:mode==='preview'?'memory.import-plan':'memory.management',operation_id:payload.operationId,
      memory:{project_root:projectRoot,native_available:native,...fields}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:language==='zh-CN'?(mode==='preview'?'预览旧库导入':'读取项目记忆'):(mode==='preview'?'Preview legacy import':'Read project memory')}));
  return {mode,action,request,plan,snapshot};
}

async function evidence(diagnostic:typeof base,options:Parameters<typeof mount>[1]={}){
  const {mode,action,request,plan,snapshot}=mount(diagnostic,options);
  const raw=await screen.findByLabelText(options.language==='zh-CN'?(mode==='preview'?'旧库导入计划':'原始记忆快照'):(mode==='preview'?'Legacy import plan':'Raw memory snapshot'));
  expect(JSON.parse(raw.textContent??'')).toEqual(mode==='preview'?plan:snapshot);
  expect(request.mock.calls.map(([actual])=>actual)).toEqual([action]);
}

it('does not label an absent archive as damaged',async()=>{
  await evidence(absent);
  expect(screen.getByText('No legacy memory source was detected.')).toBeTruthy();
  expect(screen.queryByText(unreadableLabel)).toBeNull();
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
});
it('identifies a genuinely unreadable archive without assigning a zero or offering review',async()=>{
  await evidence(unreadable,{mode:'read'});
  expect(screen.getByRole('status').textContent).toBe(unreadableLabel);
  expect(screen.queryByText('Legacy records found: 0.')).toBeNull();
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
});
it('keeps a compatible plain JSON archive with verified project sidecar import-reviewable; this test never imports',async()=>{
  await evidence(jsonVerified,{allow:true});
  expect(screen.getByText('Legacy records found: 1.')).toBeTruthy();
  expect(screen.getByRole('button',{name:'Review import'})).toBeTruthy();
});
it('gives a valid fixed-owner JSON collision the same destination diagnostic as an SQLite collision',async()=>{
  await evidence(jsonVerified,{collision:true});
  expect(screen.getByRole('status').textContent).toBe(duplicateLabel);
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
});
it('does not call an explicitly parsed unsupported SQLite schema unreadable in the management summary',async()=>{
  await evidence(unsupported,{mode:'read'});
  expect(screen.queryByText(unreadableLabel)).toBeNull();
  expect(screen.getByRole('status').textContent).toMatch(/unsupported|not support/i);
});

it('summarizes a definite unsupported preview and its separate read-only restriction in Chinese',async()=>{
  await evidence(unsupported,{language:'zh-CN',writeAllowed:false});
  expect(screen.getByRole('status').textContent).toBe('检测到当前版本不支持的旧版 SQLite 架构。请查看诊断。当前项目也不允许写入。');
  expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();
});

it.each([
  ['unrelated extra problem',{...unsupported,issues:[...unsupported.issues,'Synthetic additional source error']}],
  ['parsed supported version without reliable content',{...unreadable,schema_version:2}],
] as const)('does not replace an existing source problem with a misleading schema-only summary (%s)',async(_,diagnostic)=>{
  await evidence(diagnostic,{mode:'read'});
  expect(screen.getByRole('status').textContent).toBe(unreadableLabel);
});

it('keeps ownership conflict ahead of a parsed version mismatch',async()=>{
  await evidence({...unsupported,ownership:'conflict',issues:[...unsupported.issues,'Synthetic different owner']},{mode:'read'});
  expect(screen.getByRole('status').textContent).toBe('Legacy memory ownership conflicts with the current project.');
});

it('reports a supported plain JSON destination clash with complete payload ownership evidence',async()=>{
  const payloadOwner={source:'memory.payload.metadata.workspace_id',workspace_id:'a123456789abcdef'};
  await evidence({...jsonVerified,owner_evidence:[payloadOwner]},{collision:true,language:'zh-CN'});
  expect(screen.getByRole('status').textContent).toBe('目标库报告记忆 ID 冲突（可能为现有记录或删除标记）。本次未导入。请查看诊断。');
  expect(screen.queryByRole('button',{name:'审阅导入'})).toBeNull();
});

it.each([
  ['no owner evidence',{...jsonVerified,owner_evidence:[]}],
  ['sidecar points to a different project',{...jsonVerified,owner_evidence:[{...owner[0],project_path:'C:/synthetic-another-project'}]}],
  ['incompatible source issue',{...jsonVerified,issues:['Synthetic incompatible source']}],
  ['missing digest',{...jsonVerified,source_digest:''}],
] as const)('does not infer a verified plain JSON destination clash from insufficient evidence (%s)',async(_,diagnostic)=>{
  await evidence(diagnostic,{collision:true});
  expect(screen.getByRole('status').textContent).toBe(generic);
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
});

it('keeps inconsistent destination receipts generic if no native store was observed',async()=>{
  await evidence(jsonVerified,{collision:true,native:false});
  expect(screen.getByRole('status').textContent).toBe(generic);
  expect(screen.queryByRole('button',{name:'Review import'})).toBeNull();
});