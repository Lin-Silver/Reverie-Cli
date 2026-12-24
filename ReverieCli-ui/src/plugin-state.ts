import {useCallback, useEffect, useLayoutEffect, useRef, useState} from 'react';
import type {CorePayload, CoreResponse, PluginInspection, PluginUpdateCheck} from './core-protocol';
import type {PluginCandidate, PluginSourceKind, PluginSourceRequest} from './generated/core-types';
import type {PluginRecord, PluginsState, SettingsState} from './types';

export interface PluginDraft {kind:PluginSourceKind;location:string;endpoint:string;revision:string;subdirectory:string;sha256:string;signingKey:string;requireSignature:boolean;pluginId:string;candidateSha256:string;query:string}
const initialDraft:PluginDraft={kind:'directory',location:'',endpoint:'',revision:'',subdirectory:'',sha256:'',signingKey:'',requireSignature:false,pluginId:'',candidateSha256:'',query:''};
export type PluginReviewKind='activate'|'trust'|'hooks'|'rollback'|'remove';
export interface PluginReview {kind:PluginReviewKind;inspection:PluginInspection;target:PluginCandidate|null;projectRoot:string;acknowledged:boolean;contentApproved:boolean;profileApproved:boolean}
export function pluginCandidateUnavailable(candidate:PluginCandidate):boolean {
  return candidate.verification==='invalid_descriptor'||Boolean(candidate.approval&&typeof candidate.approval==='object'&&!Array.isArray(candidate.approval)&&candidate.approval.available===false);
}
export function pluginReviewRequirements(review:PluginReview) {
  return {content:review.kind==='activate'&&Boolean(review.target?.approval_required),profile:(review.kind==='activate'||review.kind==='rollback')&&review.inspection.record.trusted&&review.target?.approval_profile_sha256!==review.inspection.active?.approval_profile_sha256};
}
type PluginChangeAction='activatePlugin'|'setPluginTrust'|'setPluginHooks'|'rollbackPlugin'|'removePlugin';
type StateReply={plugins:PluginsState;settings?:SettingsState;plugin_id?:string;candidate?:PluginCandidate}&Partial<Pick<CoreResponse<'refreshPlugins'>,'operation_id'|'status'|'checks'>>;
interface PluginOperation {action:string;label:string;operationId?:string;projectRoot:string}
interface PluginUpdateProgress {projectRoot:string;operationId:string;status:'checking'|'completed'|'cancelled'|'already_checking'|'failed';checks:PluginUpdateCheck[]}
interface PluginStartupState {operation:PluginOperation;progress:PluginUpdateProgress;done:boolean;error?:string}
function message(error:unknown){return error instanceof Error?error.message:String(error);}

export function usePlugins(active:boolean,projectRoot:string,publish:(plugins:PluginsState,settings:SettingsState|undefined,projectRoot:string)=>void,startupEvents?:Record<string,unknown>[]) {
  const [draft,setDraft]=useState(initialDraft),[state,setState]=useState<PluginsState|null>(null),[inspection,setInspection]=useState<PluginInspection|null>(null);
  const [review,setReview]=useState<PluginReview|null>(null),[loading,setLoading]=useState(false),[inspecting,setInspecting]=useState(false),[error,setError]=useState('');
  const [pending,setPending]=useState<PluginOperation|null>(null),[updates,setUpdates]=useState<PluginUpdateProgress|null>(null);
  const activeOperation=useRef<PluginOperation|null>(null);
  const inventoryGeneration=useRef(0);
  const [inventoryStale,setInventoryStale]=useState(false),[inventoryError,setInventoryError]=useState('');
  const [inspectionFailure,setInspectionFailure]=useState<{root:string;pluginId:string;revision:PluginsState['revision'];attempt:number;message:string}|null>(null);
  const startupStore=useRef<Record<string,PluginStartupState>>({});
  const [startup,setStartup]=useState<Record<string,PluginStartupState>>({});
  const alive=useRef(true),scope=useRef(projectRoot),loadedRoot=useRef(''),latest=useRef(draft),store=useRef(state),publishRef=useRef(publish),operation=useRef(false),generation=useRef(0);
  scope.current=projectRoot;latest.current=draft;publishRef.current=publish;
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;generation.current++;};},[]);
  // Invalidate an earlier visit even if the intervening project never opens the inventory.
  useLayoutEffect(()=>{inventoryGeneration.current++;setLoading(false);setInventoryStale(false);setInventoryError('');},[projectRoot]);
  const patch=useCallback((value:Partial<PluginDraft>)=>setDraft(current=>({...current,...value})),[]);
  const accept=useCallback((plugins:PluginsState,root:string,settings?:SettingsState)=>{
    if(!alive.current||scope.current!==root)return false;
    if(loadedRoot.current===root&&store.current?.revision!==undefined&&plugins.revision!==undefined&&plugins.revision<store.current.revision)return false;
    loadedRoot.current=root;store.current=plugins;setState(plugins);publishRef.current(plugins,settings,root);
    setDraft(current=>plugins.records.some(record=>record.id===current.pluginId)?current:{...current,pluginId:plugins.records[0]?.id||'',candidateSha256:''});
    return true;
  },[]);
  const reload=useCallback(async(scan=false):Promise<PluginsState|null>=>{
    const root=scope.current;if(!root)return null;
    if(scan){const operationId=crypto.randomUUID();return (await mutate('refreshPlugins',root,()=>window.reverie.request('refreshPlugins',{projectRoot:root,operation_id:operationId}),operationId))?.plugins||null;}
    const attempt=++inventoryGeneration.current;
    const ownsRead=()=>alive.current&&scope.current===root&&inventoryGeneration.current===attempt;
    setLoading(true);setError('');setInventoryError('');
    try {
      const response=await window.reverie.request('listPlugins',{projectRoot:root});
      if(!ownsRead())return null;
      // A regressed receipt cannot confirm the cached status even when the read itself resolved.
      if(accept(response.plugins,root))setInventoryStale(false);
      else if(loadedRoot.current===root&&store.current!==null)setInventoryStale(true);
      return response.plugins;
    }
    catch(failure){if(ownsRead()){setInventoryStale(loadedRoot.current===root&&store.current!==null);setInventoryError(message(failure));}return null;}
    finally{if(ownsRead())setLoading(false);}
  },[accept]);
  useEffect(()=>{setError('');setReview(null);},[projectRoot]);
  useEffect(()=>{if(active&&projectRoot)void reload();},[active,projectRoot,reload]);
  const consumeEvent=useCallback((envelope:Record<string,unknown>)=>{
    const event=envelope.event&&typeof envelope.event==='object'&&!Array.isArray(envelope.event)?envelope.event as Record<string,unknown>:envelope;
    if(event.automatic===true&&typeof event.project_root==='string'){
      const root=event.project_root,current=startupStore.current[root];
      if(event.type==='extension.progress'&&event.phase==='started'&&typeof event.operation_id==='string'&&event.operation_id){
        if(current?.operation.operationId===event.operation_id)return;
        startupStore.current[root]={operation:{action:'refreshPlugins',label:root,operationId:event.operation_id,projectRoot:root},progress:{projectRoot:root,operationId:event.operation_id,status:'checking',checks:[]},done:false};
      }else if(current&&!current.done&&event.type==='plugin.update_check'&&event.operation_id===current.operation.operationId&&typeof event.plugin_id==='string'){
        const check=event as unknown as PluginUpdateCheck,checks=[...current.progress.checks],index=checks.findIndex(value=>value.plugin_id===check.plugin_id);
        if(index<0)checks.push(check);else checks[index]={...checks[index],...check};
        startupStore.current[root]={...current,progress:{...current.progress,checks}};
      }else if(current&&!current.done&&event.type==='plugin.startup_check'&&event.result&&typeof event.result==='object'){
        const response=event.result as StateReply&{type?:string;error?:string};
        if(response.type==='error'){
          startupStore.current[root]={...current,done:true,error:response.error||'Plugin startup check failed.',progress:{...current.progress,status:'failed',checks:current.progress.checks.map(check=>!check.status||check.status==='pending'?{...check,status:'unconfirmed'}:check)}};
        }else if(response.type==='plugins'&&response.operation_id===current.operation.operationId&&response.plugins&&['completed','cancelled','already_checking'].includes(response.status||'')){
          const snapshot=response.plugins;
          const fullSnapshot=Array.isArray(snapshot.records)&&snapshot.summary&&typeof snapshot.summary==='object'&&!Array.isArray(snapshot.summary);
          if(!fullSnapshot||(response.status==='completed'&&(!Number.isSafeInteger(snapshot.revision)||snapshot.revision!<0)))return;
          const checks=new Map(current.progress.checks.map(check=>[check.plugin_id,check]));for(const check of response.checks||[])checks.set(check.plugin_id,check);
          startupStore.current[root]={...current,done:true,progress:{...current.progress,status:response.status!,checks:[...checks.values()].map(check=>response.status==='cancelled'&&(!check.status||check.status==='pending')?{...check,status:'cancelled'}:check)}};
          const previous=loadedRoot.current===root?store.current:null;
          const advances=!previous||(previous.revision!==undefined&&snapshot.revision!==undefined&&snapshot.revision>previous.revision);
          if(accept(snapshot,root,response.settings)&&response.status==='completed'&&advances){
            setInventoryStale(false);setInventoryError('');
          }
        }else return;
      }else return;
      setStartup({...startupStore.current});return;
    }
    const op=activeOperation.current;
    if(!op||op.action!=='refreshPlugins'||event.type!=='plugin.update_check'||event.operation_id!==op.operationId||event.project_root!==op.projectRoot||scope.current!==op.projectRoot||typeof event.plugin_id!=='string')return;
    const check=event as unknown as PluginUpdateCheck;
    setUpdates(previous=>{
      if(!previous||previous.operationId!==op.operationId||previous.projectRoot!==op.projectRoot)return previous;
      const index=previous.checks.findIndex(value=>value.plugin_id===check.plugin_id),checks=[...previous.checks];
      if(index<0)checks.push(check);else checks[index]={...checks[index],...check};
      return {...previous,checks};
    });
  },[accept]);
  useEffect(()=>window.reverie?.onEvent?.(consumeEvent),[consumeEvent]);
  useEffect(()=>{for(const event of startupEvents||[])consumeEvent(event);},[consumeEvent,startupEvents]);
  useEffect(()=>{
    const current=++generation.current,root=projectRoot,pluginId=draft.pluginId,revision=state?.revision;
    setInspectionFailure(null);
    if(!active||!root||!pluginId){setInspecting(false);return;}
    setInspecting(true);
    void window.reverie.request('inspectPlugin',{pluginId,projectRoot:root}).then(detail=>{if(alive.current&&current===generation.current)setInspection(detail);})
      .catch(failure=>{
        if(alive.current&&current===generation.current&&scope.current===root&&latest.current.pluginId===pluginId)
          setInspectionFailure({root,pluginId,revision,attempt:current,message:message(failure)});
      })
      .finally(()=>{if(alive.current&&current===generation.current)setInspecting(false);});
  },[active,projectRoot,draft.pluginId,state?.revision]);
  const mutate=async(action:string,label:string,work:()=>Promise<StateReply>,operationId?:string):Promise<StateReply|undefined>=>{
    if(operation.current||startupStore.current[scope.current]&&!startupStore.current[scope.current].done)return;
    const root=scope.current,op={action,label,operationId,projectRoot:root};operation.current=true;activeOperation.current=op;setPending(op);setError('');
    if(action==='refreshPlugins'&&operationId)setUpdates({projectRoot:root,operationId,status:'checking',checks:loadedRoot.current===root?(store.current?.records.filter(record=>record.trusted&&record.auto_update&&record.active_sha256).map(record=>({plugin_id:record.id,status:'pending'}))||[]):[]});
    try {
      const response=await work();
      if(action==='refreshPlugins'&&response.operation_id!==operationId)throw new Error('Plugin update reply does not match the requested operation.');
      accept(response.plugins,root,response.settings);
      if(action==='refreshPlugins'){
        if(alive.current&&scope.current===root)setUpdates(previous=>{
          const checks=new Map((previous&&previous.operationId===operationId?previous.checks:[]).map(check=>[check.plugin_id,check]));
          for(const check of response.checks||[])checks.set(check.plugin_id,check);
          return {projectRoot:root,operationId:operationId!,status:response.status!,checks:[...checks.values()].map(check=>response.status==='cancelled'&&(!check.status||check.status==='pending')?{...check,status:'cancelled'}:check)};
        });
      }
      activeOperation.current=null;
      if(response.candidate&&response.plugin_id&&alive.current&&scope.current===root)patch({pluginId:response.plugin_id,candidateSha256:response.candidate.sha256});
      if(scope.current===root)await reload();return response;
    }catch(failure){activeOperation.current=null;if(scope.current===root){
      if(action==='refreshPlugins'&&alive.current)setUpdates(previous=>previous&&previous.operationId===operationId?{...previous,status:'failed',checks:previous.checks.map(check=>!check.status||check.status==='pending'?{...check,status:'unconfirmed'}:check)}:previous);
      await reload();if(alive.current)setError(message(failure));
    }}
    finally{activeOperation.current=null;operation.current=false;if(alive.current)setPending(null);}
  };
  const prepare=async(source?:PluginSourceRequest,label?:string)=>{
    if(operation.current||startupStore.current[scope.current]&&!startupStore.current[scope.current].done)return;
    const submitted={...latest.current};
    const resolved:PluginSourceRequest=source||{kind:submitted.kind,location:submitted.kind==='market'?submitted.endpoint.trim()||undefined:submitted.location.trim(),entry_id:submitted.kind==='market'?submitted.location.trim():undefined,revision:submitted.revision.trim()||undefined,subdirectory:submitted.subdirectory.trim()||undefined,sha256:submitted.sha256.trim()||undefined,signing_key:submitted.signingKey.trim()||undefined,require_signature:submitted.requireSignature};
    operation.current=true;let current:PluginsState|null;
    try{current=await reload();}finally{operation.current=false;}
    if(!current)return;
    const operationId=crypto.randomUUID();
    await mutate('preparePlugin',label||resolved.location||resolved.entry_id||'',()=>window.reverie.request('preparePlugin',{source:resolved,operation_id:operationId,expected_revision:current.revision}),operationId);
  };
  const update=async(record:PluginRecord)=>{
    const operationId=crypto.randomUUID();
    await mutate('updatePlugin',record.name,()=>window.reverie.request('updatePlugin',{pluginId:record.id,operation_id:operationId,expected_revision:store.current?.revision}),operationId);
  };
  const control=(action:'setPluginEnabled'|'setPluginTrust'|'setPluginHooks'|'setPluginAutoUpdate',record:PluginRecord,value:boolean)=>{
    const field=action==='setPluginEnabled'?'enabled':action==='setPluginTrust'?'trusted':action==='setPluginHooks'?'hooks_enabled':'auto_update';
    return mutate(action,record.name,()=>window.reverie.request(action,{pluginId:record.id,projectRoot:scope.current,[field]:value,expected_revision:store.current?.revision}));
  };
  const requestReview=async(kind:PluginReviewKind,record:PluginRecord,sha256?:string)=>{
    if(operation.current)return;setError('');
    try {
      const root=scope.current;await reload();
      const detail=await window.reverie.request('inspectPlugin',{pluginId:record.id,projectRoot:root});
      const hash=kind==='activate'?sha256:kind==='rollback'?detail.record.previous_sha256:detail.record.active_sha256;
      const target=kind==='remove'?null:detail.record.candidates?.find(candidate=>candidate.sha256===hash)||detail.active;
      if(kind!=='remove'&&(!hash||!target||target.sha256!==hash))throw new Error('Inspect a managed version before approving this operation.');
      if(target&&pluginCandidateUnavailable(target))throw new Error('Candidate descriptor is unavailable. This version cannot be approved.');
      if(kind==='hooks'&&!target?.components.some(component=>component.kind==='hook'))throw new Error('This version has no inspected Hooks.');
      if(!alive.current||scope.current!==root)return;
      setReview({kind,inspection:detail,target,projectRoot:root,acknowledged:false,contentApproved:false,profileApproved:false});
    }catch(failure){if(alive.current)setError(message(failure));}
  };
  const confirmReview=async()=>{
    if(!review||operation.current)return;
    if(review.target&&pluginCandidateUnavailable(review.target))return;
    const required=pluginReviewRequirements(review);
    if(!review.acknowledged||(required.content&&!review.contentApproved)||(required.profile&&!review.profileApproved))return;
    if(scope.current!==review.projectRoot||store.current?.revision!==undefined&&store.current.revision!==review.inspection.revision){setError('Plugin state changed. Inspect this version again before approving it.');setReview(null);return;}
    const {record}=review.inspection;let action:PluginChangeAction,payload:CorePayload<PluginChangeAction>;
    if(review.kind==='activate') {
      action='activatePlugin';payload={plugin_id:record.id,candidate_sha256:review.target!.sha256,expected_revision:review.inspection.revision};
      if(required.content)payload.approved_sha256=review.target!.sha256;
      if(required.profile)payload.approved_profile_sha256=review.target!.approval_profile_sha256;
    } else {
      action=review.kind==='trust'?'setPluginTrust':review.kind==='hooks'?'setPluginHooks':review.kind==='rollback'?'rollbackPlugin':'removePlugin';
      payload={pluginId:record.id,projectRoot:review.projectRoot,expected_revision:review.inspection.revision};
      if(review.kind==='trust'){payload.trusted=true;payload.candidate_sha256=review.target!.sha256;payload.approval_profile_sha256=review.target!.approval_profile_sha256;}
      if(review.kind==='hooks'){payload.hooks_enabled=true;payload.approval_profile_sha256=review.target!.approval_profile_sha256;}
      if(review.kind==='rollback'&&required.profile)payload.approval_profile_sha256=review.target!.approval_profile_sha256;
      if(review.kind==='remove')payload.confirmed=true;
    }
    setReview(null);await mutate(action,record.name,()=>window.reverie.request(action,payload));
  };
  const currentStartup=startup[projectRoot];
  const visiblePending=pending?.projectRoot===projectRoot?pending:currentStartup&&!currentStartup.done?currentStartup.operation:null;
  const visibleUpdates=updates?.projectRoot===projectRoot?updates:currentStartup?.progress||null;
  const cancel=async()=>{if(!visiblePending?.operationId||scope.current!==visiblePending.projectRoot)return;try{await window.reverie.request('stopPluginOperation',{operation_id:visiblePending.operationId});}catch(failure){if(alive.current&&scope.current===visiblePending.projectRoot)setError(message(failure));}};
  const current=loadedRoot.current===projectRoot?state:null;
  const selected=current?.records.find(record=>record.id===draft.pluginId)||null;
  const candidate=selected?.candidates?.find(value=>value.sha256===draft.candidateSha256)||selected?.candidates?.find(value=>value.sha256===selected.active_sha256)||selected?.candidates?.[0]||null;
  // Only this ordinary detail read owns its error. Inventory and write-operation receipts stay independent.
  const inspectionError=active&&inspectionFailure?.root===projectRoot&&inspectionFailure.pluginId===selected?.id&&
    inspectionFailure.revision===current?.revision&&inspectionFailure.attempt===generation.current
    ?inspectionFailure.message:null;
  return {draft,patch,state:current,selected,candidate,inspectionError,inspection:inspection?.record.id===selected?.id?inspection:null,review,patchReview:(value:Partial<Pick<PluginReview,'acknowledged'|'contentApproved'|'profileApproved'>>)=>setReview(current=>current?{...current,...value}:current),closeReview:()=>setReview(null),loading,inspecting,inventoryStale,error:error||inventoryError||(updates?.projectRoot===projectRoot?'':currentStartup?.error||''),pending:visiblePending,updates:visibleUpdates,reload,prepare,update,control,requestReview,confirmReview,cancel};
}
export type PluginsController=ReturnType<typeof usePlugins>;
