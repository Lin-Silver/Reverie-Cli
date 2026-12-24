// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);

function row(id:string,content:string,tags:string[]) {
 return {id,scope:'project',type:'fact',status:'active',version:1,content,tags};
}
async function readDuplicateSnapshot() {
 const snapshot={native_revision:1,native_items:[
   row('synthetic-duplicate','first synthetic value',['first']),
   row('synthetic-duplicate','different synthetic value',['second']),
   row('synthetic-unique','uniquely identifiable synthetic value',['unique']),
 ]};
 const request=vi.fn(async(action:string,payload:{operationId:string;projectRoot:string})=>{
   if(action!=='getMemoryManagement')throw Error('Unexpected synthetic request: '+action);
   return {type:'memory.management',operation_id:payload.operationId,memory:{project_root:payload.projectRoot,native_available:true,snapshot}};
 });
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language="en-US"><ProjectMemory projectRoot="synthetic-project"/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
 const raw=await screen.findByLabelText('Raw memory snapshot');
 return {request,snapshot,raw};
}
it('reports duplicate IDs as unconfirmed while retaining the full raw memory snapshot',async()=>{
 const {request,snapshot,raw}=await readDuplicateSnapshot();
 expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 expect(screen.getByText('The native memory list could not be confirmed.')).toBeTruthy();
});
it('does not offer enabled correction or deletion for an ambiguous ID',async()=>{
 const {request}=await readDuplicateSnapshot();
 const active=(name:RegExp)=>screen.queryAllByRole('button',{name}).filter(button=>!button.hasAttribute('disabled'));
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 expect({correct:active(/^Correct synthetic-duplicate$/i).length,delete:active(/^Delete synthetic-duplicate$/i).length}).toEqual({correct:0,delete:0});
});
it('still offers both controls for the uniquely identifiable record without sending any write',async()=>{
 const {request}=await readDuplicateSnapshot();
 expect(screen.getByRole('button',{name:'Correct synthetic-unique'}).hasAttribute('disabled')).toBe(false);
 expect(screen.getByRole('button',{name:'Delete synthetic-unique'}).hasAttribute('disabled')).toBe(false);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
});

it('treats the empty ID as raw-only and keeps a uniquely identifiable sibling actionable',async()=>{
 const snapshot={native_revision:1,native_items:[
   row('','empty-ID synthetic value',['empty-id']),
   row('synthetic-unique','uniquely identifiable synthetic value',['unique']),
 ]};
 const request=vi.fn(async(action:string,payload:{operationId:string;projectRoot:string})=>{
   if(action!=='getMemoryManagement')throw Error('Unexpected synthetic request: '+action);
   return {type:'memory.management',operation_id:payload.operationId,memory:{project_root:payload.projectRoot,native_available:true,snapshot}};
 });
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language="en-US"><ProjectMemory projectRoot="synthetic-project"/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
 const raw=await screen.findByLabelText('Raw memory snapshot');
 expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
 expect(screen.getByRole('button',{name:'Correct synthetic-unique'}).hasAttribute('disabled')).toBe(false);
 expect(screen.getByRole('button',{name:'Delete synthetic-unique'}).hasAttribute('disabled')).toBe(false);
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 const active=(name:RegExp)=>screen.queryAllByRole('button',{name}).filter(button=>!button.hasAttribute('disabled'));
 expect({
   unconfirmed:!!screen.queryByText('The native memory list could not be confirmed.'),
   blankCorrect:active(/^Correct$/i).length,
   blankDelete:active(/^Delete$/i).length,
 }).toEqual({unconfirmed:true,blankCorrect:0,blankDelete:0});
});
