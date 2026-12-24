// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/synthetic-legacy-management';
const cases={
 'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',corrected:'查看上次纠正 latest',
  unreadable:'旧记忆库存在，但本次未能读取。',conflict:'旧记忆库归属与当前项目冲突。'},
 'en-US':{read:'Read project memory',raw:'Raw memory snapshot',corrected:'View last correction latest',
  unreadable:'The legacy memory store exists but could not be read.',conflict:'Legacy memory ownership conflicts with the current project.'},
} as const;
const senderMarker='SYNTHETIC-PRIVATE-DIAGNOSTIC';
function mount(language:UiLanguage,diagnostic:unknown,native:boolean){
 const labels=cases[language];
 const request=vi.fn(async(_action:string,p:{operationId:string})=>({
   type:'memory.management',operation_id:p.operationId,memory:{
     project_root:root,native_available:native,snapshot:{native_revision:native?3:0,
       native_items:native?[{id:'latest',status:'active',scope:'project',version:3,content:'Synthetic current memory',tags:[]}]:[],
       legacy:{diagnostic,records:[]},
     },
   },
 }));
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:labels.read}));
 return {request,labels};
}

it.each([
 ['zh-CN','unreadable',true],
 ['en-US','conflict',false],
] as const)('summarizes the exact old-store read issue without overriding native state (%s, %s)',async(language,ownership,native)=>{
 const diagnostic={present:true,ownership,record_count:0,issues:[senderMarker]};
 const {request,labels}=mount(language,diagnostic,native);
 const raw=await screen.findByLabelText(labels.raw);
 expect(JSON.parse(raw.textContent??'').legacy.diagnostic).toEqual(diagnostic);
 expect(screen.getByText(labels[ownership]).textContent).not.toContain(senderMarker);
 expect(screen.queryByRole('button',{name:labels.corrected})!==null).toBe(native);
 expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement']);
});

it.each([{present:false,ownership:'unreadable'},{present:true,ownership:'unknown'},{ownership:'conflict'},{present:true,ownership:'verified'}])(
 'does not infer a problem from an unconfirmed or different legacy receipt: %j',async(diagnostic)=>{
   const {labels}=mount('zh-CN',diagnostic,true);
   await screen.findByLabelText(labels.raw);
   expect(screen.queryByText(labels.unreadable)).toBeNull();
   expect(screen.queryByText(labels.conflict)).toBeNull();
 },
);