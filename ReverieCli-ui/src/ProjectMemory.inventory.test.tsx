// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
async function check(snapshot:Record<string,unknown>) {
 const request=vi.fn(async(_action,_payload)=>({type:'memory.management',operation_id:_payload.operationId,memory:{project_root:_payload.projectRoot,native_available:true,snapshot}}));
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language="en-US"><ProjectMemory projectRoot="synthetic-project"/></I18nProvider>);
 fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
 await screen.findByLabelText('Raw memory snapshot');
 expect(request).toHaveBeenCalledTimes(1);
}
it.each([
 ['unproven revision', {native_items:[],native_revision:'0'}],
 ['missing inventory', {native_revision:1}],
 ['invalid record', {native_items:[null],native_revision:1}]
])('reports %s as unconfirmed rather than an empty native inventory',async(_label,snapshot)=>{
 await check(snapshot);
 expect(screen.getByText('The native memory list could not be confirmed.')).toBeTruthy();
 expect(screen.queryByText(/no native memor/i)).toBeNull();
});
it('still recognizes a confirmed revision-zero empty inventory',async()=>{
 await check({native_items:[],native_revision:0});
 expect(screen.queryByText('The native memory list could not be confirmed.')).toBeNull();
 expect(screen.getByText(/no native memor/i)).toBeTruthy();
});
it('retains a decodable record and original evidence when another row is malformed',async()=>{
 const mixed={native_items:[{id:'synthetic-active',status:'active',version:1,content:'synthetic text',tags:[]},null],native_revision:1};
 await check(mixed);
 expect(screen.getByText('The native memory list could not be confirmed.')).toBeTruthy();
 expect(screen.getByText(/synthetic-active.*active.*1/,{selector:"article summary"})).toBeTruthy();
 expect(screen.getByRole('button',{name:'Correct synthetic-active'})).toBeTruthy();
 expect(JSON.parse(screen.getByLabelText('Raw memory snapshot').textContent!)).toEqual(mixed);
});

