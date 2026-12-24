// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/synthetic-invalid-preview-plan';
const labels={
  'zh-CN':{preview:'预览旧库导入',plan:'旧库导入计划',error:'旧库导入预览格式不正确，请重新预览。',review:'审阅导入'},
  'en-US':{preview:'Preview legacy import',plan:'Legacy import plan',error:'The legacy import preview has an invalid format. Preview it again.',review:'Review import'},
} as const;
const actualPlan={can_import:false,would_import:0,would_preserve_history:0,diagnostic:{
  present:false,ownership:'absent',record_count:0,issues:[],
}};
it.each([
  ['en-US','missing',undefined],
  ['zh-CN','null',null],
  ['en-US','array',[]],
  ['zh-CN','populated array',[{can_import:false}]],
  ['en-US','text','synthetic plan'],
  ['zh-CN','boolean',true],
] as const)('reports malformed read-only preview %s/%s and allows an explicit retry',async(language:UiLanguage,_shape,invalid)=>{
  const caption=labels[language];
  let plan:unknown=invalid;
  const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
    if(action!=='previewLegacyMemoryImport'||p.projectRoot!==root)throw Error('Unexpected synthetic request');
    return {type:'memory.import-plan',operation_id:p.operationId,memory:{
      project_root:root,native_available:false,write_allowed:false,...(plan===undefined?{}:{plan})
    }};
  });
  window.reverie={request} as unknown as Window['reverie'];
  render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
  const preview=screen.getByRole<HTMLButtonElement>('button',{name:caption.preview});
  fireEvent.click(preview);
  await waitFor(()=>expect(preview.disabled).toBe(false));
  expect(screen.queryByRole('alert')?.textContent).toBe(caption.error);
  expect(screen.queryByLabelText(caption.plan)).toBeNull();
  expect(screen.queryByRole('button',{name:caption.review})).toBeNull();
  expect(screen.queryByRole('dialog')).toBeNull();
  plan=actualPlan;
  fireEvent.click(preview);
  const raw=await screen.findByLabelText(caption.plan);
  expect(JSON.parse(raw.textContent!)).toEqual(actualPlan);
  expect(screen.queryByRole('alert')).toBeNull();
  expect(screen.queryByRole('button',{name:caption.review})).toBeNull();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport','previewLegacyMemoryImport']);
});
