// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);

const root='C:/synthetic-destination-conflict';
const diagnostic={
 present:true,ownership:'verified',schema_version:2,revision:5,
 database_path:root+'/memory/memory.sqlite3',json_path:root+'/memory/memory_items.json',
 source_digest:'a'.repeat(64),record_count:1,issues:[],
 owner_evidence:[{source:'project_metadata.json',workspace_id:'a123456789abcdef',project_path:root}]
};
const labels={
 'zh-CN':{preview:'预览旧库导入',raw:'旧库导入计划',review:'审阅导入',specific:'目标库报告记忆 ID 冲突（可能为现有记录或删除标记）。本次未导入。请查看诊断。',generic:'检测到旧库，但当前不能导入。请查看诊断。'},
 'en-US':{preview:'Preview legacy import',raw:'Legacy import plan',review:'Review import',specific:'The destination reports a conflicting memory ID (an existing record or a deletion marker). Nothing was imported. See diagnostics.',generic:'Legacy memory was found, but import is currently unavailable. See diagnostics.'}
} as const;
type Scenario={native?:unknown;fields?:Record<string,unknown>;planFields?:Record<string,unknown>};
async function open(language:UiLanguage,scenario:Scenario={}) {
 const plan={can_import:false,automatic_import:false,would_import:1,would_preserve_history:0,
  destination_conflicts:['mem_synthetic'],diagnostic:{...diagnostic,...scenario.fields},...scenario.planFields};
 const native=Object.hasOwn(scenario,'native')?scenario.native:true;
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='previewLegacyMemoryImport'||p.projectRoot!==root)throw Error('Only synthetic preview permitted');
  return {type:'memory.import-plan',operation_id:p.operationId,memory:{project_root:root,native_available:native,plan,write_allowed:true}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const label=labels[language];
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:label.preview}));
 expect(JSON.parse((await screen.findByLabelText(label.raw)).textContent!)).toEqual(JSON.parse(JSON.stringify(plan)));
 expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport']);
 expect(screen.queryByRole('button',{name:label.review})).toBeNull();
 expect(screen.queryByRole('dialog')).toBeNull();
 return screen.getByRole('status').textContent;
}
for(const language of ['zh-CN','en-US'] as const) {
 it(language+' reports an SQLite conflicting ID without asserting that the memory body still exists',async()=>{
  expect(await open(language)).toBe(labels[language].specific);
 });
 it(language+' reports the same semantics for verified JSON conflicts',async()=>{
  expect(await open(language,{fields:{schema_version:null,revision:null}})).toBe(labels[language].specific);
 });
}
it.each([
 {native:false},
 {native:undefined},
 {native:'true'},
 {fields:{record_count:0}},
 {fields:{record_count:undefined}},
 {fields:{record_count:'1'}},
 {fields:{record_count:2}},
 {fields:{source_digest:''}},
 {planFields:{would_import:2}},
 {planFields:{destination_conflicts:['mem_x','mem_y']}},
] satisfies Scenario[])('keeps an inconsistent SQLite conflict generic and preserves raw plan: %j',async scenario=>{
 expect(await open('en-US',scenario)).toBe(labels['en-US'].generic);
});
