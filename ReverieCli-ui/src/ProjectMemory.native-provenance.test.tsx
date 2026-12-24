// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/synthetic-memory-provenance';
const wording={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',stored:'原生记录按存储形式返回，未应用模型投影；已存储的脱敏内容不会被还原。',unknown:'无法确认本次原生记录是否按存储形式返回且未应用模型投影。请查看原始快照。',timing:'原生版本号只对应原生记忆库；旧库检查独立进行，不属于同一次读取事务。'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',stored:'Native records are returned as stored, without model projection. Redactions already present in storage are not undone.',unknown:'Could not confirm that native records were returned as stored without model projection. See the raw snapshot.',timing:'The native revision applies only to the native memory store. Legacy-source checks are separate from the native read transaction.'}
} as const;
const exact={native_payloads_returned_as_stored:true,native_model_projection_applied:false};
async function open(language:UiLanguage,available:unknown,revision:unknown,flags:Record<string,unknown>,legacy:unknown={diagnostic:{present:true,ownership:'verified',record_count:0,issues:[]},records:[]}) {
 const snapshot={native_revision:revision,native_items:available===true?[{id:'native-1',scope:'project',status:'active',version:1}]:[],legacy,...flags};
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Only synthetic read is permitted');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:available,snapshot}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:wording[language].read}));
 const raw=await screen.findByLabelText(wording[language].raw);
 expect(JSON.parse(raw.textContent!)).toEqual(JSON.parse(JSON.stringify(snapshot)));
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 return raw;
}
for(const language of ['zh-CN','en-US'] as const) {
 it(language+' explains exact native stored/no-projection flags and non-atomic legacy evidence before raw JSON',async()=>{
  const raw=await open(language,true,9,exact);
  for(const key of ['stored','timing'] as const)expect(screen.getByText(wording[language][key]).compareDocumentPosition(raw)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(screen.queryByText(wording[language].unknown)).toBeNull();
 });
 it(language+' distinguishes unknown provenance instead of promising unprojected data',async()=>{
  await open(language,true,9,{native_payloads_returned_as_stored:true});
  expect(screen.getByText(wording[language].unknown)).toBeTruthy();
  expect(screen.queryByText(wording[language].stored)).toBeNull();
  expect(screen.getByText(wording[language].timing)).toBeTruthy();
 });
}
it.each([
 {},
 {native_payloads_returned_as_stored:'true',native_model_projection_applied:false},
 {native_payloads_returned_as_stored:true,native_model_projection_applied:true},
 {native_payloads_returned_as_stored:false,native_model_projection_applied:false},
 {native_payloads_returned_as_stored:true,native_model_projection_applied:null}
])('does not claim unprojected stored data from incomplete or contradictory flags: %j',async flags=>{
 await open('en-US',true,1,flags);
 expect(screen.getByText(wording['en-US'].unknown)).toBeTruthy();
 expect(screen.queryByText(wording['en-US'].stored)).toBeNull();
});
it.each([false,undefined,'true'])('does not label a missing or unconfirmed native store with provenance or revision semantics: %j',async available=>{
 await open('en-US',available,0,exact);
 const w=wording['en-US'];
 expect(screen.queryByText(w.stored)).toBeNull();
 expect(screen.queryByText(w.unknown)).toBeNull();
 expect(screen.queryByText(w.timing)).toBeNull();
});
it('does not imply a verified native revision from a malformed revision',async()=>{
 await open('en-US',true,'9',exact);
 expect(screen.queryByText(wording['en-US'].timing)).toBeNull();
});
it('does not assert a returned legacy inspection when the legacy section is missing',async()=>{
 await open('en-US',true,9,exact,null);
 expect(screen.queryByText(wording['en-US'].timing)).toBeNull();
});
