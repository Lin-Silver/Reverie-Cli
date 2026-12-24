// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import {I18nProvider} from './i18n';

afterEach(cleanup);
const root='C:/synthetic-memory-absence';
const rawRow={id:'synthetic-native',status:'active',version:1,scope:'project',content:'Fixture',tags:[]};
const legacy={records:[{id:'legacy-only'}],diagnostic:{present:true,ownership:'verified',issues:[]}};
const wording={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',absence:'原生记忆库尚不存在。',unknown:'无法确认原生记忆库是否存在。请查看原始记忆快照。',legacy:'当前显示的是旧库快照，不是原生记忆。',empty:'本次未返回原生记忆条目。',correct:'修正',delete:'删除'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',absence:'The native memory store does not exist yet.',unknown:'Could not confirm whether the native memory store exists. See the raw memory snapshot.',legacy:'This is a snapshot of the legacy store, not native memory.',empty:'No native memory records were returned.',correct:'Correct',delete:'Delete'},
} as const;
type Language=keyof typeof wording;
async function mount(language:Language,snapshot:Record<string,unknown>) {
 const w=wording[language];
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
   if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Synthetic read only');
   return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:false,snapshot}};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:w.read}));
 const raw=await screen.findByLabelText(w.raw);
 expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
 return {request,w};
}
const cases=[
 ['linked events', {native_revision:0,native_items:[],linked_events:[{id:'event'}],legacy}],
 ['retained links', {native_revision:0,native_items:[],retained_event_links:[{memory_id:'memory'}],legacy}],
 ['malformed links', {native_revision:0,native_items:[],retained_event_links:null,legacy}],
 ['nonempty', {native_revision:0,native_items:[rawRow],legacy}],
 ['nonzero', {native_revision:5,native_items:[],legacy}],
 ['missing-list', {native_revision:0,legacy}],
 ['invalid-list', {native_revision:0,native_items:{length:0},legacy}],
 ['missing-revision', {native_items:[],legacy}],
] as const;
for(const language of ['zh-CN','en-US'] as const) {
 it.each(cases)('does not claim absence or legacy-only from %s ('+language+')',async(_name,snapshot)=>{
   const {w,request}=await mount(language,snapshot);
   expect(screen.getByText(w.unknown,{exact:true})).toBeTruthy();
   expect(screen.queryByText(w.absence,{exact:true})).toBeNull();
   expect(screen.queryByText(w.legacy,{exact:true})).toBeNull();
   expect(screen.queryByText(w.empty,{exact:true})).toBeNull();
   if('native_items' in snapshot&&Array.isArray(snapshot.native_items)&&snapshot.native_items.length){
     for(const action of [w.correct,w.delete]){
       expect((screen.getByRole('button',{name:action+' '+rawRow.id}) as HTMLButtonElement).disabled).toBe(true);
     }
   }
   expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 });
 it('keeps a confirmed absent/legacy-only store ('+language+')',async()=>{
   const {w,request}=await mount(language,{native_revision:0,native_items:[],legacy});
   expect(screen.getByText(w.absence,{exact:true})).toBeTruthy();
   expect(screen.getByText(w.legacy,{exact:true})).toBeTruthy();
   expect(screen.queryByText(w.unknown,{exact:true})).toBeNull();
   expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 });
}
