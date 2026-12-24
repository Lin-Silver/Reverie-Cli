// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import type {RunRecord} from '../electron/session-workspace';
import {SessionWorkbench} from './SessionWorkbench';
import type {DesktopState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const root='C:/synthetic-run-history',sessionId='synthetic-ordinary';
const branch='fixture-branch',createdAt='2026-12-20T05:00:00.000Z';
const stoppedBeforeExecution='Queued run cancelled before execution. No tools ran.';
const cancellationReview='Check incomplete tools and live processes against the current workspace before continuing. No actions were replayed.';
const uncertainEffects='The prior desktop did not record completion. Verify completed tools, files and processes; continuation never replays prior actions automatically.';
const base={projectRoot:root,sessionId,createdAt,branch,input:null};
const cancelled:RunRecord={...base,id:'fixture-cancelled',state:'cancelled',model:'fixture-queued',
  endedAt:'2026-12-20T05:00:01.000Z',result:{error:stoppedBeforeExecution},unknownEffects:cancellationReview};
const interrupted:RunRecord={...base,id:'fixture-interrupted',state:'interrupted',model:'fixture-interrupted-model',unknownEffects:uncertainEffects};
const asWire=(value:unknown):unknown=>JSON.parse(JSON.stringify(value));

it('reads a saved queued cancellation as distinct from interruption on a fresh ordinary Workbench',async()=>{
  const workbench=vi.fn(async(operation:string,payload:Record<string,unknown>)=>{
    if(payload.projectRoot!==root||payload.sessionId!==sessionId||'assistantId' in payload)throw Error('Unexpected synthetic run owner');
    if(operation==='runs')return asWire({runs:[cancelled,interrupted]});
    if(operation==='run-detail'&&payload.id===cancelled.id)return asWire({...cancelled,events:[]});
    if(operation==='terminals')return {terminals:[]};
    if(operation==='actions')return {actions:[]};
    if(operation==='goal')return {goal:null};
    if(operation==='notifications')return {notifications:[],muted:false,supported:false};
    throw Error('Unexpected non-read synthetic action '+operation);
  });
  const submittedRequest=vi.fn(()=>{throw Error('Unexpected direct core action');});
  vi.stubGlobal('reverie',{workbench,request:submittedRequest});
  const onNavigate=vi.fn();
  render(<SessionWorkbench root={root} sessionId={sessionId} running={false}
    state={{workspace:{mode:'reverie'}} as DesktopState} onDraft={vi.fn()} onNavigate={onNavigate}/>);
  fireEvent.click(screen.getByRole('button',{name:'运行记录'}));
  const row=await screen.findByRole('button',{name:/fixture-queued/});
  expect(within(row).getByText('cancelled',{exact:true})).toBeTruthy();
  expect(within(row).getByText(/PID 未知/)).toBeTruthy();
  const other=screen.getByRole('button',{name:/fixture-interrupted-model/});
  expect(within(other).getByText('interrupted',{exact:true})).toBeTruthy();
  expect(screen.queryByText('暂无运行记录')).toBeNull();

  fireEvent.click(row);
  const detail=(await screen.findByText(cancelled.id,{exact:true})).closest('article')!;
  expect(within(detail).getByText(/No tools ran[.]/)).toBeTruthy();
  expect(within(detail).getByText(cancellationReview,{exact:true})).toBeTruthy();
  expect(within(detail).queryByText(uncertainEffects)).toBeNull();
  expect(within(row).getByText('cancelled',{exact:true})).toBeTruthy();
  expect(onNavigate).not.toHaveBeenCalled();
  expect(submittedRequest).not.toHaveBeenCalled();
  expect(workbench.mock.calls.map(([name])=>name)).toEqual(['terminals','actions','runs','goal','notifications','run-detail']);
  expect(workbench).toHaveBeenLastCalledWith('run-detail',{projectRoot:root,sessionId,id:cancelled.id});
});
