// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);

const root='C:/synthetic-memory-observations';
const updated='2026-01-03T00:00:00.123456789Z';
const accessed='2026-01-04T09:02:03.654321+05:30';
const labels={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',updated:'已更新',count:(n:number)=>'已记录访问次数：'+n,last:'上次记录访问',unknownCount:'已记录访问次数：未确认。',unknownLast:'上次记录访问时间未确认。',emptyLast:'尚未记录上次访问时间。',absent:'本次未返回访问记录信息。',conflict:'已记录访问次数与上次访问时间不一致，请查看原始记录。'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',updated:'Updated',count:(n:number)=>'Recorded accesses: '+n,last:'Last recorded access',unknownCount:'Recorded accesses: unconfirmed.',unknownLast:'Last recorded access time could not be confirmed.',emptyLast:'No last access time was recorded.',absent:'No access observations were returned.',conflict:'The recorded access count and last access time disagree. See the raw record.'}
} as const;
async function open(language:UiLanguage,fields:Record<string,unknown>) {
 const item={id:'synthetic-row',scope:'project',status:'active',version:1,...fields};
 const snapshot={native_revision:1,native_items:[item],native_payloads_returned_as_stored:true,native_model_projection_applied:false};
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Only a synthetic management read is permitted');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:true,snapshot}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const w=labels[language];
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:w.read}));
 const raw=await screen.findByLabelText(w.raw);
 expect(JSON.parse(raw.textContent!)).toEqual(JSON.parse(JSON.stringify(snapshot)));
 const summary=screen.getByText('synthetic-row · active · 1',{selector:'article summary'});
 fireEvent.click(summary);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 return {w,detail:within(summary.closest('details')!),request};
}
for(const language of ['zh-CN','en-US'] as const) {
 it(language+' presents actual update and recorded access observations exactly without another request',async()=>{
  const {w,detail,request}=await open(language,{updated_at:updated,last_accessed_at:accessed,access_count:7});
  const update=detail.getByText(w.updated).closest('p')!.querySelector('time');
  const access=detail.getByText(w.last).closest('p')!.querySelector('time');
  expect(update?.dateTime).toBe(updated);expect(update?.textContent).toBe(updated);
  expect(access?.dateTime).toBe(accessed);expect(access?.textContent).toBe(accessed);
  expect(detail.getByText(w.count(7))).toBeTruthy();
  expect(detail.queryByText(w.unknownCount)).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
 });
 it(language+' distinguishes actual recorded zero and no stored time from unknown fields',async()=>{
  const {w,detail}=await open(language,{access_count:0,last_accessed_at:''});
  expect(detail.getByText(w.count(0))).toBeTruthy();
  expect(detail.getByText(w.emptyLast)).toBeTruthy();
  expect(detail.queryByText(w.unknownLast)).toBeNull();
  expect(detail.queryByText(w.updated)).toBeNull();
 });
}
it.each([undefined,'7',-1,2.5,Number.MAX_SAFE_INTEGER+1])('does not fabricate a recorded count for %s',async count=>{
 const {w,detail}=await open('en-US',{access_count:count,last_accessed_at:accessed,updated_at:'2026-02-30T00:00:00Z'});
 expect(detail.getByText(w.unknownCount)).toBeTruthy();
 expect(detail.getByText(w.last).closest('p')!.querySelector('time')?.dateTime).toBe(accessed);
 expect(detail.queryByText(w.count(0))).toBeNull();
 expect(detail.queryByText(w.updated)).toBeNull();
});
it.each(['','broken','2026-02-30T00:00:00Z',undefined])('does not call a positive recorded count never accessed if the timestamp is unconfirmed: %s',async stamp=>{
 const {w,detail}=await open('en-US',{access_count:3,last_accessed_at:stamp});
 expect(detail.getByText(w.count(3))).toBeTruthy();
 expect(detail.getByText(w.unknownLast)).toBeTruthy();
 expect(detail.queryByText(w.emptyLast)).toBeNull();
 expect(detail.queryByText(w.last)).toBeNull();
});
it('retains inconsistent zero+last timestamp only as raw evidence with a clear explanation',async()=>{
 const {w,detail}=await open('en-US',{access_count:0,last_accessed_at:accessed});
 expect(detail.getByText(w.conflict)).toBeTruthy();
 expect(detail.queryByText(w.count(0))).toBeNull();
 expect(detail.queryByText(w.last)).toBeNull();
});
it('does not turn missing old access observations into a recorded zero',async()=>{
 const {w,detail}=await open('en-US',{});
 expect(detail.getByText(w.absent)).toBeTruthy();
 expect(detail.queryByText(w.count(0))).toBeNull();
});
