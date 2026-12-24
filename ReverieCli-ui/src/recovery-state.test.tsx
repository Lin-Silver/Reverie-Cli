// @vitest-environment jsdom
import {act, cleanup, renderHook, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import fixture from './fixtures/native-c07-recovery.json';
import {useRecovery, type RecoveryOwner} from './recovery-state';
import {translate} from './i18n';

afterEach(cleanup);
const owner:RecoveryOwner={projectRoot:'C:/fixture',sessionId:fixture.inspection.recovery.session_id};
function setup() {
  const wire=JSON.parse(JSON.stringify(fixture)),accept=vi.fn(),listeners=new Set<(event:Record<string,unknown>)=>void>();
  const request=vi.fn(async(action:string,_payload:Record<string,unknown>)=>{
    if(action==='getRecovery')return wire.inspection;
    throw Error('Unexpected action '+action);
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:(listener:(event:Record<string,unknown>)=>void)=>{listeners.add(listener);return()=>listeners.delete(listener);}}});
  return {wire,accept,request,emit:(event:Record<string,unknown>)=>listeners.forEach(listener=>listener({event}))};
}

it('ignores an older inspection after leaving and returning to the same recovery owner',async()=>{
  const {wire,accept,request}=setup();let finish!:(reply:unknown)=>void;let reads=0;
  request.mockImplementation(async()=>++reads===1?new Promise(resolve=>{finish=resolve;}):{...wire.inspection,recovery:{...wire.inspection.recovery,revision:7}});
  const {result,rerender}=renderHook(({active})=>useRecovery(active,owner,true,accept),{initialProps:{active:true}});
  await waitFor(()=>expect(reads).toBe(1));rerender({active:false});rerender({active:true});
  await waitFor(()=>expect(result.current.recovery?.revision).toBe(7));
  await act(async()=>finish(wire.inspection));expect(result.current.recovery?.revision).toBe(7);expect(accept).toHaveBeenCalledTimes(1);
});

it('refuses a reviewed checkpoint after its inspected revision changes',async()=>{
  const {wire,accept}=setup();const {result}=renderHook(()=>useRecovery(true,owner,true,accept));
  await waitFor(()=>expect(result.current.canRestore).toBe(true));const review=result.current.review(wire.inspection.recovery.checkpoints[0].id)!;
  wire.inspection={...wire.inspection,recovery:{...wire.inspection.recovery,revision:wire.inspection.recovery.revision+1}};await act(async()=>result.current.refresh());
  let success=true;await act(async()=>{success=await result.current.restore(review);});expect(success).toBe(false);expect(result.current.reviewError).toBe(translate('zh-CN','recovery.reviewRefreshed'));
});

it('does not submit a reviewed mutation after a project, session and assistant switch',async()=>{
  const {wire,accept,request}=setup();const alternate={projectRoot:'D:/other',sessionId:'other-session',assistantId:'aio' as const};
  request.mockImplementation(async(_action,payload)=>({...wire.inspection,recovery:{...wire.inspection.recovery,session_id:payload.sessionId}}));
  const {result,rerender}=renderHook(({scope})=>useRecovery(true,scope,true,accept),{initialProps:{scope:owner}});
  await waitFor(()=>expect(result.current.canRestore).toBe(true));const review=result.current.review(wire.inspection.recovery.checkpoints[0].id)!;
  rerender({scope:alternate});await waitFor(()=>expect(result.current.recovery?.session_id).toBe(alternate.sessionId));
  await act(async()=>{expect(await result.current.restore(review)).toBe(false);});expect(request.mock.calls.filter(([action])=>action==='rollbackCheckpoint')).toHaveLength(0);
});

it('rejects a recovery inspection returned for another session',async()=>{
  const {wire,accept,request}=setup();request.mockImplementation(async()=>({...wire.inspection,recovery:{...wire.inspection.recovery,session_id:'foreign-session'}}));
  const {result}=renderHook(()=>useRecovery(true,owner,true,accept));await waitFor(()=>expect(result.current.error).toMatch(/session/));expect(result.current.canRestore).toBe(false);expect(accept).not.toHaveBeenCalled();
});

it('keeps progress and late Stop replies bound to the original pending recovery',async()=>{
  const {wire,accept,request,emit}=setup();let restore!:(reply:unknown)=>void,stop!:(reply:unknown)=>void,stopPromise!:Promise<void>;
  request.mockImplementation(async(action)=>action==='getRecovery'?wire.inspection:action==='rollbackCheckpoint'?new Promise(resolve=>{restore=resolve;}):new Promise(resolve=>{stop=resolve;}));
  const {result}=renderHook(()=>useRecovery(true,owner,true,accept));await waitFor(()=>expect(result.current.canRestore).toBe(true));const review=result.current.review(wire.inspection.recovery.checkpoints[0].id)!;
  let pending!:Promise<boolean>;act(()=>{pending=result.current.restore(review);});const id=result.current.pending!.operationId;
  act(()=>emit({type:'recovery.progress',operation_id:id,session_id:owner.sessionId,project_root:'foreign',phase:'preflight'}));expect(result.current.pending?.phase).toBe('waiting');
  act(()=>emit({type:'recovery.progress',operation_id:id,session_id:owner.sessionId,project_root:owner.projectRoot,phase:'preflight'}));expect(result.current.pending?.phase).toBe('preflight');
  act(()=>{stopPromise=result.current.stop();});expect(result.current.pending?.stopping).toBe(true);
  await act(async()=>{restore({...wire.completed,operation_id:id,recovery:wire.inspection.recovery});expect(await pending).toBe(true);});expect(result.current.pending).toBeNull();
  await act(async()=>{stop({type:'context.control',operation_id:'late-foreign',state:'stopping'});await stopPromise;});expect(result.current.error).toBe('');expect(result.current.result?.status).toBe('completed');
});

it('keeps transport loss uncertain and requires inspection without automatically replaying a rollback',async()=>{
  const {wire,accept,request}=setup();request.mockImplementation(async(action)=>{if(action==='getRecovery')return wire.inspection;throw Error('Native IPC closed before a reply');});
  const {result,rerender}=renderHook(({active})=>useRecovery(active,owner,true,accept),{initialProps:{active:true}});await waitFor(()=>expect(result.current.canRestore).toBe(true));
  const review=result.current.review(wire.inspection.recovery.checkpoints[0].id)!;await act(async()=>{expect(await result.current.restore(review)).toBe(false);});
  expect(result.current.uncertain).toBe(true);expect(result.current.canRestore).toBe(false);expect(result.current.error).toContain('IPC closed');
  rerender({active:false});rerender({active:true});await waitFor(()=>expect(result.current.canRestore).toBe(true));expect(request.mock.calls.filter(([action])=>action==='rollbackCheckpoint')).toHaveLength(1);
});
