import {useCallback, useEffect, useRef, useState} from 'react';
import type {CoreResponse} from './core-protocol';
import {translate, type UiLanguage} from './i18n';
import type {CheckpointRecord, RecoveryState} from './types';

export interface RecoveryOwner {projectRoot:string;sessionId:string;assistantId?:'aio'}
export interface RecoveryReview {owner:RecoveryOwner;checkpoint:CheckpointRecord;revision:number;inspectionSequence:number;paths:string[]}
type InspectionStatus = {sequence:number;phase:'pending'|'succeeded'|'failed'|'invalidated'};
interface PendingRecovery {operationId:string;owner:RecoveryOwner;phase:string;stopping:boolean}
interface RecoveryEntry {recovery:RecoveryState|null;loading:boolean;inspected:boolean;inspectionSequence:number|null;reviewInvalidation:Pick<RecoveryReview,'inspectionSequence'>|null;uncertain:boolean;error:string;pending:PendingRecovery|null;result:CoreResponse<'rollbackCheckpoint'>['result']|null}
const empty:RecoveryEntry={recovery:null,loading:false,inspected:false,inspectionSequence:null,reviewInvalidation:null,uncertain:false,error:'',pending:null,result:null};
const ownerKey=(owner:RecoveryOwner)=>JSON.stringify([owner.projectRoot,owner.sessionId,owner.assistantId||'']);
const message=(failure:unknown)=>failure instanceof Error?failure.message:String(failure);

export function useRecovery(active:boolean,owner:RecoveryOwner,supported:boolean,accept:(recovery:RecoveryState,owner:RecoveryOwner)=>void,language:UiLanguage='zh-CN') {
  const key=ownerKey(owner),scope=useRef({key,owner,supported,accept});scope.current={key,owner,supported,accept};
  const [entries,setEntries]=useState<Record<string,RecoveryEntry>>({}),store=useRef(entries);store.current=entries;
  const alive=useRef(true),requests=useRef(new Map<string,InspectionStatus>()),jobs=useRef(new Map<string,PendingRecovery>());
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;};},[]);
  const update=useCallback((target:string,patch:Partial<RecoveryEntry>)=>{if(alive.current)setEntries(current=>({...current,[target]:{...(current[target]||empty),...patch}}));},[]);
  const isCurrent=useCallback((value:RecoveryOwner)=>scope.current.key===ownerKey(value),[]);
  const acceptOwned=useCallback((target:RecoveryOwner,recovery:RecoveryState)=>{
    if((recovery.available&&recovery.session_id!==target.sessionId)||(recovery.legacy&&recovery.legacy.session_id!==target.sessionId))throw new Error('Recovery reply does not match the inspected session.');
    if(alive.current&&isCurrent(target))scope.current.accept(recovery,target);
  },[isCurrent]);
  const refresh=useCallback(async()=>{
    const current=scope.current,target=current.key;
    if(!current.supported||!current.owner.projectRoot||!current.owner.sessionId||jobs.current.has(target))return;
    const sequence=(requests.current.get(target)?.sequence||0)+1;requests.current.set(target,{sequence,phase:'pending'});
    update(target,{loading:true,inspected:false,error:''});
    try{
      const reply=await window.reverie.request('getRecovery',{...current.owner});
      if(requests.current.get(target)?.sequence!==sequence)return;
      acceptOwned(current.owner,reply.recovery);
      requests.current.set(target,{sequence,phase:'succeeded'});
      update(target,{recovery:reply.recovery,inspected:true,inspectionSequence:sequence});
    }catch(failure){
      if(requests.current.get(target)?.sequence===sequence){
        requests.current.set(target,{sequence,phase:'failed'});
        update(target,{error:message(failure)});
      }
    }finally{if(requests.current.get(target)?.sequence===sequence)update(target,{loading:false});}
  },[acceptOwned,update]);
  useEffect(()=>{if(active&&supported)void refresh();},[active,key,supported,refresh]);
  useEffect(()=>window.reverie?.onEvent?.(envelope=>{
    const event=envelope.event&&typeof envelope.event==='object'&&!Array.isArray(envelope.event)?envelope.event as Record<string,unknown>:envelope;
    if(event.type!=='recovery.progress'||event.phase!=='preflight')return;
    for(const [target,job]of jobs.current){
      if(event.operation_id!==job.operationId||event.session_id!==job.owner.sessionId||event.project_root!==undefined&&event.project_root!==job.owner.projectRoot)continue;
      const pending={...job,phase:'preflight'};jobs.current.set(target,pending);update(target,{pending});
    }
  }),[update]);
  const review=useCallback((checkpointId:string):RecoveryReview|null=>{
    const current=scope.current,entry=store.current[current.key],recovery=entry?.recovery;
    const checkpoint=recovery?.checkpoints.find(item=>item.id===checkpointId&&item.session_id===current.owner.sessionId);
    const inspectionSequence=requests.current.get(current.key)?.sequence;
    if(!current.supported||!entry?.inspected||entry.loading||inspectionSequence===undefined||entry.inspectionSequence!==inspectionSequence||jobs.current.has(current.key)||!recovery?.available||recovery.session_id!==current.owner.sessionId||!Number.isSafeInteger(recovery.revision)||!recovery.revision||recovery.revision<1||!checkpoint){update(current.key,{error:'Inspect the current session checkpoint and revision before recovery.'});return null;}
    const paths=checkpoint.file_checkpoints.map(id=>recovery.operations.find(item=>item.id===id)?.file_operation?.file_path||'#'+id);
    return {owner:{...current.owner},checkpoint,revision:recovery.revision,inspectionSequence,paths};
  },[update]);
  const restore=useCallback(async(reviewed:RecoveryReview):Promise<boolean>=>{
    const target=ownerKey(reviewed.owner),entry=store.current[target];
    const currentOwner=scope.current.supported&&isCurrent(reviewed.owner);
    const sequence=requests.current.get(target)?.sequence;
    if(!currentOwner||!entry?.inspected||entry.loading||
      entry.inspectionSequence!==reviewed.inspectionSequence||sequence!==reviewed.inspectionSequence||
      entry.recovery?.available!==true||entry.recovery.session_id!==reviewed.owner.sessionId||
      entry.recovery.revision!==reviewed.revision||jobs.current.has(target)){
      update(target,{reviewInvalidation:{inspectionSequence:reviewed.inspectionSequence}});return false;
    }
    const job:PendingRecovery={operationId:crypto.randomUUID(),owner:reviewed.owner,phase:'waiting',stopping:false};
    jobs.current.set(target,job);requests.current.set(target,{sequence:(sequence||0)+1,phase:'invalidated'});update(target,{pending:job,inspected:false,reviewInvalidation:null,uncertain:false,error:'',result:null});
    try{
      const reply=await window.reverie.request('rollbackCheckpoint',{...reviewed.owner,checkpointId:reviewed.checkpoint.id,expectedRevision:reviewed.revision,operationId:job.operationId,confirmed:true});
      if(reply.operation_id!==job.operationId)throw new Error('Recovery reply does not match the requested operation. Inspect before retrying.');
      acceptOwned(reviewed.owner,reply.recovery);
      const success=reply.result.success===true&&reply.result.status==='completed';
      update(target,{recovery:reply.recovery,result:reply.result,uncertain:false,error:success?'':reply.result.message||reply.result.status});
      return success;
    }catch(failure){update(target,{error:message(failure),uncertain:true});return false;}
    finally{jobs.current.delete(target);update(target,{pending:null});}
  },[acceptOwned,isCurrent,update]);
  const stop=useCallback(async()=>{
    const target=scope.current.key,job=jobs.current.get(target);if(!job||job.stopping)return;
    const pending={...job,stopping:true};jobs.current.set(target,pending);update(target,{pending});
    try{
      const reply=await window.reverie.request('stopContextOperation',{projectRoot:job.owner.projectRoot,...(job.owner.assistantId?{assistantId:job.owner.assistantId}:{}),operationId:job.operationId});
      if(jobs.current.get(target)?.operationId!==job.operationId)return;
      if(reply.operation_id!==job.operationId)throw new Error('Recovery Stop reply does not match the pending operation.');
    }catch(failure){if(jobs.current.get(target)?.operationId===job.operationId)update(target,{error:message(failure)});}
  },[update]);
  const entry=entries[key]||empty,latestInspection=requests.current.get(key);
  let reviewError='';
  if(entry.reviewInvalidation){
    const phase=latestInspection?.sequence!==entry.reviewInvalidation.inspectionSequence?latestInspection?.phase:undefined;
    reviewError=translate(language,phase==='pending'?'recovery.reviewRefreshing':phase==='succeeded'?'recovery.reviewRefreshed':phase==='failed'?'recovery.reviewRefreshFailed':'recovery.reviewNotCurrent');
  }
  return {...entry,refresh,review,restore,stop,isCurrent,owner,reviewError,canRestore:entry.inspected&&entry.inspectionSequence===latestInspection?.sequence&&!entry.loading&&!entry.pending&&entry.recovery?.available===true&&entry.recovery.session_id===owner.sessionId&&Number.isSafeInteger(entry.recovery.revision)&&Number(entry.recovery.revision)>0};
}
