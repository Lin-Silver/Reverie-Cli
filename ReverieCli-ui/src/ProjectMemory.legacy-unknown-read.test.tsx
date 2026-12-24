// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/synthetic-legacy-unknown';
const missingOwner='Legacy schema has no database-level owner; 1 record(s) lack workspace_id and ownership has not been proven.';
const multipleSources='Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.';
const captions={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',warning:'检测到旧记忆库，但未能确认其归属或来源。请查看原始诊断。',native:'原生记忆库可用。',absent:'原生记忆库尚不存在。',import:'审阅导入'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',warning:'A legacy memory store was detected, but its ownership or source could not be confirmed. See the raw diagnostics.',native:'Native memory store available.',absent:'The native memory store does not exist yet.',import:'Review import'},
} as const;
async function open(language:UiLanguage,diagnostic:unknown,native:boolean){
 const labels=captions[language],legacy={diagnostic,records:[{id:'synthetic-legacy-restored',content:'synthetic original record'}]};
 const snapshot={native_revision:native?1:0,native_items:native?[{id:'synthetic-native',status:'active',version:1,scope:'project'}]:[],
  linked_events:{},legacy};
 const request=vi.fn(async(action:string,p:{operationId:string;projectRoot:string})=>{
  if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Unexpected synthetic route');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:native,snapshot}};
 });
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:labels.read}));
 const raw=await screen.findByLabelText(labels.raw);
 expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 expect(screen.queryByRole('button',{name:labels.import})).toBeNull();
 return labels;
}
it.each([
 ['zh-CN',false,[missingOwner]],
 ['en-US',true,[multipleSources,missingOwner]],
] as const)('summarizes positively detected unresolved legacy evidence without echoing raw text (%s)',async(language,native,issues)=>{
 const labels=await open(language,{present:true,ownership:'unknown',issues,record_count:1},native);
 const notice=screen.getByText(labels.warning,{exact:true});
 expect(notice.getAttribute('role')).toBe('status');
 expect(notice.textContent).not.toContain(issues[0]);
 expect(screen.queryByText('当前显示的是旧库快照，不是原生记忆。')).toBeNull();
 if(native)expect(screen.getByText(/synthetic-native.*active.*1/,{selector:'article summary'})).toBeTruthy();
 else expect(screen.getByText(labels.absent,{exact:true})).toBeTruthy();
});
it.each([
 {present:false,ownership:'unknown',issues:[missingOwner]},
 {present:true,ownership:'unknown',issues:[]},
 {present:true,ownership:'unknown',issues:[10]},
 {present:true,ownership:'unknown',issues:[missingOwner,null]},
 {present:true,ownership:'verified',issues:[]},
])('does not promote absent, verified or malformed legacy diagnostic evidence: %j',async diagnostic=>{
 const labels=await open('zh-CN',diagnostic,true);
 expect(screen.queryByText(labels.warning,{exact:true})).toBeNull();
});
