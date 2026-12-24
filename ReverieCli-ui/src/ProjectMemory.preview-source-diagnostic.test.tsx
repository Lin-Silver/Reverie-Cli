// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);

const projectRoot='C:/synthetic-memory-preview';
const duplicate='Legacy JSON contains duplicate ids; import is blocked.';
const ambiguous='Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.';
const wording={
  'zh-CN':{preview:'预览旧库导入',plan:'旧库导入计划',review:'审阅导入',problem:'检测到旧库，但当前不能导入。请查看诊断。',readOnly:'当前项目可预览旧库，但不允许写入。'},
  'en-US':{preview:'Preview legacy import',plan:'Legacy import plan',review:'Review import',problem:'Legacy memory was found, but import is currently unavailable. See diagnostics.',readOnly:'Project permissions also prevent writes.'},
} as const;

async function preview(language:UiLanguage,{canImport,present,issue,writeAllowed}:{canImport:boolean;present:boolean;issue?:string;writeAllowed?:boolean}){
  const labels=wording[language];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='previewLegacyMemoryImport')throw Error('Unexpected action '+action);
    const writePolicy=writeAllowed===undefined?{}:{write_allowed:writeAllowed,...(!writeAllowed?{write_denial:'permission_or_settings'}:{})};
    return {type:'memory.import-plan',operation_id:payload.operationId,memory:{
      project_root:projectRoot,...writePolicy,plan:{can_import:canImport,would_import:0,would_preserve_history:0,
      destination_conflicts:[],automatic_import:false,diagnostic:{present,ownership:issue?'unknown':'verified',source_digest:'d'.repeat(64),issues:issue?[issue]:[]}}
    }};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:labels.preview}));
  const plan=await screen.findByLabelText(labels.plan);
  if(issue)expect(plan.textContent).toContain(issue);
  expect(screen.queryByRole('button',{name:labels.review})).toBeNull();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
  return {labels,notices:screen.queryAllByRole('status').map(status=>status.textContent??'')};
}

it.each([
  {language:'zh-CN',issue:duplicate},
  {language:'en-US',issue:ambiguous},
] as const)('shows a localized source blocker without copying diagnostics into the live status ($language)',async ({language,issue})=>{
  const {labels,notices}=await preview(language,{canImport:false,present:true,issue,writeAllowed:true});
  expect(notices).toEqual([labels.problem]);
});

it('gives one truthful status for a blocked source in a read-only project',async ()=>{
  const {labels,notices}=await preview('en-US',{canImport:false,present:true,issue:ambiguous,writeAllowed:false});
  expect(notices).toEqual([`${labels.problem} ${labels.readOnly}`]);
});

it('keeps a compatible read-only plan distinct from a source problem',async ()=>{
  const {labels,notices}=await preview('zh-CN',{canImport:true,present:true,writeAllowed:false});
  expect(notices).toEqual([labels.readOnly]);
});

it('does not call an absent source a damaged legacy store',async ()=>{
  const {notices}=await preview('zh-CN',{canImport:false,present:false,writeAllowed:true});
  expect(notices).toEqual([]);
});

it('does not promise an available confirmation step on an incompatible older-kernel plan',async ()=>{
  const {labels,notices}=await preview('zh-CN',{canImport:false,present:true,issue:duplicate});
  expect(notices).toEqual([labels.problem]);
});
