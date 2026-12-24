// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);
const root='C:/fixture-empty';
type P={projectRoot:string;operationId:string};
const reply=(p:P,present:boolean)=>({type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:present,snapshot:{native_revision:0,native_items:[],retained_event_links:[],linked_events:{},legacy:{records:[]},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}});
const read='读取项目记忆',raw='原始记忆快照';
it('has no independent filter control; before reading and during a pending read do not display a loaded snapshot',async()=>{
 let resolve:(x:unknown)=>void=()=>{};let pending:P|undefined;
 const request=vi.fn((_a:string,p:P)=>new Promise(r=>{pending=p;resolve=r}));
 window.reverie={request} as unknown as typeof window.reverie;
 const ui=render(<ProjectMemory projectRoot={root}/>);
 expect(screen.queryByLabelText(raw)).toBeNull();expect(ui.container.querySelector('[role="searchbox"], input, select')).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:read}));
 expect(screen.getByRole('status').textContent).toMatch(/读取/);expect(screen.queryByLabelText(raw)).toBeNull();
 await act(async()=>resolve(reply(pending!,true)));
 expect(await screen.findByText('原生记忆库可用。')).toBeTruthy();
 expect(JSON.parse(screen.getByLabelText(raw).textContent!).native_items).toEqual([]);
 expect(ui.container.querySelectorAll('article')).toHaveLength(0);
 expect(screen.getByText('本次未返回原生记忆条目。')).toBeTruthy();
 expect(request.mock.calls.map(x=>x[0])).toEqual(['getMemoryManagement']);
});
it('labels an unavailable store clearly, not as a filtered search with no results',async()=>{
 const request=vi.fn(async(_a:string,p:P)=>reply(p,false));window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:read}));
 expect(await screen.findByText('原生记忆库尚不存在。')).toBeTruthy();
 expect(screen.queryByText('原生记忆库可用。')).toBeNull();expect(screen.queryByRole('searchbox')).toBeNull();
 expect(request.mock.calls.map(x=>x[0])).toEqual(['getMemoryManagement']);
});


it.each(['missing','malformed','nonempty','legacy-without-native'])('does not label %s as an empty native store',async(state)=>{
 const request=vi.fn(async(_a:string,p:P)=>{
  const response=reply(p,state!=='legacy-without-native');
  const snapshot:Record<string,unknown>=response.memory.snapshot;
  if(state==='missing')delete snapshot.native_items;
  if(state==='malformed')snapshot.native_items={length:0};
  if(state==='nonempty')snapshot.native_items=[{id:'fixture-nonempty',status:'active',version:1,scope:'project'}];
  if(state==='legacy-without-native')snapshot.legacy={records:[{id:'legacy-fixture'}]};
  return response;
 });
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:read}));
 const rawText=(await screen.findByLabelText(raw)).textContent!;
 if(state==='legacy-without-native')expect(rawText).toContain('legacy-fixture');
 expect(screen.queryByText('本次未返回原生记忆条目。')).toBeNull();
});
it('a failed read cannot claim that a known project has no memory',async()=>{
 const request=vi.fn(async()=>{throw Error('synthetic management read failure')});
 window.reverie={request} as unknown as typeof window.reverie;
 render(<ProjectMemory projectRoot={root}/>);fireEvent.click(screen.getByRole('button',{name:read}));
 expect((await screen.findByRole('alert')).textContent).toBe('synthetic management read failure');
 expect(screen.queryByText('本次未返回原生记忆条目。')).toBeNull();
});
