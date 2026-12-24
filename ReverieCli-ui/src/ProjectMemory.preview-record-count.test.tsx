// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);

const projectRoot='C:/synthetic-memory-preview-count';
const locales={
  'zh-CN':{preview:'预览旧库导入',plan:'旧库导入计划',summary:'旧库预览摘要',review:'审阅导入',count:/^发现 .* 条旧库记录。$/},
  'en-US':{preview:'Preview legacy import',plan:'Legacy import plan',summary:'Legacy import preview summary',review:'Review import',count:/^Legacy records found: .*\.$/},
} as const;

async function preview(language:UiLanguage,{diagnostic,compatible=false,writeAllowed=false}:{diagnostic:unknown;compatible?:boolean;writeAllowed?:boolean}){
  const labels=locales[language];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='previewLegacyMemoryImport')throw Error('Unexpected action '+action);
    const fields=writeAllowed?{write_allowed:true}:{write_allowed:false,write_denial:'permission_or_settings'};
    return {type:'memory.import-plan',operation_id:payload.operationId,memory:{
      project_root:projectRoot,...fields,
      plan:{can_import:compatible,would_import:22,would_preserve_history:2,diagnostic}
    }};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  expect(screen.queryByRole('heading',{name:labels.summary})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:labels.preview}));
  const raw=await screen.findByLabelText(labels.plan);
  expect(JSON.parse(raw.textContent??'').diagnostic).toEqual(diagnostic);
  expect(screen.queryByRole('button',{name:labels.review})).toBeNull();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
  return labels;
}

it('gives the read-only Chinese plan one distinct navigable heading and a visible detected count',async ()=>{
  const labels=await preview('zh-CN',{diagnostic:{present:true,record_count:12,source_digest:'b'.repeat(64)},compatible:true});
  expect(screen.getByRole('heading',{name:labels.summary,level:3})).toBeTruthy();
  expect(screen.queryByRole('region',{name:labels.summary})).toBeNull();
  expect(screen.queryAllByLabelText(labels.plan)).toHaveLength(1);
  expect(screen.getByText('发现 12 条旧库记录。')).toBeTruthy();
  expect(screen.getByText('当前项目可预览旧库，但不允许写入。')).toBeTruthy();
});

it('shows an actual zero for an existing empty source, not the corresponding raw would_import field',async ()=>{
  await preview('en-US',{diagnostic:{present:true,record_count:0,ownership:'verified',issues:[]},compatible:true});
  expect(screen.getByText('Legacy records found: 0.')).toBeTruthy();
});

it('calls a nonzero blocked result detected records, not importable records',async ()=>{
  const labels=await preview('en-US',{diagnostic:{present:true,record_count:7,issues:['Synthetic compatibility problem.']},writeAllowed:true});
  expect(screen.getByRole('heading',{name:labels.summary,level:3})).toBeTruthy();
  expect(screen.getByText('Legacy records found: 7.')).toBeTruthy();
  expect(screen.getByRole('status').textContent).toBe('Legacy memory was found, but import is currently unavailable. See diagnostics.');
  expect(screen.queryByText(/22 .* records/)).toBeNull();
});

it.each([
  ['not a detected source',{present:false,record_count:0}],
  ['unknown source presence',{record_count:9}],
  ['older plan has no count',{present:true}],
  ['numeric string is not a count',{present:true,record_count:'9'}],
  ['negative count',{present:true,record_count:-1}],
  ['fractional count',{present:true,record_count:1.1}],
  ['unreliable integer greater than MAX_SAFE_INTEGER',{present:true,record_count:9007199254740992}],
  ['malformed diagnostic array',[{present:true,record_count:9}]],
] as const)('keeps the plan but does not invent a visible count: %s',async (_,diagnostic)=>{
  const labels=await preview('en-US',{diagnostic});
  expect(screen.getByRole('heading',{name:labels.summary,level:3})).toBeTruthy();
  expect(screen.queryByText(labels.count)).toBeNull();
});

it.each([
  ['partial conflict',{present:true,record_count:1,ownership:'conflict',issues:['incomplete','other owner']}],
  ['complete conflict',{present:true,record_count:8,ownership:'conflict',issues:['other owner']}],
  ['unreadable positive',{present:true,record_count:3,ownership:'unreadable',issues:['incomplete']}],
  ['old unverified zero',{present:true,record_count:0}],
] as const)('keeps raw diagnostics but hides an unreliable count: %s',async(_,diagnostic)=>{
  const labels=await preview('en-US',{diagnostic,writeAllowed:true});
  expect(screen.queryByText(labels.count)).toBeNull();
});

it.each([
  ['verified positive',{present:true,record_count:8,ownership:'verified',issues:[]}],
  ['old positive',{present:true,record_count:8}],
] as const)('keeps the detected count for %s',async(_,diagnostic)=>{
  await preview('en-US',{diagnostic,compatible:true});
  expect(screen.getByText('Legacy records found: 8.')).toBeTruthy();
});
