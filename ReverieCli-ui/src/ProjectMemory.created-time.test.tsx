// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/fixture-timestamps';
const precise='2026-01-02T03:04:05.123456Z';
const shifted='2026-01-02T08:34:05.123456+05:30';
function mount(created_at:unknown){
 const item={id:'fixture',scope:'project',status:'active',version:1,created_at,updated_at:'2026-01-03T00:00:00.000000Z'};
 const request=vi.fn(async(_action:string,p:Record<string,unknown>)=>({type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:true,snapshot:{native_revision:1,native_items:[item],linked_events:{},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}}));
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));return request;
}
it.each([precise,shifted])('shows an explicit exact date before the raw record: %s',async(created)=>{
 const request=mount(created);
 const row=(await screen.findByText(/fixture · active · 1/)).closest('article')!;
 const summary=row.querySelector('summary')!;fireEvent.click(summary);
 const detail=row.querySelector('details')!;
 const time=within(detail).getByText('已创建').closest('p')!.querySelector('time');
 expect(time?.dateTime).toBe(created);expect(time?.textContent).toBe(created);
 expect(within(detail).getByText('已创建')).toBeTruthy();
 expect(time?.closest('pre')).toBeNull();
 expect(request.mock.calls.map(r=>r[0])).toEqual(['getMemoryManagement']);
});
it.each([undefined,'','broken','2026-02-30T00:00:00Z'])('does not display a fabricated creation time for %s',async(value)=>{
 mount(value);const row=(await screen.findByText(/fixture · active · 1/)).closest('article')!;
 expect(within(row).queryByText('已创建')).toBeNull();
 expect(within(row).getByText('已更新').closest('p')!.querySelector('time')?.dateTime).toBe('2026-01-03T00:00:00.000000Z');
});
