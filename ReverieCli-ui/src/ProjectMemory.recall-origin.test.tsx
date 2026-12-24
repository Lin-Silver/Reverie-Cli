// @vitest-environment jsdom
import {useState} from 'react';
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const a='C:/synthetic-memory-a', b='C:/synthetic-memory-b';
const old='fixture-original', fixed='fixture-replacement', newer='fixture-current-a', other='fixture-current-b';
const read='读取项目记忆', raw='原始记忆快照', receipt='记忆操作回执';
const readButton=()=>screen.getByRole<HTMLButtonElement>('button',{name:read});
const verbs={correction:'修正', softDelete:'删除'} as const;
const requests={correction:'correctMemory',softDelete:'deleteMemory'} as const;
type Kind=keyof typeof verbs;
type Payload=Record<string,unknown>&{projectRoot:string;operationId:string};
const row=(id:string,status='active',content='Only synthetic content',version=1)=>({id,status,content,version,scope:'project',type:'fact',tags:[]});
const original=row(old,'active','Original synthetic content');
const corrected={...row(fixed,'active','Confirmed correction',2),supersedes:[old],provenance:'explicit_correction'};
const management=(payload:Payload,revision:number,items:Record<string,unknown>[])=>({type:'memory.management',operation_id:payload.operationId,
  memory:{project_root:payload.projectRoot,native_available:true,snapshot:{native_revision:revision,native_items:items,
    linked_events:{},retained_event_links:[],legacy:{records:[]},native_payloads_returned_as_stored:true,native_model_projection_applied:false}}});
function mutation(payload:Payload,kind:Kind){
  return {type:'memory.mutation',operation_id:payload.operationId,memory:{project_root:payload.projectRoot,native_revision:4,
    ...(kind==='correction'?{changed:true,item:corrected}:{deleted:true,hard:false})}};
}
async function startMutation(kind:Kind){
  const verb=verbs[kind];
  fireEvent.click(await screen.findByRole('button',{name:verb+' '+old}));
  if(kind==='correction')fireEvent.change(screen.getByRole('textbox',{name:'替换正文'}),{target:{value:corrected.content}});
  fireEvent.click(screen.getByRole('button',{name:'审阅'+verb}));
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认'+verb}));
}
async function snapshot(){
  const panel=await screen.findByLabelText(raw);
  return JSON.parse(panel.textContent??'') as {native_revision:number;native_items:typeof original[]};
}
const focusableCorrection=()=>screen.queryByRole<HTMLButtonElement>('button',{name:'修正 '+old});

async function sameOrigin(kind:Kind){
  let reads=0;
  const actualRows=kind==='correction'?[corrected,{...original,status:'superseded',superseded_by:fixed}]:[{...original,status:'deleted'}];
  const request=vi.fn(async(action:string,p:Payload)=>{
    expect(p.projectRoot).toBe(a);
    if(action==='getMemoryManagement'){
      reads++;
      return reads<3?management(p,3,[original]):management(p,4,actualRows);
    }
    expect(action).toBe(requests[kind]);
    expect(p).toMatchObject({projectRoot:a,expectedNativeRevision:3,memoryId:old,confirmed:true});
    if(kind==='softDelete')expect(p.hard).toBe(false);
    return mutation(p,kind);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={a}/>);
  fireEvent.click(readButton());
  expect((await snapshot()).native_revision).toBe(3);
  await startMutation(kind);
  await screen.findByLabelText(receipt);
  expect(screen.queryByLabelText(raw)).toBeNull();
  expect(focusableCorrection()).toBeNull();
  expect(screen.getByText(kind==='correction'?'记忆修正已提交。':'记忆删除已提交。')).toBeTruthy();

  fireEvent.click(readButton());
  await act(async()=>{});
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement',requests[kind],'getMemoryManagement']);
  expect(focusableCorrection()).toBeNull();
  expect(screen.queryByText(/记忆(?:修正|删除)已提交。/)).toBeNull();
  expect(screen.getByRole('alert').textContent).toContain('本次读取的记忆版本早于已确认的操作');
  fireEvent.click(readButton());
  const fresh=await snapshot();
  expect(fresh.native_revision).toBe(4);
  expect(fresh.native_items.map(item=>[item.id,item.status])).toEqual(
    kind==='correction'?[[fixed,'active'],[old,'superseded']]:[[old,'deleted']]);
  expect(focusableCorrection()?.disabled).toBe(true);
}

it.each(['correction','softDelete'] as const)('does not let an older same-origin explicit re-read restore pre-%s mutation controls',kind=>sameOrigin(kind));

it.each([['correction','success'],['correction','error'],['softDelete','success'],['softDelete','error']] as const)('ignores an old %s %s receipt after A→B→A and preserves the new explicit read',async(kind,outcome)=>{
  let aReads=0,finish:((value:unknown)=>void)|undefined,fail:((reason:Error)=>void)|undefined,oldPayload:Payload|undefined;
  const request=vi.fn(async(action:string,p:Payload)=>{
    if(action==='getMemoryManagement'){
      if(p.projectRoot===b)return management(p,8,[row(other)]);
      aReads++;
      return aReads===1?management(p,3,[original]):management(p,5,[row(newer)]);
    }
    expect(action).toBe(requests[kind]);
    oldPayload=p;
    return await new Promise<unknown>((resolve,reject)=>{finish=resolve;fail=reject;});
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function Fixture(){
    const [project,setProject]=useState(a);
    return <><button onClick={()=>setProject(b)}>Switch B</button><button onClick={()=>setProject(a)}>Switch A</button><ProjectMemory projectRoot={project}/></>;
  }
  render(<Fixture/>);
  fireEvent.click(readButton());
  expect((await snapshot()).native_items[0].id).toBe(old);
  await startMutation(kind);
  expect(readButton().disabled).toBe(true);
  fireEvent.click(readButton());
  expect(aReads).toBe(1);
  fireEvent.click(screen.getByRole('button',{name:'Switch B'}));
  fireEvent.click(readButton());
  expect((await snapshot()).native_items[0].id).toBe(other);
  fireEvent.click(screen.getByRole('button',{name:'Switch A'}));
  fireEvent.click(readButton());
  expect(await snapshot()).toMatchObject({native_revision:5,native_items:[{id:newer}]});
  await act(async()=>{if(outcome==='success')finish!(mutation(oldPayload!,kind));else fail!(new Error('Obsolete origin mutation failure'));});
  expect(await snapshot()).toMatchObject({native_revision:5,native_items:[{id:newer}]});
  expect(screen.queryByLabelText(receipt)).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
  expect(screen.queryByText('未确认保存的草稿')).toBeNull();
  expect(request.mock.calls.map(([action,p])=>[action,p.projectRoot])).toEqual([
    ['getMemoryManagement',a],[requests[kind],a],['getMemoryManagement',b],['getMemoryManagement',a]]);
});

const resetLabel='我已恢复或重置记忆库，重新读取';
it('requires an explicit reset reconciliation and a fresh repeat of the observed version before activating a lower snapshot',async()=>{
  let reads=0;
  const request=vi.fn(async(action:string,p:Payload)=>{
    if(action==='getMemoryManagement'){
      reads++;
      if(reads===1)return management(p,3,[original]);
      if(reads===2)return management(p,1,[row('first-reset')]);
      return management(p,2,[row('verified-reset')]);
    }
    expect(action).toBe('correctMemory');
    return mutation(p,'correction');
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={a}/>);
  fireEvent.click(readButton());
  await snapshot();
  await startMutation('correction');
  await screen.findByLabelText(receipt);
  fireEvent.click(readButton());
  const didReset=await screen.findByRole('button',{name:resetLabel});
  expect(screen.queryByLabelText(raw)).toBeNull();
  expect(screen.queryByRole('button',{name:'修正 first-reset'})).toBeNull();
  expect(screen.getByRole('alert').textContent).toContain('1');
  fireEvent.click(didReset); // Fresh read differs from the observed reset version.
  await screen.findByRole('button',{name:resetLabel});
  expect(screen.getByRole('alert').textContent).toContain('2');
  expect(screen.queryByRole('button',{name:'修正 verified-reset'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:resetLabel}));
  expect(await snapshot()).toMatchObject({native_revision:2,native_items:[{id:'verified-reset'}]});
  expect(screen.getByRole<HTMLButtonElement>('button',{name:'修正 verified-reset'}).disabled).toBe(false);
  expect(screen.queryByRole('button',{name:resetLabel})).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
  fireEvent.click(readButton());
  expect(await snapshot()).toMatchObject({native_revision:2});
  expect(request.mock.calls.map(([action])=>action)).toEqual([
    'getMemoryManagement','correctMemory','getMemoryManagement','getMemoryManagement','getMemoryManagement','getMemoryManagement']);
});

it('represents a repeated explicit missing native store only after a confirmed reset read, without replaying a write',async()=>{
  let reads=0;
  const request=vi.fn(async(action:string,p:Payload)=>{
    if(action==='getMemoryManagement'){
      if(++reads===1)return management(p,3,[original]);
      const absent=management(p,0,[]);
      return {...absent,memory:{...absent.memory,native_available:false}};
    }
    expect(action).toBe('deleteMemory');
    return mutation(p,'softDelete');
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={a}/>);
  fireEvent.click(readButton());
  await snapshot();
  await startMutation('softDelete');
  await screen.findByLabelText(receipt);
  fireEvent.click(readButton());
  const didReset=await screen.findByRole('button',{name:resetLabel});
  expect(screen.queryByLabelText(raw)).toBeNull();
  expect(screen.getByRole('alert').textContent).toContain('未找到');
  fireEvent.click(didReset);
  expect(await snapshot()).toMatchObject({native_revision:0,native_items:[]});
  expect(screen.getByText('原生记忆库尚不存在。')).toBeTruthy();
  expect(screen.queryByRole('button',{name:resetLabel})).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','deleteMemory','getMemoryManagement','getMemoryManagement']);
});

it('a noncommitted receipt does not stamp a revision floor',async()=>{
  let reads=0;
  const request=vi.fn(async(action:string,p:Payload)=>{
    if(action==='getMemoryManagement')return ++reads===1?management(p,3,[original]):management(p,2,[row('new-origin')]);
    expect(action).toBe('correctMemory');
    return {type:'memory.mutation',operation_id:p.operationId,memory:{project_root:p.projectRoot,native_revision:3,changed:false,item:null}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={a}/>);
  fireEvent.click(readButton());
  await snapshot();
  await startMutation('correction');
  await screen.findByLabelText(receipt);
  fireEvent.click(readButton());
  expect(await snapshot()).toMatchObject({native_revision:2,native_items:[{id:'new-origin'}]});
  expect(screen.queryByRole('button',{name:resetLabel})).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','correctMemory','getMemoryManagement']);
});
it.each(['malformed revision','contradictory absence'] as const)('does not offer reset reconciliation for %s',async(fault)=>{
  let reads=0;
  const request=vi.fn(async(action:string,p:Payload)=>{
    if(action==='getMemoryManagement'){
      reads++;
      if(reads===1)return management(p,3,[original]);
      if(reads===2){
        const older=management(p,0,[original]);
        return fault==='malformed revision'
          ?{...older,memory:{...older.memory,snapshot:{...older.memory.snapshot,native_revision:'0'}}}
          :{...older,memory:{...older.memory,native_available:false}};
      }
      return management(p,4,[corrected]);
    }
    expect(action).toBe('correctMemory');
    return mutation(p,'correction');
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={a}/>);
  fireEvent.click(readButton());
  await snapshot();
  await startMutation('correction');
  await screen.findByLabelText(receipt);
  fireEvent.click(readButton());
  expect((await screen.findByRole('alert')).textContent).toContain('无法核实本次读取');
  expect(screen.queryByRole('button',{name:resetLabel})).toBeNull();
  expect(screen.queryByLabelText(raw)).toBeNull();
  fireEvent.click(readButton());
  expect(await snapshot()).toMatchObject({native_revision:4,native_items:[{id:fixed}]});
  expect(screen.queryByRole('alert')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','correctMemory','getMemoryManagement','getMemoryManagement']);
});
