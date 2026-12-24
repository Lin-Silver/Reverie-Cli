import {useCallback,useEffect,useLayoutEffect,useRef,useState} from 'react';
import {Database,FolderOpen,RefreshCw,Square,Trash2} from 'lucide-react';
import type {ContextOperation,SemanticDevice,SemanticResourcesState} from './generated/core-types';
import type {CoreAction,CorePayload,CoreResponse} from './core-protocol';
import type {WorkspaceState} from './types';
import {useI18n} from './i18n';
import './context-engine.css';
import {LspManager} from './LspManager';
import {ProjectMemory} from './ProjectMemory';

export interface ContextResourceDraft {directory:string;digest:string;device:SemanticDevice;threads:number;query:string;strategy:'auto'|'basic'|'hybrid';results:CoreResponse<'queryContext'>['results'];resultsScope?:string;resultsRevisionKind?:'rust-workspace';resultsNeedRecheck?:true;resultsOmitted?:number;resultsSemanticResource?:{manifest:string;after:number};searchFallback?:'missing-resources-or-index'|'basic-only'}
export const DEFAULT_CONTEXT_DRAFT:ContextResourceDraft={directory:'',digest:'',device:'cpu',threads:6,query:'',strategy:'auto',results:[]};
type RefreshSource='inventory'|'status'|'settings';
type StopScope={projectRoot:string;operationId:string;attempt:symbol|null};
type EngineStatus=WorkspaceState['context_engine'];
type WatcherStatus=NonNullable<EngineStatus>['watcher'];
type ResolveEngineCommit=(current:EngineStatus)=>NonNullable<EngineStatus>;
type ScopedWatcherStatus={projectRoot:string;watcher:WatcherStatus;sharedAtRequest:EngineStatus;attached:EngineStatus};
function watcherBelongsToSnapshot(read:ScopedWatcherStatus,projectRoot:string,engine:EngineStatus):boolean {
  return read.projectRoot===projectRoot&&(read.sharedAtRequest===engine||read.attached===engine);
}
type ScopedIndexRead={projectRoot:string;revision:number;semanticVectors?:number};
type SemanticSelectionRead={projectRoot:string;order:number;revision:number;manifest:string|null};
// Search drafts outlive view remounts. Compare only inventory reads started
// after the search started, including an inventory read on a later mount.
let semanticReadOrder=0;
type StructuralAcknowledgement={projectRoot:string;revision:number;files:number;symbols:number;previousSemanticVectors?:number};
function object(value:unknown):Record<string,unknown> {return value&&typeof value==='object'&&!Array.isArray(value)?value as Record<string,unknown>:{};}

const indexOperations=new Set(['indexWorkspace','indexSemanticWorkspace','watchWorkspace']);
const terminalPhases=new Set(['finished','error','cancelled']);
const indexPhaseRank:Partial<Record<string,number>>={queued:0,working:1,structure:2,loading:3,embedding:4,history:5,finished:6,cancelled:6,error:6};
function newerOperationProgress(previous:ContextOperation|undefined,next:ContextOperation):ContextOperation {
  if(previous?.operation_id!==next.operation_id||previous.project_root!==next.project_root||previous.action!==next.action
    ||!indexOperations.has(next.action))return next;
  // An inventory reply can lag events, and events already in flight can lag
  // an inventory reply. These phases and counts only advance within one job.
  const earlier=indexPhaseRank[previous.phase],later=indexPhaseRank[next.phase];
  if(typeof earlier==='number'&&typeof later==='number'&&earlier>later)return previous;
  if(previous.phase===next.phase&&previous.total>0&&(next.total<=0
    ||(previous.total===next.total&&previous.completed>next.completed)))return previous;
  return next;
}

function autoIndexValue(settings:unknown):boolean|null {
  const items=object(settings).items;
  if(!Array.isArray(items))return null;
  const matches=items.filter(item=>object(item).key==='auto_index');
  const value=matches.length===1?object(matches[0]).value:null;
  return typeof value==='boolean'?value:null;
}

function isRevision(value:unknown):value is number {
  return typeof value==='number'&&Number.isSafeInteger(value)&&value>=0;
}

// The native status has separate ready and structure_ready fields. A persisted
// catalog can exist before its structural analysis version meets the kernel's
// current requirement. This is a display of the snapshot, not a migration or
// same-source verification, and never changes request or control eligibility.
function structureVersionNotice(snapshot:EngineStatus,language:string):string|undefined {
  const status=object(snapshot);
  if(status.backend!=='rust'||status.available!==true||status.ready!==true)return undefined;
  const english=language==='en-US';
  const unknown=english?'Index snapshot structural analysis version compatibility is unconfirmed.':'索引快照的结构分析版本兼容性未确认。';
  if(!isRevision(status.revision)||status.revision===0||!isRevision(status.analysis_version))return unknown;
  const version=status.analysis_version;
  if(status.structure_ready===false)return english
    ?`Index snapshot reports structural analysis version ${version} does not meet the kernel version requirement.`
    :`索引快照报告结构分析版本 ${version}，未达到当前内核的版本要求。`;
  if(status.structure_ready===true)return english
    ?`Index snapshot reports structural analysis version ${version} meets the kernel version requirement.`
    :`索引快照报告结构分析版本 ${version}，达到当前内核的版本要求。`;
  return unknown;
}
// Rust evidence ranges are closed and built from at most 72 physical rows.
// The last row can be blank, or the sender may retain a final LF. Accept
// both representations without normalizing or changing the text shown.
function rustCitationTextMatchesRange(content:string,span:number):boolean {
  if(span<1||span>72)return false;
  let rows=1;
  for(let at=content.indexOf('\n');at!==-1;at=content.indexOf('\n',at+1)){
    rows+=1;
    if(rows>73)return false;
  }
  return rows===span||(content.endsWith('\n')&&rows===span+1);
}

// A joined blank physical line can have no characters. Describe only the
// returned excerpt, never infer that the source file or search was empty.
function returnedExcerptNotice(content:string,english:boolean):string|undefined {
  if(content==='')return english?'The returned excerpt is empty.':'返回的引文正文为空。';
  if(!/[^ \t\r\n]/.test(content))return english
    ?'The returned excerpt contains only spaces, tabs, or line breaks.':'返回的引文正文仅含空格、制表符或换行。';
  return undefined;
}

function parseSha256(value:unknown):string|undefined {
  return typeof value==='string'&&/^[a-f0-9]{64}$/i.test(value)?value.toLowerCase():undefined;
}

// Inventory reports the sum of manifest lengths. A cleanup receipt remembers
// that original size even after part of the directory has been removed.
function resourceSizeLabel(bytes:unknown,integrity:unknown,english:boolean):string {
  let value=english?'unknown':'未知';
  if(typeof bytes==='number'&&Number.isSafeInteger(bytes)&&bytes>=0){
    if(bytes<1024)value=bytes+' B';
    else {
      const [divisor,unit]=bytes>=1073741824?[1073741824,'GiB'] as const
        :bytes>=1048576?[1048576,'MiB'] as const:[1024,'KiB'] as const;
      const scaled=bytes/divisor,rounded=scaled.toFixed(1);
      value=(Number(rounded)===scaled?'':'≈')+rounded+' '+unit;
    }
  }
  if(integrity==='cleanup_pending')return english?'Original manifest size: '+value+' (not remaining disk usage)'
    :'原清单大小：'+value+'（非剩余磁盘占用）';
  if(integrity==='manifest_verified')return (english?'Manifest size: ':'清单大小：')+value;
  return (english?'Reported size: ':'报告大小：')+value;
}

function semanticSelection(value:unknown):Pick<SemanticSelectionRead,'revision'|'manifest'>|undefined {
  const {revision,available,status,active,error}=object(value);
  if(!isRevision(revision)||error!=='')return undefined;
  if(available===false&&status==='resource_not_installed'&&active===null)return {revision,manifest:null};
  const manifest=parseSha256(object(active).manifest_sha256);
  if(available===true&&(status==='ready'||status==='on_demand')&&manifest)return {revision,manifest};
  return undefined;
}

function rustWorkspaceRevision(snapshot:unknown):number|undefined {
  const status=object(snapshot);
  return status.backend==='rust'&&status.available===true&&status.ready===true&&isRevision(status.revision)
    ?status.revision:undefined;
}

function confirmedSemanticCount(snapshot:WorkspaceState['context_engine']):number|undefined {
  const {semantic_index,semantic_index_error}=object(snapshot);
  if(semantic_index_error!=null&&(typeof semantic_index_error!=='string'||semantic_index_error.trim()))return undefined;
  // An explicit healthy null is empty. An omitted field or failed read is not.
  if(semantic_index===null)return 0;
  const count=object(semantic_index).vectors;
  return isRevision(count)?count:undefined;
}

function structuralIndexAcknowledgement(fields:Record<string,unknown>,projectRoot:string,operationId:string):StructuralAcknowledgement|null {
  if(fields.type!=='workspace.indexed'||fields.operation_id!==operationId)return null;
  const workspace=object(fields.workspace),result=object(fields.result),status=object(workspace.context_engine);
  const revision=rustWorkspaceRevision(status);
  if(workspace.project_root!==projectRoot||result.backend!=='rust'||!isRevision(result.revision)
    ||revision===undefined||revision<result.revision||!isRevision(status.files)||!isRevision(status.symbols))return null;
  return {projectRoot,revision,files:status.files,symbols:status.symbols};
}

function structuralIndexReadError(snapshot:WorkspaceState['context_engine']):string {
  const status=object(snapshot);
  // A Rust context.status response may be transported successfully even when
  // reading the structural catalog failed.
  return status.backend==='rust'&&status.available===true&&status.ready===false&&typeof status.error==='string'
    ?status.error.trim():'';
}

function isUnconfirmedIndexRead(snapshot:WorkspaceState['context_engine']):boolean {
  const status=object(snapshot);
  // The Rust busy fallback could not read the database. Its zeros are not
  // measurements; an authoritative busy snapshot always includes revision.
  return status.backend==='rust'&&status.available===true&&status.indexing===true&&status.label==='Indexing'
    &&status.ready===false&&status.files===0&&status.symbols===0&&!Object.hasOwn(status,'revision');
}

export function ContextEngineView({projectRoot,engine,draft,updateDraft,updateEngine}:{projectRoot:string;engine:WorkspaceState['context_engine'];draft:ContextResourceDraft;updateDraft:(draft:ContextResourceDraft)=>void;updateEngine:(engine:NonNullable<EngineStatus>,resolveAgainstCurrent?:ResolveEngineCommit)=>void}) {
  const {t,language}=useI18n();
  const [resources,setResources]=useState<SemanticResourcesState|null>(null);
  const [confirmedSemanticSelection,setConfirmedSemanticSelection]=useState<SemanticSelectionRead|null>(null);
  const [indexSnapshotUnconfirmed,setIndexSnapshotUnconfirmed]=useState(false);
  const [confirmedWorkspaceRevision,setConfirmedWorkspaceRevision]=useState<{projectRoot:string;revision:number}|null>(null);
  const [structuralAck,setStructuralAck]=useState<StructuralAcknowledgement|null>(null);
  const [error,setError]=useState('');
  const [stopError,setStopError]=useState<{scope:StopScope;message:string}|null>(null);
  const [searchError,setSearchError]=useState<{scope:string;message:string}|null>(null);
  const [refreshErrors,setRefreshErrors]=useState<Partial<Record<RefreshSource,string>>>({});
  const [notice,setNotice]=useState('');
  const [loading,setLoading]=useState(true);
  const [operation,setOperation]=useState('');
  const [automaticOperation,setAutomaticOperation]=useState('');
  const [watching,setWatching]=useState<boolean|null>(null);
  const [watcherRead,setWatcherRead]=useState<ScopedWatcherStatus|null>(null);
  const [watchSaving,setWatchSaving]=useState(false);
  const [watchError,setWatchError]=useState('');
  const [eventProgress,setEventProgress]=useState<ContextOperation>();
  const [remove,setRemove]=useState<string|null>(null);
  const owner=useRef(projectRoot);owner.current=projectRoot;
  const sharedEngine=useRef(engine);
  useLayoutEffect(()=>{
    sharedEngine.current=engine;
    setWatcherRead(current=>current&&!watcherBelongsToSnapshot(current,projectRoot,engine)?null:current);
  },[engine,projectRoot]);
  const refreshGeneration=useRef<symbol|null>(null);
  const latestScopedIndexRead=useRef<ScopedIndexRead|null>(null);
  const previousScopedRustRevision=useRef<{projectRoot:string;revision:number}|null>(null);
  const indexResetEpoch=useRef(0);
  const structuralRequest=useRef<string|null>(null);
  const stopScope=useRef<StopScope|null>(null);
  const watchReadEpoch=useRef(0);
  const activeWatchSave=useRef<symbol|null>(null);
  const callbacks=useRef({updateDraft,updateEngine,language});callbacks.current={updateDraft,updateEngine,language};
  const latestDraft=useRef(draft);latestDraft.current=draft;
  const searchDraftEpoch=useRef(0);
  const activeSearch=useRef<symbol|null>(null);
  const searchScope=JSON.stringify([projectRoot,draft.query,draft.strategy]);
  const patch=(value:Partial<ContextResourceDraft>)=>callbacks.current.updateDraft({...latestDraft.current,...value});
  const confirmSelection=useCallback((value:unknown,order:number)=>{
    const selection=semanticSelection(value);
    if(selection)setConfirmedSemanticSelection(current=>{
      if(owner.current!==projectRoot)return current;
      if(current?.projectRoot===projectRoot&&(current.revision>selection.revision
        ||(current.revision===selection.revision&&(current.manifest!==selection.manifest||current.order>order))))return current;
      return {...selection,projectRoot,order};
    });
  },[projectRoot]);
  const refresh=useCallback(async()=>{
    if(owner.current!==projectRoot)return;
    const generation=Symbol();
    const semanticOrder=++semanticReadOrder;
    refreshGeneration.current=generation;
    const isCurrent=()=>owner.current===projectRoot&&refreshGeneration.current===generation;
    // The operation inventory, index status and settings are independent reads.
    // A failed sibling must not hide an authoritative inventory or status response.
    const settingsEpoch=watchReadEpoch.current;
    const sharedAtRequest=sharedEngine.current;
    const retainedAtRequest=activeSearch.current===null?latestDraft.current:null;
    const draftEpochAtRequest=searchDraftEpoch.current;
    const read=async <Response,>(source:RefreshSource,request:()=>Promise<Response>,apply:(response:Response)=>void)=>{
      const currentRead=()=>isCurrent()&&(source!=='settings'||(watchReadEpoch.current===settingsEpoch&&activeWatchSave.current===null));
      let error='';
      try {
        const response=await request();
        if(!currentRead())return;
        apply(response);
      } catch(failure) {error=failure instanceof Error?failure.message:String(failure);}
      if(currentRead())setRefreshErrors(current=>!currentRead()||(current[source]??'')===error?current:{...current,[source]:error});
    };
    await Promise.all([
      read('inventory',()=>window.reverie.request('getSemanticResources',{projectRoot}),response=>{
        setResources(response.semantic);
        confirmSelection(response.semantic,semanticOrder);
      }),
      read('status',()=>window.reverie.request('getContextStatus',{projectRoot}),context=>{
        // Native watcher state is reported independently of the structural
        // catalogue, even when the latter cannot be read.
        const reported=context.context_engine?.watcher;
        const watcher=reported&&(reported.project_root===projectRoot
          // The native state-lock diagnostic has no nested owner; this request has an explicit root.
          ||(reported.project_root===undefined&&reported.status==='error'&&typeof reported.error==='string'))
          ?reported:undefined;
        // Overlay the sampled watcher only on the shared snapshot this read
        // started from, or on this exact response once written back. A
        // replacement shared snapshot has its own watcher evidence.
        const watcherRead={projectRoot,watcher,sharedAtRequest,attached:context.context_engine};
        setWatcherRead(current=>isCurrent()&&watcherBelongsToSnapshot(watcherRead,projectRoot,sharedEngine.current)
          ?watcherRead:current);
        const diagnostic=structuralIndexReadError(context.context_engine);
        const unconfirmed=isUnconfirmedIndexRead(context.context_engine);
        setIndexSnapshotUnconfirmed(unconfirmed||Boolean(diagnostic));
        // The shared engine prop can be filled by unrelated status reads.
        // Only this explicit-project refresh may confirm a comparison revision.
        const revision=diagnostic||unconfirmed?undefined:rustWorkspaceRevision(context.context_engine);
        const status=object(context.context_engine);
        const confirmedEmpty=!diagnostic&&!unconfirmed&&status.backend==='rust'&&status.available===true
          &&status.ready===false&&status.revision===0&&status.files===0&&status.symbols===0;
        const observedRevision=confirmedEmpty?0:revision;
        const competingRevision=sharedEngine.current===sharedAtRequest?undefined:rustWorkspaceRevision(sharedEngine.current);
        if(observedRevision!==undefined&&(competingRevision===undefined||competingRevision<=observedRevision)){
          const previous=previousScopedRustRevision.current;
          previousScopedRustRevision.current={projectRoot,revision:observedRevision};
          // A lower committed revision (or an explicitly empty Rust index) can
          // describe a different catalogue. Never compare its counter to a retained search.
          const continuityLost=confirmedEmpty||(previous?.projectRoot===projectRoot&&observedRevision<previous.revision);
          if(continuityLost)indexResetEpoch.current+=1;
          const retained=latestDraft.current;
          if(continuityLost&&retainedAtRequest&&searchDraftEpoch.current===draftEpochAtRequest
            &&activeSearch.current===null&&retained.results===retainedAtRequest.results
            &&retained.resultsScope===retainedAtRequest.resultsScope
            &&retained.resultsScope===JSON.stringify([projectRoot,retained.query,retained.strategy])
            &&retained.resultsRevisionKind==='rust-workspace'&&!retained.resultsNeedRecheck){
            callbacks.current.updateDraft({...retained,resultsNeedRecheck:true});
          }
        }
        setConfirmedWorkspaceRevision(current=>!isCurrent()?current:revision===undefined?null:
          current?.projectRoot===projectRoot&&current.revision===revision?current:{projectRoot,revision});
        if(revision!==undefined){
          const previous=latestScopedIndexRead.current;
          const semanticVectors=confirmedSemanticCount(context.context_engine);
          if(previous?.projectRoot!==projectRoot||previous.revision<=revision){
            latestScopedIndexRead.current={projectRoot,revision,semanticVectors};
          }
          setStructuralAck(current=>owner.current===projectRoot&&current?.projectRoot===projectRoot
            &&revision>=current.revision?null:current);
        }
        if(diagnostic)throw Error(diagnostic);
        if(!unconfirmed)callbacks.current.updateEngine(context.context_engine,current=>{
          if(current===sharedAtRequest)return context.context_engine;
          // A competing confirmed commit may be newer than this in-flight read.
          // Only compare revisions here, not when this read owns the snapshot.
          const currentRevision=rustWorkspaceRevision(current);
          if(current&&revision!==undefined&&currentRevision!==undefined&&revision<currentRevision)return current;
          // Keep the independently sampled watcher from a competing commit.
          const currentWatcher=current?.watcher;
          return {...context.context_engine,watcher:currentWatcher?.project_root===projectRoot?currentWatcher:undefined};
        });
      }),
      read('settings',()=>window.reverie.request('listSettings',{projectRoot}),settings=>{
        const value=autoIndexValue(settings.settings);
        if(value===null)throw Error(callbacks.current.language==='en-US'?'Could not read the automatic indexing setting.':'无法读取自动索引设置。');
        setWatching(value);
      }),
    ]);
    if(isCurrent())setLoading(false);
  },[projectRoot,confirmSelection]);
  useEffect(()=>{
    owner.current=projectRoot;setLoading(true);setResources(null);setConfirmedSemanticSelection(null);setIndexSnapshotUnconfirmed(false);setConfirmedWorkspaceRevision(null);setStructuralAck(null);setError('');setSearchError(null);setRefreshErrors({});setNotice('');setAutomaticOperation('');setEventProgress(undefined);setWatching(null);setWatcherRead(null);setWatchSaving(false);setWatchError('');void refresh();
    return()=>{owner.current='';refreshGeneration.current=null;latestScopedIndexRead.current=null;previousScopedRustRevision.current=null;structuralRequest.current=null;activeWatchSave.current=null;activeSearch.current=null;watchReadEpoch.current+=1;};
  },[refresh,projectRoot]);
  const serverOperation=resources?.operations?.find(item=>item.project_root===projectRoot);
  const activeOperation=operation||automaticOperation||serverOperation?.operation_id||'';
  const inventoryProgress=resources?.operations?.find(item=>item.project_root===projectRoot&&item.operation_id===activeOperation);
  const liveProgress=eventProgress?.project_root===projectRoot&&eventProgress.operation_id===activeOperation?eventProgress:undefined;
  const selectedProgress=liveProgress?newerOperationProgress(inventoryProgress,liveProgress):inventoryProgress;
  const phase=selectedProgress?.phase??'';
  const terminalIndex=Boolean(selectedProgress&&indexOperations.has(selectedProgress.action)&&terminalPhases.has(phase));
  // The native index jobs publish terminal 1/1 as a milestone, not a file count.
  const terminalMarker=terminalIndex&&selectedProgress?.completed===1&&selectedProgress.total===1;
  const progress=selectedProgress&&!terminalMarker?selectedProgress:null;
  useLayoutEffect(()=>{
    // The same project can be revisited while an earlier Stop reply is unfinished.
    // Bind notices to this mounted operation, not to the shared page error.
    const scope=activeOperation&&!terminalIndex?{projectRoot,operationId:activeOperation,attempt:null}:null;
    stopScope.current=scope;
    return()=>{if(stopScope.current===scope)stopScope.current=null;};
  },[projectRoot,activeOperation,terminalIndex]);
  const stopFailure=stopError&&stopError.scope===stopScope.current
    &&stopError.scope.projectRoot===projectRoot&&stopError.scope.operationId===activeOperation&&!terminalIndex?stopError.message:'';
  async function stopOperation() {
    const scope=stopScope.current;
    if(!scope||scope.projectRoot!==projectRoot||scope.operationId!==activeOperation||terminalIndex)return;
    const attempt=Symbol();
    scope.attempt=attempt;
    setStopError(null);
    try {
      await window.reverie.request('stopContextOperation',{operationId:scope.operationId,projectRoot:scope.projectRoot});
    } catch(failure) {
      if(stopScope.current===scope&&scope.attempt===attempt)setStopError({scope,message:String(failure)});
    }
  }
  useEffect(()=>window.reverie.onEvent(message=>{
    const event=object(message.event);
    if(owner.current!==projectRoot||event.type!=='context.progress'||event.project_root!==projectRoot
      ||typeof event.operation_id!=='string'||!event.operation_id)return;
    const operationId=event.operation_id,nextPhase=String(event.phase||'');
    const finished=terminalPhases.has(nextPhase);
    const matches=!activeOperation||operationId===activeOperation;
    if(event.automatic===true){
      if(finished)setAutomaticOperation(current=>current===operationId?'':current);
      else if(matches)setAutomaticOperation(operationId);
    }
    if(!matches)return;
    const next={operation_id:operationId,project_root:projectRoot,action:String(event.action||''),phase:nextPhase,
      completed:Number(event.completed)||0,total:Number(event.total)||0};
    setEventProgress(previous=>newerOperationProgress(previous,next));
    if(finished)void refresh();
  }),[activeOperation,projectRoot,refresh]);
  useEffect(()=>{
    if(!activeOperation)return;
    const timer=window.setInterval(()=>void refresh(),750);
    return ()=>window.clearInterval(timer);
  },[activeOperation,refresh]);
  async function execute<Action extends CoreAction>(action:Action,payload:CorePayload<Action>,reportSearchError?:(message:string)=>void):Promise<CoreResponse<Action>|null> {
    const id=crypto.randomUUID();setOperation(id);if(!reportSearchError)setError('');setNotice('');
    if(action==='indexWorkspace')structuralRequest.current=id;
    try {
      const response=await window.reverie.request(action,Object.assign({},payload,{operationId:id,projectRoot}));
      if(owner.current!==projectRoot)return null;
      const fields=object(response);
      if(action==='indexWorkspace'&&structuralRequest.current===id){
        const ack=structuralIndexAcknowledgement(fields,projectRoot,id);
        if(ack)setStructuralAck(current=>{
          const scoped=latestScopedIndexRead.current;
          if(owner.current!==projectRoot||(scoped?.projectRoot===projectRoot&&scoped.revision>=ack.revision)
            ||(current?.projectRoot===projectRoot&&current.revision>ack.revision))return current;
          return {...ack,previousSemanticVectors:scoped?.projectRoot===projectRoot?scoped.semanticVectors:undefined};
        });
      }
      // A query reply describes its results, not the current shared index.
      // Only the scoped refresh below may publish current status for a search.
      if(action!=='queryContext'){
        if(fields.semantic){
          setResources(fields.semantic as SemanticResourcesState);
          if(fields.type==='context.resources'&&fields.operation_id===id)confirmSelection(fields.semantic,++semanticReadOrder);
        }
        if(fields.context_engine)callbacks.current.updateEngine(fields.context_engine as NonNullable<WorkspaceState['context_engine']>);
        setNotice(fields.pending_restart?t("资源已停用，重启内核后可完成删除。"):t("操作完成"));
      }
      return response;
    } catch(failure) {
      if(owner.current===projectRoot){
        const message=failure instanceof Error?failure.message:String(failure);
        if(reportSearchError)reportSearchError(message);else setError(message);
      }
      return null;
    }
    finally {
      if(structuralRequest.current===id)structuralRequest.current=null;
      if(owner.current===projectRoot){setOperation('');void refresh();}
    }
  }
  function editSearch(value:Partial<Pick<ContextResourceDraft,'query'|'strategy'>>) {
    const current=latestDraft.current;
    if((value.query===undefined||value.query===current.query)&&
       (value.strategy===undefined||value.strategy===current.strategy))return;
    searchDraftEpoch.current+=1;
    setSearchError(null);
    patch({...value,results:[],resultsScope:undefined,resultsRevisionKind:undefined,resultsNeedRecheck:undefined,resultsOmitted:undefined,resultsSemanticResource:undefined,searchFallback:undefined});
  }
  async function submitSearch() {
    if(!draft.query.trim()||operation||activeSearch.current!==null||owner.current!==projectRoot)return;
    const ticket=Symbol(), epoch=++searchDraftEpoch.current, semanticAfter=semanticReadOrder, resetEpoch=indexResetEpoch.current;
    activeSearch.current=ticket;
    const currentRead=()=>activeSearch.current===ticket&&searchDraftEpoch.current===epoch&&owner.current===projectRoot
      &&searchScope===JSON.stringify([projectRoot,latestDraft.current.query,latestDraft.current.strategy]);
    setSearchError(null);
    patch({results:[],resultsScope:undefined,resultsRevisionKind:undefined,resultsNeedRecheck:undefined,resultsOmitted:undefined,resultsSemanticResource:undefined,searchFallback:undefined});
    try {
      const response=await execute('queryContext',{query:draft.query,strategy:draft.strategy},message=>{
        if(currentRead())setSearchError({scope:searchScope,message});
      });
      if(response&&currentRead()){
        // Core response envelopes check field presence, not the nested list shape.
        // Keep real evidence with a displayable source and text; its optional
        // identity/provenance fields are independently labelled below.
        const reported:unknown=response.results;
        if(!Array.isArray(reported)){
          setSearchError({scope:searchScope,message:callbacks.current.language==='en-US'
            ?'The search returned an invalid evidence list. Run the search again.'
            :'检索返回了无效的证据列表。请重新检索。'});
          return;
        }
        const results=reported.filter((row):row is ContextResourceDraft['results'][number]=>{
          const fields=object(row);
          return typeof fields.file_path==='string'&&Boolean(fields.file_path.trim())&&typeof fields.content==='string';
        });
        const omitted=reported.length-results.length;
        const rustSearch=rustWorkspaceRevision(response.context_engine)!==undefined;
        // The status attached to a response can reflect a newer selection.
        // Only the retrieval receipt identifies the manifest used by this search.
        const manifest=rustSearch&&response.retrieval?.strategy==='hybrid'
          ?parseSha256(response.retrieval.manifest_sha256):undefined;
        patch({results,resultsScope:searchScope,resultsOmitted:omitted||undefined,
          resultsRevisionKind:rustSearch?'rust-workspace':undefined,
          resultsNeedRecheck:rustSearch&&resetEpoch!==indexResetEpoch.current?true:undefined,
          resultsSemanticResource:manifest?{manifest,after:semanticAfter}:undefined,
          searchFallback:draft.strategy==='auto'&&response.retrieval?.strategy==='basic'
            ?(response.retrieval.semantic_unavailable==='resource_or_index_missing'?'missing-resources-or-index':'basic-only'):undefined});
      }
    } finally {if(activeSearch.current===ticket)activeSearch.current=null;}
  }
  const confirmedSearch=draft.resultsScope===searchScope;
  const evidence=confirmedSearch?draft.results:[];
  const omittedEvidence=confirmedSearch&&isRevision(draft.resultsOmitted)?draft.resultsOmitted:0;
  const searchFallback=confirmedSearch?draft.searchFallback:undefined;
  const searchFallbackNotice=searchFallback==='missing-resources-or-index'
    ?(language==='en-US'?'No usable semantic resources or matching semantic index were available. Basic retrieval was used.':'没有可用的语义资源或匹配的语义索引，已改用基础检索。')
    :(language==='en-US'?'Only basic retrieval was used for this search.':'本次仅使用基础检索。');
  const selection={expectedRevision:resources?.revision,device:draft.device,threads:draft.threads};
  const models=object(resources?.models);
  // These flags describe the two local sessions, not whether an index is
  // complete or usable. Busy, stale, or unselected snapshots cannot attest
  // to residency. Do not display arbitrary diagnostic text from models.error.
  const currentModels=!refreshErrors.inventory&&resources?.available===true&&Boolean(resources.active)
    &&resources.status===models.status;
  const modelRuntimeError=currentModels&&models.status==='error'&&models.available===false;
  const english=language==='en-US';
  const loadLabel=(value:unknown)=>value===true?(english?'loaded':'已加载')
    :value===false?(english?'not loaded':'未加载'):(english?'unknown':'未知');
  const modelResidency=currentModels&&(models.status==='ready'||models.status==='on_demand')
    &&(typeof models.embedding_loaded==='boolean'||typeof models.reranker_loaded==='boolean')
    ?(english?'Embedding model: ':'嵌入模型：')+loadLabel(models.embedding_loaded)
      +(english?' · Reranker: ':' · 重排模型：')+loadLabel(models.reranker_loaded):undefined;
  const retryCleanup=resources?.records?.some(record=>record.manifest_sha256===remove&&record.integrity==='cleanup_pending');
  const watcher=watcherRead&&watcherBelongsToSnapshot(watcherRead,projectRoot,engine)?watcherRead.watcher
    :engine?.watcher?.project_root===projectRoot?engine.watcher:undefined;
  const workspaceStatusDiagnostic=structuralIndexReadError(engine);
  const indexEvidence=workspaceStatusDiagnostic||isUnconfirmedIndexRead(engine)?undefined:engine;
  const knownWorkspaceRevision=confirmedWorkspaceRevision?.projectRoot===projectRoot?confirmedWorkspaceRevision.revision:undefined;
  // Each citation comes from its own read snapshot; the status attached to the
  // reply may already be newer. Resource inventory has a separate revision.
  const indexContinuityUnverified=confirmedSearch&&draft.resultsRevisionKind==='rust-workspace'&&draft.resultsNeedRecheck===true;
  const hasEarlierEvidence=!indexContinuityUnverified&&draft.resultsRevisionKind==='rust-workspace'&&knownWorkspaceRevision!==undefined
    &&evidence.some(hit=>isRevision(hit.revision)&&hit.revision<knownWorkspaceRevision);
  const evidenceRevisionLabel=language==='en-US'?'Index revision':'索引修订';
  const indexReadUnconfirmed=indexSnapshotUnconfirmed||Boolean(refreshErrors.status);
  const showLastConfirmedIndex=Boolean(indexEvidence)&&indexReadUnconfirmed;
  const historicalSearch=confirmedSearch&&indexReadUnconfirmed&&!indexContinuityUnverified;
  const semanticResourceChanged=confirmedSearch&&!indexContinuityUnverified&&draft.resultsSemanticResource!==undefined
    &&confirmedSemanticSelection?.projectRoot===projectRoot
    &&confirmedSemanticSelection.order>draft.resultsSemanticResource.after
    &&confirmedSemanticSelection.manifest!==draft.resultsSemanticResource.manifest;
  // The underlying query only returns evidence that fits its budget.
  // An empty response cannot distinguish no match from omitted evidence.
  const emptySearchNotice=historicalSearch||indexContinuityUnverified||semanticResourceChanged
    ?(language==='en-US'?'The last successful search returned no evidence.':'上次成功检索未返回证据。')
    :searchFallback
      ?(language==='en-US'?'Basic retrieval returned no evidence.':'基础检索未返回证据。')
      :(language==='en-US'?'No workspace evidence was returned.':'本次检索未返回工作区证据。');
  const acknowledgedStructure=structuralAck?.projectRoot===projectRoot?structuralAck:null;
  const semanticCount=acknowledgedStructure?acknowledgedStructure.previousSemanticVectors:confirmedSemanticCount(indexEvidence);
  const indexReadiness=acknowledgedStructure
    ?(language==='en-US'?'Structural counts are from the index status included with this operation.':'结构计数来自此操作随附的索引状态。')
    :!indexEvidence
    ? (language==='en-US'?'Index status unknown.':'索引状态未知。')
    : indexEvidence.semantic_index&&indexEvidence.semantic_index.revision!==indexEvidence.revision
      ? t("语义索引正在追赶工作区修订，检索会过滤过期内容。")
      : indexEvidence.ready?t("已建立索引"):t("尚未索引");
  // The separate operation acknowledgement does not retain these version
  // fields; don't attach another snapshot's version to its structural counts.
  const analysisVersionNotice=acknowledgedStructure?undefined:structureVersionNotice(indexEvidence,language);
  const resourceStateUnknown=language==='en-US'?'Semantic resource status is unknown.':'语义资源状态未知。';
  // resource_not_installed is the registry's selection status, not an inventory verdict.
  // An unreadable directory or a pending removal can coexist with no active selection.
  const inactiveResourceText=()=>{
    if(resources?.available!==false||resources.active!==null)return resourceStateUnknown;
    const {records,inventory_errors:errors,pending_restart:restart}=resources;
    if(Array.isArray(records)&&records.some(r=>r?.integrity==='manifest_verified'&&r.active===false&&r.removal_pending===false))
      return english?'Local resource manifest detected, not enabled':'发现本地资源清单，尚未启用';
    if((Array.isArray(records)&&records.some(r=>r?.active===false&&r.removal_pending===true
      &&(r.integrity==='manifest_verified'||r.integrity==='cleanup_pending')))||(Array.isArray(restart)&&restart.some(id=>parseSha256(id)!==undefined)))
      return english?'No semantic resource is enabled. Resource removal is pending.':'尚未启用语义资源；有资源待移除。';
    if(Array.isArray(errors)&&errors.length>0)
      return english?'No semantic resource is enabled. The inventory read was incomplete.':'尚未启用语义资源；本次未能读取完整清单。';
    if(Array.isArray(records)&&records.length===0&&Array.isArray(errors)&&Array.isArray(restart)&&restart.length===0)
      return t("未安装语义资源");
    return english?'No semantic resource is enabled.':'尚未启用语义资源。';
  };
  const resourceStatusPrefix=resources&&refreshErrors.inventory
    ?(language==='en-US'?'Refresh failed; showing the previous status: ':'刷新失败，显示上次读取的状态：')
    :'';
  const statusText=!resources
    ?refreshErrors.inventory
      ?(language==='en-US'?'Could not confirm the semantic resource status.':'无法确认语义资源状态。')
      :loading?(language==='en-US'?'Reading semantic resource status…':'正在读取语义资源状态…'):resourceStateUnknown
    :resources.status==='resource_not_installed'?inactiveResourceText()
    :resources.status==='ready'?t("已预热")
    :resources.status==='busy'||resources.status==='verifying'?t("运行中")
    :resources.status==='error'?t("不可用")
    :resources.status==='on_demand'&&resources.available===true&&resources.active?t("按需加载")
    :resourceStateUnknown;
  const phaseText=phase==='structure'?t("正在建立结构索引"):phase==='embedding'?t("正在建立语义索引"):phase==='loading'||phase==='verifying_and_loading'?t("正在校验和加载资源"):phase==='finished'?t("操作完成")
    :phase==='queued'?t("排队中"):phase==='cancelled'?t("已取消")
    :phase==='error'?(english?'Phase error':'阶段错误'):t("运行中");
  const canInstall=/^[a-f0-9]{64}$/.test(draft.digest.trim().toLowerCase())&&draft.directory.trim()&&draft.threads>=1&&draft.threads<=256;
  const choose=async()=>{try {const directory=await window.reverie.selectSemanticBundle();if(directory&&owner.current===projectRoot)patch({directory});}catch(failure){setError(String(failure));}};
  async function setWatch(enabled:boolean) {
    if(owner.current!==projectRoot||watching===null||activeWatchSave.current!==null)return;
    const save=Symbol();
    activeWatchSave.current=save;
    watchReadEpoch.current+=1;
    const isCurrent=()=>owner.current===projectRoot&&activeWatchSave.current===save;
    setWatchSaving(true);setWatchError('');
    let refreshAfter=false;
    try {
      const response=await window.reverie.request('setSetting',{projectRoot,key:'auto_index',value:enabled});
      if(!isCurrent())return;
      if(response.success!==true)throw Error(response.message||t("结果未确认"));
      const confirmed=autoIndexValue(response.settings);
      if(confirmed!==null)setWatching(confirmed);
      refreshAfter=true;
    } catch(failure) {
      if(isCurrent())setWatchError(failure instanceof Error?failure.message:String(failure));
    } finally {
      if(isCurrent()){
        activeWatchSave.current=null;
        watchReadEpoch.current+=1;
        setWatchSaving(false);
        if(refreshAfter)void refresh();
      }
    }
  }
  return <div className="catalog-page context-engine-page">
    <header className="page-header"><div className="page-title-icon"><Database size={20}/></div><div><h1>{t("上下文引擎")}</h1><p>{t("结构检索与语义重排在本机运行。")}</p></div><div className="page-header-action"><button type="button" className="secondary-button" onClick={()=>void refresh()}><RefreshCw size={14}/>{t("刷新")}</button></div></header>
    {loading&&<p role="status">{t("正在加载…")}</p>}
    {error&&<p role="alert" className="context-notice error">{error}</p>}
    {stopFailure&&<p role="alert" className="context-notice error">{stopFailure}</p>}
    {[...new Set([...Object.values(refreshErrors),refreshErrors.status?'':workspaceStatusDiagnostic])].filter(Boolean).map(message=><p key={message} role="alert" className="context-notice error">{message}</p>)}
    {resources?.error&&<p role="alert" className="context-notice error">{resources.error}</p>}
    {watcher?.error&&<p role="alert" className="context-notice error">{watcher.error}</p>}
    {engine?.semantic_index_error&&<p role="alert" className="context-notice error">{engine.semantic_index_error}</p>}
    {notice&&<p role="status" className="context-notice">{notice}</p>}
    {activeOperation&&<div className="context-notice" role="status"><span>{phaseText}{progress?.total?` · ${progress.completed}/${progress.total}`:''}</span>{progress&&progress.total>0&&<progress value={progress.completed} max={progress.total}/>}<button type="button" className="secondary-button" disabled={terminalIndex} onClick={()=>void stopOperation()}><Square size={13}/>{t("停止")}</button></div>}
    <section className="context-section"><h2>{t("工作区索引")}</h2><label><input type="checkbox" checked={watching===true} ref={element=>{if(element)element.indeterminate=watching===null;}} aria-checked={watching===null?'mixed':undefined} aria-busy={watchSaving||undefined} disabled={loading||watchSaving||watching===null} onChange={event=>void setWatch(event.target.checked)}/>{t("自动更新索引")}</label>{!loading&&watching===null&&<p>{language==='en-US'?'Automatic indexing status unknown.':'自动索引设置未知。'}</p>}{watchError&&<p role="alert" className="context-notice error">{watchError}</p>}<p>{t("文件变化后自动更新结构索引和本地语义索引。")}{watcher?.status==='watching'?` · ${t("正在监听文件变化")}`:''}</p>{showLastConfirmedIndex&&<p className="context-notice">{language==='en-US'?'Showing the last confirmed index status.':'正在显示上次确认的索引状态。'}</p>}{acknowledgedStructure&&<p>{acknowledgedStructure.previousSemanticVectors!==undefined
      ?(language==='en-US'?'Semantic fragment count is from the previous status read.':'语义片段数来自上次状态读取。')
      :(language==='en-US'?'This acknowledgement does not confirm a semantic fragment count.':'本次结构索引回执未确认语义片段数。')}</p>}<dl className="context-metrics"><div><dt>{t("文件")}</dt><dd>{acknowledgedStructure?.files??indexEvidence?.files??'—'}</dd></div><div><dt>{t("符号")}</dt><dd>{acknowledgedStructure?.symbols??indexEvidence?.symbols??'—'}</dd></div><div><dt>{t("语义片段")}</dt><dd>{semanticCount??'—'}</dd></div></dl><p>{indexReadiness}</p>{analysisVersionNotice&&<p className="context-notice">{analysisVersionNotice}</p>}<div className="context-actions"><button type="button" className="secondary-button" disabled={Boolean(activeOperation)} onClick={()=>void execute('indexWorkspace',{})}>{t("更新结构索引")}</button><button type="button" className="secondary-button" disabled={Boolean(activeOperation)||!resources?.active} onClick={()=>void execute('indexSemanticWorkspace',{})}>{t("更新语义索引")}</button></div></section>
    <section className="context-section"><h2>{t("本地语义资源")}</h2><p>{resourceStatusPrefix}{statusText}{resources?.active?` · ${resources.active.version}`:''}{models.effective_device?` · ${String(models.effective_device)}`:''}</p>{modelResidency&&<p>{modelResidency}</p>}{modelRuntimeError&&<p role="alert" className="context-notice error">{english?'Could not read the model runtime status.':'无法读取模型运行状态。'}</p>}{typeof models.fallback_reason==='string'&&<p className="context-notice">{t("加速不可用，已回退 CPU。")} {models.fallback_reason}</p>}<div className="context-fields"><label>{t("资源包目录")}<span className="context-directory"><input value={draft.directory} onChange={event=>patch({directory:event.target.value})}/><button type="button" aria-label={t("选择语义资源包目录")} onClick={()=>void choose()}><FolderOpen size={16}/></button></span></label><label>{t("资源清单 SHA-256")}<input value={draft.digest} spellCheck={false} onChange={event=>patch({digest:event.target.value})}/></label><label>{t("计算设备")}<select value={draft.device} onChange={event=>patch({device:event.target.value as SemanticDevice})}><option value="cpu">CPU</option>{['win32','linux'].includes(window.reverie.platform)&&<option value="cuda">CUDA</option>}{window.reverie.platform==='win32'&&<option value="direct_ml">DirectML</option>}{window.reverie.platform==='darwin'&&<option value="core_ml">CoreML</option>}</select></label><label>{t("CPU 线程数")}<input type="number" min={1} max={256} value={draft.threads} onChange={event=>patch({threads:Number(event.target.value)})}/></label></div><p>{t("使用资源发行页提供的清单摘要；安装时校验完整内容并测试模型。")}</p><div className="context-actions"><button type="button" className="primary-button" disabled={!canInstall||Boolean(activeOperation)} onClick={()=>void execute('installSemanticResources',{...selection,directory:draft.directory.trim(),manifestSha256:draft.digest.trim().toLowerCase()})}>{t("安装并启用")}</button><button type="button" className="secondary-button" disabled={!resources?.active||Boolean(activeOperation)} onClick={()=>void execute('warmSemanticResources',{})}>{t("预热模型")}</button><button type="button" className="secondary-button" disabled={!resources?.active||Boolean(activeOperation)} onClick={()=>void execute('unloadSemanticModels',{})}>{t("释放模型内存")}</button><button type="button" className="secondary-button" disabled={!resources?.previous||Boolean(activeOperation)} onClick={()=>void execute('rollbackSemanticResources',{expectedRevision:resources?.revision})}>{t("回退上一版本")}</button><button type="button" className="secondary-button" disabled={!resources?.active||Boolean(activeOperation)} onClick={()=>void execute('disableSemanticResources',{expectedRevision:resources?.revision})}>{t("停用语义资源")}</button></div>
      <div className="context-resources">{resources?.records?.map(record=><article key={record.manifest_sha256}><div><strong>{record.version}</strong><small>{record.platform} · {record.architecture} · {resourceSizeLabel(record.bytes,record.integrity,english)}{record.active?` · ${t("当前使用")}`:''}{record.removal_pending?` · ${record.integrity==='cleanup_pending'?t("等待重试删除"):t("等待内核重启")}`:''}</small><code>{record.manifest_sha256}</code></div><div className="context-actions"><button type="button" className="secondary-button" disabled={Boolean(activeOperation)||record.removal_pending} onClick={()=>void execute('selectSemanticResources',{...selection,manifestSha256:record.manifest_sha256})}>{record.active?t("应用设备设置"):t("启用")}</button><button type="button" className="secondary-button" aria-label={`${record.integrity==='cleanup_pending'?t("重试删除资源"):t("删除资源")} ${record.version}`} disabled={Boolean(activeOperation)} onClick={()=>setRemove(record.manifest_sha256)}><Trash2 size={14}/>{record.integrity==='cleanup_pending'?t("重试删除"):t("删除")}</button></div></article>)}</div>{resources?.inventory_errors?.map((message,index)=><p key={index} role="alert" className="context-notice error">{message}</p>)}
    </section>
    <section className="context-section"><h2>{t("检索工作区")}</h2><form onSubmit={event=>{event.preventDefault();void submitSearch();}}><div className="context-query"><label>{t("检索问题")}<textarea rows={3} value={draft.query} onChange={event=>editSearch({query:event.target.value})}/></label><label>{t("检索方式")}<select value={draft.strategy} onChange={event=>editSearch({strategy:event.target.value as ContextResourceDraft['strategy']})}><option value="auto">{t("自动")}</option><option value="basic">{t("基础检索")}</option><option value="hybrid">{t("混合检索与重排")}</option></select></label><button type="submit" className="primary-button" disabled={!draft.query.trim()||Boolean(operation)}>{t("检索")}</button></div></form>{searchError?.scope===searchScope&&<p role="alert" className="context-notice error">{searchError.message}</p>}<div className="context-evidence">{searchFallback&&<p role="status" className="context-notice">{searchFallbackNotice}</p>}{indexContinuityUnverified&&<p role="status" className="context-notice">{language==='en-US'
      ?'The workspace index was reset or moved backwards. Run the search again to verify these results.'
      :'工作区索引已重置或版本已回退。请重新检索以核对这些结果。'}</p>}{semanticResourceChanged&&<p role="status" className="context-notice">{language==='en-US'
        ?'Showing the last search, which used a different semantic resource. Run the search again to verify the results.'
        :'正在显示上次检索的结果，其使用的语义资源与当前不同。请重新检索以核对。'}</p>}{historicalSearch&&<p role="status" className="context-notice">{language==='en-US'
       ?'Showing the last successful search. The current index status could not be confirmed.'
       :'正在显示上次成功检索的结果。无法确认当前索引状态。'}</p>}{!historicalSearch&&hasEarlierEvidence&&<p role="status" className="context-notice">{language==='en-US'
      ?'The workspace index has advanced. Some citations retain the revision from their search.'
      :'工作区索引已有更新，部分引用仍保留检索时的旧修订。'}</p>}{omittedEvidence>0&&<p role="status" className="context-notice">{language==='en-US'
      ?(omittedEvidence===1?'1 incomplete evidence entry was omitted. Run the search again to verify the results.'
        :`${omittedEvidence} incomplete evidence entries were omitted. Run the search again to verify the results.`)
      :`已省略 ${omittedEvidence} 条不完整的证据。请重新检索以核对结果。`}</p>}{confirmedSearch&&omittedEvidence===0&&evidence.length===0&&<p role="status">{emptySearchNotice}</p>}{evidence.map((hit,index)=>{
      const revision=isRevision(hit.revision)?hit.revision:undefined;
      // The bridge validates the envelope. A missing or malformed field in an
      // individual Rust receipt is not enough to identify that citation.
      const rust=draft.resultsRevisionKind==='rust-workspace';
      const showDigest=rust?parseSha256(hit.content_hash)!==undefined:typeof hit.content_hash==='string';
      const incomplete=rust&&(revision===undefined||!showDigest);
      const {start_line:start,end_line:end}=hit;
      // Source coordinates are inclusive 1-based u32 lines, not byte offsets.
      const lineRange=isRevision(start)&&start>0&&isRevision(end)&&end>=start&&end<=0xffff_ffff;
      const citationLocation=lineRange?`${hit.file_path}:${start}–${end}`:hit.file_path;
      const inconsistentRange=rust&&lineRange&&!rustCitationTextMatchesRange(hit.content,end-start+1);
      const excerptNotice=returnedExcerptNotice(hit.content,english);
      const indexedSymbol=typeof hit.symbol==='string'&&hit.symbol.trim()?hit.symbol:undefined;
      // The envelope does not validate individual citation source lists. Keep
      // actual labels, without inventing provenance or hiding valid evidence.
      const reportedSources:unknown=hit.sources;
      const sourceLabels=Array.isArray(reportedSources)?reportedSources.filter((source):source is string=>typeof source==='string'&&Boolean(source.trim())):[];
      const incompleteSources=!Array.isArray(reportedSources)||sourceLabels.length===0||sourceLabels.length!==reportedSources.length;
      return <details key={`${hit.file_path}:${lineRange?start:'unknown'}:${index}`} open={index===0}>
        <summary>{citationLocation}
          {indexedSymbol&&<small>{language==='en-US'?`Indexed symbol or section: ${indexedSymbol}`:`索引符号或章节：${indexedSymbol}`}</small>}
          <small>{(revision!==undefined?[...sourceLabels,evidenceRevisionLabel+' #'+revision]:sourceLabels).join(' · ')}</small>
          {incompleteSources&&<small>{language==='en-US'?'Citation source labels unavailable or incomplete.':'引文来源标签缺失或不完整。'}</small>}
          {incomplete&&<small>{language==='en-US'?'Citation metadata incomplete: index revision or file SHA-256 unavailable.':'引文元数据不完整：缺少有效的索引修订号或文件 SHA-256 摘要。'}</small>}
          {!lineRange&&<small>{language==='en-US'?'Source line range unavailable.':'无法确认原文行号。'}</small>}
          {inconsistentRange&&<small>{language==='en-US'?'Returned text does not match the reported source line range or exceeds 72 lines.':'返回文本的行数与报告的原文范围不一致，或超出 72 行。'}</small>}
        </summary>
        {excerptNotice&&<small>{excerptNotice}</small>}
        <pre>{hit.content}</pre>{showDigest&&<small>{hit.content_hash}</small>}
      </details>;
    })}</div></section>
    {remove&&<dialog className="context-remove" aria-labelledby="context-remove-title" ref={element=>{if(element&&!element.open)element.showModal();}} onCancel={()=>setRemove(null)}><h2 id="context-remove-title">{retryCleanup?t("重试删除剩余资源？"):t("删除这个语义资源包？")}</h2><p>{retryCleanup?t("资源已停用。确认后重试删除剩余文件；启动时不会自动清理。"):t("正在使用它的任务会受到保护；已加载的运行库需要重启后才能删除。")}</p><div className="context-actions"><button type="button" className="secondary-button" autoFocus onClick={()=>setRemove(null)}>{t("取消")}</button><button type="button" className="primary-button" onClick={()=>{const digest=remove;setRemove(null);void execute('removeSemanticResources',{manifestSha256:digest,confirmed:true,expectedRevision:resources?.revision});}}>{t("确认删除")}</button></div></dialog>}
    <ProjectMemory key={'memory:'+projectRoot} projectRoot={projectRoot}/>
    <LspManager key={projectRoot} projectRoot={projectRoot}/>
  </div>;
}
