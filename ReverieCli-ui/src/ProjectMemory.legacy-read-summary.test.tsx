// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/synthetic-legacy-read-summary';
const labels={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',absent:'未检测到旧记忆库来源。',empty:'已确认旧记忆库存在，本次未返回记录。',present:'已确认旧记忆库存在，本次返回 2 条旧库记录。',native:'原生记忆库可用。',nativeAbsent:'原生记忆库尚不存在。'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',absent:'No legacy memory source was detected.',empty:'A legacy memory store was confirmed, but no records were returned.',present:'A legacy memory store was confirmed; 2 legacy records were returned.',native:'The native memory store is available.',nativeAbsent:'The native memory store does not exist yet.'}
} as const;
const verified={present:true,ownership:'verified',record_count:2,issues:[],source_digest:'a'.repeat(64)};
const absent={present:false,ownership:'absent',record_count:0,issues:[],source_digest:''};
const records=[{id:'legacy-1',status:'active',version:1},{id:'legacy-2',status:'deleted',version:2}];
async function open(language:UiLanguage,native:boolean,diagnostic:unknown,rows:unknown) {
 const snapshot={native_revision:native?2:0,native_items:native?[{id:'native-1',scope:'project',status:'active',version:1}]:[],legacy:{diagnostic,records:rows}};
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Only synthetic read is permitted');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:native,snapshot}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:labels[language].read}));
 expect(JSON.parse((await screen.findByLabelText(labels[language].raw)).textContent!)).toEqual(JSON.parse(JSON.stringify(snapshot)));
 expect(screen.getByText(native?labels[language].native:labels[language].nativeAbsent)).toBeTruthy();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
}
for(const language of ['zh-CN','en-US'] as const) {
 for(const native of [true,false]) {
  it(language+' distinguishes missing legacy with native='+native,async()=>{
   await open(language,native,absent,[]);
   expect(screen.getByText(labels[language].absent).compareDocumentPosition(screen.getByLabelText(labels[language].raw))&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
   expect(screen.queryByText(labels[language].empty)).toBeNull();
  });
  it(language+' distinguishes verified empty legacy with native='+native,async()=>{
   await open(language,native,{...verified,record_count:0},[]);
   expect(screen.getByText(labels[language].empty).compareDocumentPosition(screen.getByLabelText(labels[language].raw))&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
   expect(screen.queryByText(labels[language].absent)).toBeNull();
  });
  it(language+' reports verified returned legacy count separately from native with native='+native,async()=>{
   await open(language,native,verified,records);
   expect(screen.getByText(labels[language].present).compareDocumentPosition(screen.getByLabelText(labels[language].raw))&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
   expect(screen.queryByText(labels[language].empty)).toBeNull();
  });
 }
}
it.each([
 [absent,records], [{...absent,record_count:1},[]],
 [{...verified,record_count:0},records], [verified,[]],
 [verified,[records[0],records[0]]],
 [verified,[records[0],null]],
 [{...verified,ownership:'unknown'},records],
 [{...verified,issues:['Unresolved source']},records],
 [{...verified,record_count:undefined},records],
 [{...verified,record_count:'2'},records],
 [verified,{length:2}],
])('does not promote ambiguous or contradictory legacy evidence: %j',async(diagnostic,rows)=>{
 await open('en-US',true,diagnostic,rows);
 const ui=labels['en-US'];
 expect(screen.queryByText(ui.absent)).toBeNull();
 expect(screen.queryByText(ui.empty)).toBeNull();
 expect(screen.queryByText(ui.present)).toBeNull();
});
