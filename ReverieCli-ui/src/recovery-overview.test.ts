import {describe,expect,it} from 'vitest';
import {recoveryOverview} from './recovery-overview';
import type {RecoveryState,CheckpointRecord,OperationRecord} from './types';
const unknown={value:null,basis:'unknown'};
const reported=(value:number)=>({value,basis:'reported'});
const returned=(value:number)=>({value,basis:'returned'});
const unavailable={hasLedger:false,operations:unknown,checkpoints:unknown,modifiedFiles:unknown};
const empty={summary:{},checkpoints:[],operations:[]};
function checkpoints(n:number):CheckpointRecord[]{
  return Array.from({length:n},(_,i)=>({id:`checkpoint-${i}`,session_id:'synthetic',description:'Fixture',created_at:'2026-01-01T00:00:00Z',message_count:0,file_checkpoints:[]}));
}
function operations(n:number):OperationRecord[]{
  return Array.from({length:n},(_,i)=>({id:`operation-${i}`,operation_type:'fixture',timestamp:'2026-01-01T00:00:00Z',description:'Fixture'}));
}
describe('passive metrics from existing recovery receipts',()=>{
  it('does not invent confirmed empty state when no receipt has been returned',()=>{
    expect(recoveryOverview(null)).toEqual(unavailable);
    expect(recoveryOverview(undefined)).toEqual(unavailable);
  });
  it.each(['missing_native_ledger','native_ledger_unavailable','invalid_native_ledger'])('does not treat native placeholder counts as measured: %s',code=>{
    expect(recoveryOverview({...empty,available:false,summary:{available:false,total_operations:0,checkpoint_count:0},diagnostic:{code}})).toEqual(unavailable);
  });
  it('does not use a contradictory explicit unavailable summary as measured',()=>{
    expect(recoveryOverview({...empty,available:true,summary:{available:false,total_operations:0,checkpoint_count:0}})).toEqual(unavailable);
  });
  it('keeps a genuinely returned empty ledger distinct from an unread one',()=>{
    expect(recoveryOverview({...empty,available:true,summary:{available:true,total_operations:0,checkpoint_count:0,modified_files:[]}})).toEqual({hasLedger:true,operations:reported(0),checkpoints:reported(0),modifiedFiles:reported(0)});
  });
  it('uses native counts of complete ledger rather than bounded list lengths',()=>{
    expect(recoveryOverview({available:true,summary:{available:true,total_operations:145,checkpoint_count:101,modified_files:['fixture-a.txt','fixture-b.txt']},checkpoints:checkpoints(100),operations:operations(100)})).toEqual({hasLedger:true,operations:reported(145),checkpoints:reported(101),modifiedFiles:reported(2)});
  });
  it('distinguishes legacy returned list sizes from missing totals and missing file counts',()=>{
    expect(recoveryOverview({summary:{},checkpoints:checkpoints(2),operations:operations(3)})).toEqual({hasLedger:true,operations:returned(3),checkpoints:returned(2),modifiedFiles:unknown});
  });
  it('does not coerce malformed numbers or file lists into counts',()=>{
    expect(recoveryOverview({available:true,summary:{total_operations:'9',checkpoint_count:NaN,modified_files:'not a list'},checkpoints:checkpoints(1),operations:operations(2)})).toEqual({hasLedger:true,operations:returned(2),checkpoints:returned(1),modifiedFiles:unknown});
  });
  it('does not report totals smaller than the actual returned collections',()=>{
    expect(recoveryOverview({available:true,summary:{total_operations:0,checkpoint_count:0,modified_files:[]},checkpoints:checkpoints(1),operations:operations(2)})).toEqual({hasLedger:true,operations:returned(2),checkpoints:returned(1),modifiedFiles:reported(0)});
  });
});
