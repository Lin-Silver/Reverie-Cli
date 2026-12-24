// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import {I18nProvider} from './i18n';

afterEach(cleanup);
const root='synthetic-memory-readonly-actions';
async function read(nativeAvailable:unknown,nativeRevision:unknown){
 const row={id:'fixture-active',scope:'project',status:'active',version:1,content:'Synthetic text',tags:[]};
 const snapshot={native_revision:nativeRevision,native_items:[row]};
 const request=vi.fn(async(action:string,payload:{projectRoot:string;operationId:string})=>{
   if(action!=='getMemoryManagement')throw Error('Fixture forbids all mutation/preview requests');
   return {type:'memory.management',operation_id:payload.operationId,memory:{
     project_root:payload.projectRoot,native_available:nativeAvailable,snapshot,
   }};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language="en-US"><ProjectMemory projectRoot={root}/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
 const raw=await screen.findByLabelText('Raw memory snapshot');
 expect(JSON.parse(raw.textContent??'')).toEqual(snapshot);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 const buttons=['Correct','Delete'].map(action=>screen.getByRole('button',{name:action+' fixture-active'}) as HTMLButtonElement);
 return {buttons,request};
}

it.each(['false','true',1,{},[]])('a truthy malformed availability cannot enable review actions: %j',async(value)=>{
 const {buttons}=await read(value,1);
 expect(screen.getByText('Unknown',{exact:true})).toBeTruthy();
 expect(buttons.map(button=>button.disabled)).toEqual([true,true]);
});

it.each([[false,1],[null,1],[true,'1'],[true,-1],[true,1.5]])('unavailable or unconfirmed revision stays read-only: %j / %j',async(nativeAvailable,revision)=>{
 const {buttons}=await read(nativeAvailable,revision);
 expect(buttons.map(button=>button.disabled)).toEqual([true,true]);
});
it('allows existing review controls only with a confirmed available native row and integer revision',async()=>{
 const {buttons}=await read(true,0);
 expect(buttons.map(button=>button.disabled)).toEqual([false,false]);
});