// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);

const absent={present:false,ownership:'absent',record_count:0,issues:[],revision:null,schema_version:null,source_digest:''};
const labels={
  'zh-CN':{preview:'预览旧库导入',plan:'旧库导入计划',absent:'未检测到旧记忆库来源。',review:'审阅导入'},
  'en-US':{preview:'Preview legacy import',plan:'Legacy import plan',absent:'No legacy memory source was detected.',review:'Review import'}
} as const;
async function open(language:UiLanguage,diagnostic:Record<string,unknown>,writeAllowed:boolean|null,canImport=false) {
 const root='C:/fixture-p17-absence',ui=labels[language];
 const plan={can_import:canImport,would_import:0,would_preserve_history:0,destination_conflicts:[],automatic_import:false,diagnostic};
 const request=vi.fn(async (_:string,p:{operationId:string})=>({type:'memory.import-plan',operation_id:p.operationId,memory:{project_root:root,write_allowed:writeAllowed,plan}}));
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:ui.preview}));
 expect(JSON.parse((await screen.findByLabelText(ui.plan)).textContent!)).toEqual(plan);
 expect(screen.queryByRole('button',{name:ui.review})).toBeNull();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
 return ui.absent;
}
it.each([['en-US',true],['en-US',false],['zh-CN',false],['zh-CN',null]] as const)('describes an explicitly absent source without suggesting it can be previewed (%s, write allowed: %s)',async(language,allowed)=>{
 const copy=await open(language,absent,allowed);
 expect(screen.getByText(copy)).toBeTruthy();
 expect(screen.queryByRole('status')).toBeNull();
});
it.each([
 ['verified empty',{present:true,ownership:'verified',record_count:0,issues:[]}],
 ['older unconfirmed',{present:false,record_count:0,issues:[]}],
 ['unreadable',{present:true,ownership:'unreadable',record_count:0,issues:['invalid legacy format']}]
])('does not infer absence from %s',async(_name,diagnostic)=>{
 const copy=await open('en-US',diagnostic,true);
 expect(screen.queryByText(copy)).toBeNull();
});

it('keeps read-only guidance for a present and compatible source',async()=>{
  const copy=await open('en-US',{...absent,present:true,ownership:'verified',schema_version:2,revision:9,source_digest:'a'.repeat(64)},false,true);
  expect(screen.queryByText(copy)).toBeNull();
  expect(screen.getByRole('status').textContent).toContain('project permissions do not allow import');
});

it('does not apply verified-absence handling to an unconfirmed reply',async()=>{
  const copy=await open('en-US',{present:false,record_count:0,issues:[]},false);
  expect(screen.queryByText(copy)).toBeNull();
  expect(screen.getByRole('status').textContent).toContain('project permissions do not allow import');
});