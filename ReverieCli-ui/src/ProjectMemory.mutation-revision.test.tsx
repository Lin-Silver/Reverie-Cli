// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
afterEach(cleanup);

const projectRoot='C:/synthetic-receipt',
  original={id:'synthetic-1',status:'active',version:1,scope:'project',content:'original',tags:[]},
  uncertain='无法确认记忆操作结果。请重新读取核对。';
async function receive(action:'修正'|'删除', revision:unknown, changed=true,status='active',hard=false,returnedHard:unknown=hard,missingCorrection=false) {
  const repeat=action==='删除'&&status==='deleted'&&!hard;
  const valid=!missingCorrection&&(action!=='删除'||returnedHard===hard)&&(repeat?(revision===4&&changed):revision===(changed?5:4));
  const mutation=action==='修正'?'correctMemory':'deleteMemory';
  const request=vi.fn(async(name:string,p:{operationId:string})=>{
    const envelope={operation_id:p.operationId,memory:{project_root:projectRoot}};
    if(name==='getMemoryManagement')return {...envelope,type:'memory.management',memory:{...envelope.memory,native_available:true,
      snapshot:{native_revision:4,native_items:[{...original,status}]}}};
    if(name===mutation)return {...envelope,type:'memory.mutation',memory:{...envelope.memory,native_revision:revision,...(!valid?{ignored:'untrusted-response-body'}:{}),
      ...(mutation==='correctMemory'?{changed,item:changed&&!missingCorrection?{id:'synthetic-2',content:'expected edited body'}:null}:{deleted:changed,hard:returnedHard})}};
    throw Error('unexpected synthetic request: '+name);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<ProjectMemory projectRoot={projectRoot}/>);
  fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'})); await screen.findByLabelText('原始记忆快照');
  fireEvent.click(screen.getByRole('button',{name:action+' '+original.id}));
  if(action==='修正')fireEvent.change(screen.getByRole('textbox',{name:'替换正文'}),{target:{value:'expected edited body'}});
  if(action==='删除'&&hard)fireEvent.click(screen.getByRole('checkbox',{name:'硬删除'}));
  fireEvent.click(screen.getByRole('button',{name:'审阅'+action}));
  const dialog=await screen.findByRole('dialog');
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement']);
  fireEvent.click(within(dialog).getByRole('button',{name:'确认'+action}));
  if(valid) {
    const receipt=JSON.parse((await screen.findByLabelText('记忆操作回执')).textContent!);
    expect(receipt.native_revision).toBe(revision);
  } else {
    expect((await screen.findByRole('alert')).textContent).toBe(uncertain);
  }
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement',mutation]);
  return request;
}
it.each([['修正',4],['修正',undefined],['删除','5'],['删除',6]] as const)('does not confirm %s with contradictory revision %s',async(action,revision)=>{
  await receive(action,revision);
  expect(await screen.findByText(uncertain)).toBeTruthy();
  if(action==='修正')expect(screen.getByRole('region',{name:'替换正文'}).textContent).toBe('expected edited body');
  expect(await screen.findByText('请重新读取核对结果，不要自动重试。')).toBeTruthy();
  expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();
  expect(screen.queryByText(/untrusted-response-body/)).toBeNull();
});
it.each([['修正',5,true],['删除',5,true],['删除',4,false],['修正',4,false]] as const)('leaves valid %s evidence untouched (revision %s, changed %s)',async(action,revision,changed)=>{
  await receive(action,revision,changed);
  expect(screen.queryByText(uncertain)).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
});


it('never replays a rejected mutation and does not accept a previous operation receipt during a fresh read',async()=>{
  const request=await receive('删除','5');
  const previousOperation=request.mock.calls[1][1].operationId;
  request.mockResolvedValueOnce({type:'memory.management',operation_id:previousOperation,memory:{project_root:projectRoot,native_available:true,
    snapshot:{native_revision:4,native_items:[{...original,id:'stale-receipt-row'}]}}});
  fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));
  expect((await screen.findByRole('alert')).textContent).not.toBe(uncertain);
  expect(screen.queryByText('stale-receipt-row')).toBeNull();
  expect(screen.queryByLabelText('原始记忆快照')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));
  expect((await screen.findByLabelText('原始记忆快照')).textContent).toContain(original.id);
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement','deleteMemory','getMemoryManagement','getMemoryManagement']);
});

it('allows an unchanged receipt for a record known to be already soft-deleted',async()=>{
  await receive('删除',4,true,'deleted',false);
  expect(screen.queryByRole('alert')).toBeNull();
});
it.each([['active',false],['deleted',true]] as const)('does not treat an unchanged positive receipt as idempotent for %s with hard=%s',async(status,hard)=>{
  await receive('删除',4,true,status,hard);
  expect((await screen.findByRole('alert')).textContent).toBe(uncertain);
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();
});
it.each([[5,true],[4,false]] as const)('rejects a contradictory repeat soft delete (revision %s, deleted=%s)',async(revision,deleted)=>{
  await receive('删除',revision,deleted,'deleted',false);
  expect((await screen.findByRole('alert')).textContent).toBe(uncertain);
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();
});
it('does not confirm a correction that reports a change without a replacement',async()=>{
  await receive('修正',5,true,'active',false,false,true);
  expect(screen.getByRole('region',{name:'替换正文'}).textContent).toBe('expected edited body');
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();
});

it.each([[false,true],[true,false],[false,null]] as const)('does not confirm a deletion reviewed as hard=%s when the kernel reports %s',async(hard,returnedHard)=>{
  await receive('删除',5,true,'active',hard,returnedHard);
  expect(screen.queryByText('记忆删除已提交。')).toBeNull();
  expect(screen.queryByLabelText('记忆操作回执')).toBeNull();
  expect(screen.getByText('请重新读取核对结果，不要自动重试。')).toBeTruthy();
});
