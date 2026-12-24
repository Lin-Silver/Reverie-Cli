// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/fixture-legacy', note='当前显示的是旧库快照，不是原生记忆。';
const old={id:'legacy-only-synthetic'};
function open(native:boolean,ownership:unknown,records:unknown,issues:unknown=[]){
 const request=vi.fn(async(action:string,p:Record<string,unknown>)=>({type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:native,snapshot:{native_revision:0,native_items:[],linked_events:{},legacy:{diagnostic:{present:true,ownership,issues},records},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}}));
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));return request;
}
it('distinguishes a verified nonempty legacy-only snapshot and reads it without mutations',async()=>{
 const request=open(false,'verified',[old]);
 const raw=await screen.findByLabelText('原始记忆快照');
 expect(raw.textContent).toContain(old.id);
 expect(screen.getByText(note)).toBeTruthy();
 expect(screen.getByText('原生记忆库尚不存在。')).toBeTruthy();
 expect(screen.queryByText('本次未返回原生记忆条目。')).toBeNull();
 expect(request.mock.calls.map(x=>x[0])).toEqual(['getMemoryManagement']);
});
it.each([[true,'verified',[old],[]],[false,'unknown',[old],[]],[false,'verified',[],[]],[false,'verified',[old],['unresolved']]])('does not infer migration state from other legacy shapes',async(...row)=>{
 const [native,owner,records,issues]=row;
 open(Boolean(native),owner,records,issues);
 await screen.findByLabelText('原始记忆快照');
 expect(screen.queryByText(note)).toBeNull();
});
