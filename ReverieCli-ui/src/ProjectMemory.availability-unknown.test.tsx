// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/fixture-empty';
type P={projectRoot:string;operationId:string};
const reply=(p:P,present:boolean)=>({type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:present,snapshot:{native_revision:0,native_items:[],retained_event_links:[],linked_events:{},legacy:{records:[]},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}});
const read='读取项目记忆',raw='原始记忆快照';

it.each([undefined,null,'false'])('does not mislabel native availability when the reply has %s',async(value)=>{
 const request=vi.fn(async(_a:string,p:P)=>{ const response=reply(p,false);Object.assign(response.memory,{native_available:value});return response });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:read}));
 await screen.findByLabelText(raw);
 expect(screen.getByText('未知')).toBeTruthy();
 expect(screen.queryByText('原生记忆库尚不存在。')).toBeNull();
 expect(screen.queryByText('原生记忆库可用。')).toBeNull();
 expect(screen.queryByText('本次未返回原生记忆条目。')).toBeNull();
 expect(request.mock.calls.map(x=>x[0])).toEqual(['getMemoryManagement']);
});
