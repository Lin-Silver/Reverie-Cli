// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='synthetic-native-revision-summary';
const rows=[
 ['absent store placeholder',false,0,'—'],
 ['unknown availability',undefined,7,'—'],
 ['non-boolean availability','true',7,'—'],
 ['invalid string revision',true,'7','—'],
 ['invalid negative revision',true,-1,'—'],
 ['invalid fractional revision',true,3.5,'—'],
 ['unsafe integer revision',true,Number.MAX_SAFE_INTEGER+1,'—'],
 ['missing old revision field',true,undefined,'—'],
 ['actual zero',true,0,'0'],
 ['actual positive revision',true,7,'7'],
] as const;
it.each(rows)('summarizes only an authoritative native revision: %s',async(_name,available,nativeRevision,expected)=>{
 const snapshot={native_items:[],...(nativeRevision===undefined?{}:{native_revision:nativeRevision})};
 const request=vi.fn(async(action:string,payload:{operationId:string})=>{
  if(action!=='getMemoryManagement')throw Error('Synthetic fixture permits only a management read');
  return {type:'memory.management',operation_id:payload.operationId,memory:{
   project_root:root,...(available===undefined?{}:{native_available:available}),snapshot,
  }};
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<I18nProvider language="en-US"><ProjectMemory projectRoot={root}/></I18nProvider>);
 expect(screen.queryByText(/^Native revision/)).toBeNull();
 expect(request).not.toHaveBeenCalled();
 fireEvent.click(screen.getByRole('button',{name:'Read project memory'}));
 const raw=await screen.findByLabelText('Raw memory snapshot');
 expect(screen.getByText('Native revision：'+expected,{exact:true})).toBeTruthy();
 expect(JSON.parse(raw.textContent??'')).toEqual(snapshot);
 expect(request.mock.calls).toEqual([['getMemoryManagement',{projectRoot:root,operationId:expect.any(String)}]]);
});