// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);

const root='C:/synthetic-dual-source';
const issue='Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.';
const labels={
 'zh-CN':{read:'读取项目记忆',preview:'预览旧库导入',raw:'原始记忆快照',plan:'旧库导入计划',review:'审阅导入',note:'内核报告旧版 SQLite 与 JSON 同时存在，尚未确定导入来源。本次返回的记录与数量不代表两个旧库已比较或合并。'},
 'en-US':{read:'Read project memory',preview:'Preview legacy import',raw:'Raw memory snapshot',plan:'Legacy import plan',review:'Review import',note:'The core reports that both legacy SQLite and JSON exist, but no import source has been selected. The returned records and count do not show that the two stores were compared or merged.'}
} as const;
const valid={
 present:true,
 database_path:root+'/memory/memory.sqlite3',
 json_path:root+'/memory/memory_items.json',
 ownership:'unknown',
 schema_version:2,revision:3,record_count:1,
 owner_evidence:[],source_digest:'a'.repeat(64),
 issues:[issue]
};
type Mode='read'|'preview';
async function open(language:UiLanguage,mode:Mode,diagnostic:Record<string,unknown>,canImport=false) {
 const snapshot={native_revision:0,native_items:[],legacy:{diagnostic,records:[{id:'synthetic-legacy-one',status:'active',version:1}]}};
 const plan={diagnostic,can_import:canImport,would_import:1,would_preserve_history:0,destination_conflicts:[],automatic_import:false};
 const action=mode==='read'?'getMemoryManagement':'previewLegacyMemoryImport';
 const request=vi.fn(async(actual:string,p:{projectRoot:string;operationId:string})=>{
  if(actual!==action||p.projectRoot!==root)throw Error('Unexpected request');
  return {type:mode==='read'?'memory.management':'memory.import-plan',operation_id:p.operationId,memory:{
    project_root:root,native_available:false,...(mode==='read'?{snapshot}:{plan,write_allowed:false})
  }};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:labels[language][mode]}));
 const raw=await screen.findByLabelText(mode==='read'?labels[language].raw:labels[language].plan);
 expect(JSON.parse(raw.textContent!)).toEqual(mode==='read'?snapshot:plan);
 expect(request.mock.calls.map(([actual])=>actual)).toEqual([action]);
 expect(screen.queryByRole('button',{name:labels[language].review})).toBeNull();
 expect(screen.queryByRole('dialog')).toBeNull();
}
for(const language of ['zh-CN','en-US'] as const) {
 for(const mode of ['read','preview'] as const) {
  it(language+' '+mode+' explains the actual native dual-source blocker without replacing raw/live diagnostics',async()=>{
   await open(language,mode,valid);
   const note=screen.getByText(labels[language].note,{exact:true});
   expect(note.getAttribute('role')).toBeNull();
   const notice=screen.getByRole('status');
   expect(notice.textContent).not.toContain(issue);
   expect(notice.textContent).not.toContain(labels[language].note);
  });
 }
}
it.each(['unreadable','conflict'])('keeps the double-source detail even when the source independently is %s',async ownership=>{
 await open('en-US','read',{...valid,ownership,issues:[issue,'Synthetic independent source problem.']});
 expect(screen.getByText(labels['en-US'].note)).toBeTruthy();
 expect(screen.getByRole('status').textContent).toMatch(ownership==='unreadable'?/could not be read/:/ownership conflicts/);
});
it.each([
 {...valid,present:false},
 {...valid,ownership:'verified'},
 {...valid,json_path:''},
 {...valid,issues:[issue+' extra']},
 {...valid,issues:[issue,null]},
 {...valid,issues:['Independent read problem.']},
])('does not infer co-existing sources from incomplete/contradictory evidence: %j',async diagnostic=>{
 await open('en-US','read',diagnostic);
 expect(screen.queryByText(labels['en-US'].note)).toBeNull();
});
it('does not infer a blocked source if the plan reports can_import true',async()=>{
 await open('en-US','preview',valid,true);
 expect(screen.queryByText(labels['en-US'].note)).toBeNull();
});
