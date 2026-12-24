import type {RecoveryState} from './types';

type RecoveryCount={value:number|null;basis:'reported'|'returned'|'unknown'};
const unknown=():RecoveryCount=>({value:null,basis:'unknown'});
const reported=(value:number):RecoveryCount=>({value,basis:'reported'});
function collectionCount(total:unknown,rows:unknown):RecoveryCount {
  const returned=Array.isArray(rows)?rows.length:null;
  if(typeof total==='number'&&Number.isSafeInteger(total)&&total>=0&&(returned===null||total>=returned))return reported(total);
  return returned===null?unknown():{value:returned,basis:'returned'};
}

/** Passive projection of a returned ledger receipt, never current disk verification.
 * Native unavailable receipts contain placeholder zeros; the bounded detail arrays
 * are not complete counts if the summary omits a verified count.
 */
export function recoveryOverview(recovery:RecoveryState|null|undefined):{
  hasLedger:boolean;operations:RecoveryCount;checkpoints:RecoveryCount;modifiedFiles:RecoveryCount;
} {
  if(!recovery||recovery.available===false||recovery.summary?.available===false){
    return {hasLedger:false,operations:unknown(),checkpoints:unknown(),modifiedFiles:unknown()};
  }
  const summary=recovery.summary;
  const files=summary?.modified_files;
  return {
    hasLedger:true,
    operations:collectionCount(summary?.total_operations,recovery.operations),
    checkpoints:collectionCount(summary?.checkpoint_count,recovery.checkpoints),
    modifiedFiles:Array.isArray(files)&&files.every(file=>typeof file==='string')?reported(files.length):unknown(),
  };
}
