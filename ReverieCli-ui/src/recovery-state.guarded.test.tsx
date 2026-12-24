// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { translate, type UiLanguage } from './i18n';
import { useRecovery } from './recovery-state';

const owner={projectRoot:'C:/synthetic-only',sessionId:'synthetic-session'};
const before=()=>({type:'recovery',recovery:{
  available:true,session_id:owner.sessionId,revision:7,summary:{total_operations:1},
  checkpoints:[{id:'checkpoint',session_id:owner.sessionId,description:'Fixture',
    created_at:'2026-01-01T00:00:00Z',message_count:1,file_checkpoints:['first-operation']}],
  operations:[{id:'first-operation',file_operation:{file_path:'one.txt'}}],
}});
const after=()=>({type:'recovery',recovery:{
  ...before().recovery,checkpoints:[{...before().recovery.checkpoints[0],file_checkpoints:['next-operation']}],
  operations:[{id:'next-operation',file_operation:{file_path:'two.txt'}}],
}});
function fixture(language:UiLanguage){
  if(process.env.REVERIE_SCRATCH)expect((globalThis as typeof globalThis&{__recoveryGuard?:boolean}).__recoveryGuard).toBe(true);
  let read=async()=>before();
  const request=vi.fn(async(action:string)=>{
    // There is deliberately no mock rollback response or real IPC.
    if(action!=='getRecovery')throw new Error('All non-inspection requests are forbidden in this fixture.');
    return read();
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request,onEvent:()=>()=>{}}});
  const accept=vi.fn();
  // Match App: the owning component is above the provider; locale is passed explicitly.
  const {result}=renderHook(()=>useRecovery(true,owner,true,accept,language));
  return {result,request,next:(fn:typeof read)=>{read=fn;}};
}
afterEach(cleanup);

it('does not submit stale same-revision evidence after a completed refresh; current evidence can be reviewed',async()=>{
  const {result,request,next}=fixture('en-US');
  await waitFor(()=>expect(result.current.canRestore).toBe(true));
  const old=result.current.review('checkpoint')!;
  expect(old.paths).toEqual(['one.txt']);
  next(async()=>after());
  await act(async()=>result.current.refresh());
  expect(result.current.recovery?.revision).toBe(7);
  await act(async()=>{expect(await result.current.restore(old)).toBe(false);});
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getRecovery','getRecovery']);
  expect(result.current.reviewError).toBe(translate('en-US','recovery.reviewRefreshed'));
  expect(result.current.uncertain).toBe(false);
  expect(result.current.canRestore).toBe(true);
  expect(result.current.review('checkpoint')?.paths).toEqual(['two.txt']);
});

it('expires the review synchronously when refresh begins, before a new response or rerender',async()=>{
  const {result,request,next}=fixture('en-US');
  await waitFor(()=>expect(result.current.canRestore).toBe(true));
  const old=result.current.review('checkpoint')!;
  let finish!: (reply:ReturnType<typeof before>)=>void;
  next(()=>new Promise(resolve=>{finish=resolve;}));
  let refreshing!:Promise<void>;
  await act(async()=>{
    refreshing=result.current.refresh();
    expect(await result.current.restore(old)).toBe(false);
  });
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getRecovery','getRecovery']);
  expect(result.current.reviewError).toBe(translate('en-US','recovery.reviewRefreshing'));
  expect(result.current.canRestore).toBe(false);
  expect(result.current.uncertain).toBe(false);
  await act(async()=>{finish(before());await refreshing;});
  expect(result.current.reviewError).toBe(translate('en-US','recovery.reviewRefreshed'));
  expect(result.current.canRestore).toBe(true);
  expect(result.current.review('checkpoint')?.paths).toEqual(['one.txt']);
  expect(request).toHaveBeenCalledTimes(2);
});

it('keeps unchanged owner, revision and selection reviewable without attempting any restoration',async()=>{
  const {result,request}=fixture('en-US');
  await waitFor(()=>expect(result.current.canRestore).toBe(true));
  const first=result.current.review('checkpoint')!;
  const second=result.current.review('checkpoint')!;
  expect(second).toEqual(first);
  expect(second).toMatchObject({owner,revision:7,paths:['one.txt']});
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getRecovery']);
});

it('keeps the read failure while explaining that the latest inspection failed, without performing a rollback',async()=>{
  const {result,request,next}=fixture('en-US');
  const failure='Synthetic ledger read failed; no file was touched.';
  await waitFor(()=>expect(result.current.canRestore).toBe(true));
  const old=result.current.review('checkpoint')!;
  let fail!:(reason:unknown)=>void;
  next(()=>new Promise((_resolve,reject)=>{fail=reject;}));
  let refreshing!:Promise<void>;
  await act(async()=>{
    refreshing=result.current.refresh();
    expect(await result.current.restore(old)).toBe(false);
  });
  expect(result.current.reviewError).toBe(translate('en-US','recovery.reviewRefreshing'));
  await act(async()=>{fail(new Error(failure));await refreshing;});
  expect(result.current.reviewError).toBe(translate('en-US','recovery.reviewRefreshFailed'));
  expect(result.current.error).toBe(failure);
  await act(async()=>{expect(await result.current.restore(old)).toBe(false);});
  expect(result.current.error).toBe(failure);
  expect(result.current.canRestore).toBe(false);
  expect(result.current.uncertain).toBe(false);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getRecovery','getRecovery']);
});

it('has different plain English and Chinese copy for pending, completed, and failed refresh',()=>{
  for(const language of ['en-US','zh-CN'] as const){
    const started=translate(language,'recovery.reviewRefreshing');
    const completed=translate(language,'recovery.reviewRefreshed');
    expect(started).not.toBe('recovery.reviewRefreshing');
    expect(completed).not.toBe('recovery.reviewRefreshed');
    const failed=translate(language,'recovery.reviewRefreshFailed');
    expect(failed).not.toBe('recovery.reviewRefreshFailed');
    expect(new Set([started,completed,failed]).size).toBe(3);
  }
});
