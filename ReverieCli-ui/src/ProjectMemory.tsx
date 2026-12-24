import {useEffect,useId,useMemo,useRef,useState} from 'react';
import {createPortal} from 'react-dom';
import type {CoreResponse} from './core-protocol';
import {useDialogFocus} from './dialog-focus';
import {useI18n} from './i18n';
import {selectedCorrection} from './project-memory-correction-history';
import {incompleteLegacyJsonNotice} from './legacy-json-receipt';
import {MemoryOperationReceiptSummary} from './MemoryOperationReceiptSummary';

const NATIVE_MEMORY_PAGE_SIZE=50;
type MemoryItem=Record<string,unknown>&{id:string};
type ProjectMemoryRead=CoreResponse<'getMemoryManagement'>['memory'];
type ObservedMemoryStore={available:boolean;revision:number};
function observedMemoryStore(memory:ProjectMemoryRead):ObservedMemoryStore|null {
  const available=memory.native_available,snapshot=diagnosticRecord(memory.snapshot),revision=snapshot?.native_revision;
  if(typeof available!=='boolean'||typeof revision!=='number'||!Number.isSafeInteger(revision)||revision<0
      ||!Array.isArray(snapshot?.native_items)||!available&&(revision!==0||snapshot.native_items.length!==0))return null;
  if(!available){
    const events=diagnosticRecord(snapshot.linked_events),links=snapshot.retained_event_links;
    if(Object.hasOwn(snapshot,'linked_events')&&(!events||Object.keys(events).length!==0)
        ||Object.hasOwn(snapshot,'retained_event_links')&&(!Array.isArray(links)||links.length!==0))return null;
  }
  return {available,revision};
}
function diagnosticRecord(value:unknown):Record<string,unknown>|null {
  return value!==null&&typeof value==='object'&&!Array.isArray(value)?value as Record<string,unknown>:null;
}
function positivelyUnsupportedSqlite(value:unknown) {
  const source=diagnosticRecord(value),schema=source?.schema_version;
  // The native reader records this version before rejecting it, without claiming the rows are readable.
  // Multiple issues may signal an independent source problem; preserve their existing fallback.
  return source?.present===true&&source.ownership==='unreadable'
    &&typeof schema==='number'&&Number.isSafeInteger(schema)&&schema>=0&&schema!==2
    &&Array.isArray(source.issues)&&source.issues.length===1
    &&typeof source.issues[0]==='string'&&source.issues[0].trim().length>0;
}
type LegacyReadSummary={kind:'absent'}|{kind:'verified';count:number};
function legacyReadSummary(value:unknown):LegacyReadSummary|null {
  const legacy=diagnosticRecord(value),diagnostic=diagnosticRecord(legacy?.diagnostic);
  const records=legacy?.records,count=diagnostic?.record_count;
  // The management snapshot separates the diagnostic count and the returned rows.
  // Confirm an ordinary display count only if both agree; keep partial data raw.
  if(!diagnostic||!Array.isArray(records)||typeof count!=='number'||!Number.isSafeInteger(count)||count<0
    ||count!==records.length||!Array.isArray(diagnostic.issues)||diagnostic.issues.length!==0)return null;
  if(diagnostic.present===false&&diagnostic.ownership==='absent'&&count===0)return {kind:'absent'};
  if(diagnostic.present!==true||diagnostic.ownership!=='verified')return null;
  const ids=new Set<string>();
  for(const record of records) {
    const id=diagnosticRecord(record)?.id;
    if(typeof id!=='string'||!id.trim()||ids.has(id))return null;
    ids.add(id);
  }
  return {kind:'verified',count};
}
function hasReportedDualLegacySources(value:unknown) {
  const source=diagnosticRecord(value),issues=source?.issues;
  // The fixed legacy reader reports this issue only after both paths were found.
  // A plain list of both configured paths is not evidence that both exist.
  return source?.present===true
    &&(source.ownership==='unknown'||source.ownership==='unreadable'||source.ownership==='conflict')
    &&typeof source.database_path==='string'&&source.database_path.trim().length>0
    &&typeof source.json_path==='string'&&source.json_path.trim().length>0
    &&Array.isArray(issues)&&issues.every(issue=>typeof issue==='string'&&issue.trim().length>0)
    &&issues.includes('Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.');
}
function hasCompleteOwnerEvidence(value:unknown,projectRoot:string) {
  if(!Array.isArray(value)||value.length===0)return false;
  const evidence=value.map(diagnosticRecord),owner=evidence[0]?.workspace_id;
  return typeof owner==='string'&&/^[0-9a-f]{16}$/i.test(owner)&&evidence.every(entry=>entry?.workspace_id===owner&&(
    entry.source==='project_metadata.json'&&entry.project_path===projectRoot
    ||entry.source==='memory.payload.metadata.workspace_id'&&entry.project_path===undefined
  ));
}
type Review=
  |{kind:'correct';memoryId:string;expectedNativeRevision:number;content:string;tags:string[];original:MemoryItem}
  |{kind:'delete';memoryId:string;expectedNativeRevision:number;hard:boolean;original:MemoryItem}
  |{kind:'import';sourceDigest:string;plan:Record<string,unknown>};
const labels={correct:'修正',delete:'删除',import:'导入'};

function selectCopyFallback(event:import('react').KeyboardEvent<HTMLPreElement>) {
  if (event.nativeEvent.isComposing||!(event.ctrlKey||event.metaKey)||event.altKey||event.shiftKey||event.key.toLowerCase()!=='a')return;
  const selection=event.currentTarget.ownerDocument.getSelection();
  if(!selection)return;
  const range=event.currentTarget.ownerDocument.createRange();
  range.selectNodeContents(event.currentTarget);
  selection.removeAllRanges();
  selection.addRange(range);
  event.preventDefault();
}
function creationTime(value:unknown):string|null {
  if(typeof value!=='string'||!/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/.test(value))return null;
  const clock=value.slice(0,19), parsed=Date.parse(clock+'Z');
  if(!Number.isFinite(parsed)||new Date(parsed).toISOString().slice(0,19)!==clock)return null;
  // Date is used only to check the calendar; the exact native string stays intact.
  return value;
}

function NativeMemoryRowObservations({item}:{item:MemoryItem}) {
  const {t,language}=useI18n(),english=language==='en-US';
  const createdAt=creationTime(item.created_at),updatedAt=creationTime(item.updated_at),lastAccessedAt=creationTime(item.last_accessed_at);
  const count=item.access_count;
  const accessCount=typeof count==='number'&&Number.isSafeInteger(count)&&count>=0?count:null;
  const accessFieldsReturned=Object.hasOwn(item,'access_count')||Object.hasOwn(item,'last_accessed_at');
  // The native access fields are stored observations, not total recalls or
  // reads of this panel. A zero count plus a stored access date is ambiguous.
  return <>
    {createdAt&&<p><span>{t('已创建')}</span> <time dateTime={createdAt}>{createdAt}</time></p>}
    {updatedAt&&<p><span>{t('已更新')}</span> <time dateTime={updatedAt}>{updatedAt}</time></p>}
    {!accessFieldsReturned?<p>{english?'No access observations were returned.':'本次未返回访问记录信息。'}</p>
      :accessCount===0&&lastAccessedAt?<p>{english?'The recorded access count and last access time disagree. See the raw record.':'已记录访问次数与上次访问时间不一致，请查看原始记录。'}</p>
      :<>
        <p>{accessCount===null?(english?'Recorded accesses: unconfirmed.':'已记录访问次数：未确认。')
          :english?'Recorded accesses: '+accessCount:'已记录访问次数：'+accessCount}</p>
        {lastAccessedAt?<p><span>{english?'Last recorded access':'上次记录访问'}</span> <time dateTime={lastAccessedAt}>{lastAccessedAt}</time></p>
          :accessCount===0&&item.last_accessed_at===''?<p>{english?'No last access time was recorded.':'尚未记录上次访问时间。'}</p>
          :<p>{english?'Last recorded access time could not be confirmed.':'上次记录访问时间未确认。'}</p>}
      </>}
  </>;
}

function rawOffset(text:string,offset:number) {
  let raw=0,visible=0;
  while(raw<text.length&&visible<offset){raw+=text[raw]==='\r'&&text[raw+1]==='\n'?2:1;visible++;}
  return raw;
}
function editedContent(previous:string,next:string) {
  const displayed=previous.replace(/\r\n?/g,'\n');let start=0,oldEnd=displayed.length,newEnd=next.length;
  while(start<oldEnd&&start<newEnd&&displayed[start]===next[start])start++;
  while(oldEnd>start&&newEnd>start&&displayed[oldEnd-1]===next[newEnd-1]){oldEnd--;newEnd--;}
  return previous.slice(0,rawOffset(previous,start))+next.slice(start,newEnd)+previous.slice(rawOffset(previous,oldEnd));
}
function MemoryReview({projectRoot,review,cancel,confirm}:{projectRoot:string;review:Review;cancel:()=>void;confirm:()=>void}) {
  const {t}=useI18n(),ref=useRef<HTMLDivElement>(null);useDialogFocus(ref,cancel);
  return createPortal(<div className="modal-backdrop"><div ref={ref} className="form-modal memory-review" role="dialog" aria-modal="true" aria-labelledby="memory-review-title" tabIndex={-1}>
    <h2 id="memory-review-title">{t('审阅'+labels[review.kind])}</h2>
    <p>{t('请核对完整项目、版本与提案。只有明确确认才会提交。')}</p>
    <pre aria-label={t('确认提案')}>{JSON.stringify({projectRoot,...review},null,2)}</pre>
    <div className="context-actions"><button type="button" className="secondary-button" autoFocus onClick={cancel}>{t('取消')}</button><button type="button" className="primary-button" onClick={confirm}>{t('确认'+labels[review.kind])}</button></div>
  </div></div>,document.body);
}

export function ProjectMemory({projectRoot}:{projectRoot:string}) {
  return <ProjectMemoryForRoot key={projectRoot} projectRoot={projectRoot}/>;
}

function RawMemorySnapshot({snapshot}:{snapshot:Record<string,unknown>}) {
  const {t,language}=useI18n();
  const large=useMemo(()=>{
    const legacy=diagnosticRecord(snapshot.legacy),events=diagnosticRecord(snapshot.linked_events);
    return [snapshot.native_items,legacy?.records,snapshot.retained_event_links].some(rows=>Array.isArray(rows)&&rows.length>NATIVE_MEMORY_PAGE_SIZE)
      ||(events!==null&&Object.keys(events).length>NATIVE_MEMORY_PAGE_SIZE);
  },[snapshot]);
  // One local disclosure per successful read. Cache the full serialized evidence
  // after first expansion; page changes never repeat serialization or request data.
  const [view,setView]=useState(()=>({open:!large,seen:!large}));
  const raw=useMemo(()=>view.seen?JSON.stringify(snapshot,null,2):null,[snapshot,view.seen]);
  return <details open={view.open} onToggle={event=>{
    const open=event.currentTarget.open;
    setView(current=>current.open===open?current:{open,seen:current.seen||open});
  }}><summary>{t('原始记忆快照')}{large&&!view.open&&<span>{language==='en-US'?' (expand to view full snapshot)':'（展开查看完整快照）'}</span>}</summary>
    {view.open&&raw!==null&&<pre aria-label={t('原始记忆快照')}>{raw}</pre>}
  </details>;
}
function ProjectMemoryForRoot({projectRoot}:{projectRoot:string}) {
  const {t,language}=useI18n();
  const draftKeyboardHint=useId(),resetReadHint=useId();
  const readButton=useRef<HTMLButtonElement>(null),resetReadButton=useRef<HTMLButtonElement>(null);
  const resetReadFocusOrigin=useRef<HTMLButtonElement|null>(null);
  const [memory,setMemory]=useState<ProjectMemoryRead|null>(null);
  const [memoryReadId,setMemoryReadId]=useState('');
  const [nativePage,setNativePage]=useState(0);
  const confirmedMutationFloor=useRef<number|null>(null);
  const [resetObservation,setResetObservation]=useState<ObservedMemoryStore|null>(null);
  const [correctionId,setCorrectionId]=useState<string|null>(null);
  const [importPreview,setImportPreview]=useState<{plan:Record<string,unknown>;nativeAvailable:boolean;writePolicy:'allowed'|'denied'|'legacy'|'unknown'}|null>(null),[review,setReview]=useState<Review|null>(null);
  const plan=importPreview?.plan??null;
  const mayReviewImport=importPreview?.writePolicy==='allowed'||importPreview?.writePolicy==='legacy';
  const [editor,setEditor]=useState<{kind:'correct'|'delete';item:MemoryItem;revision:number;content:string;tags:string;hard:boolean}|null>(null);
  const [failedCorrection,setFailedCorrection]=useState<{memoryId:string;content:string;tagText:string}|null>(null);
  const [draftClipboard,setDraftClipboard]=useState<'copied'|'failed'|null>(null);
  const draftCopyAttempt=useRef(0);
  function updateFailedCorrection(draft:typeof failedCorrection) {
    draftCopyAttempt.current++;
    setDraftClipboard(null);
    setFailedCorrection(draft);
  }
  const [receipt,setReceipt]=useState<unknown>(null),[notice,setNotice]=useState(''),[needsRead,setNeedsRead]=useState(false);
  const [operation,setOperation]=useState(''),[kind,setKind]=useState<'read'|'preview'|'mutation'>('read');
  const [stopping,setStopping]=useState(false),[error,setError]=useState(''),[readStopError,setReadStopError]=useState('');
  const active=useRef(''),alive=useRef(true);
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;};},[]);
  useEffect(()=>{
    const origin=resetReadFocusOrigin.current;
    if(operation||!origin)return;
    resetReadFocusOrigin.current=null;
    // Restore focus abandoned by the read, but don't reclaim it from another control.
    if(origin.ownerDocument.activeElement!==origin.ownerDocument.body)return;
    const next=resetReadButton.current??readButton.current;
    if(next?.isConnected&&!next.disabled)next.focus();
  });
  async function execute<T extends {operation_id:string;memory:{project_root:string}}>(operationKind:typeof kind,request:(id:string)=>Promise<T>,apply:(response:T)=>void,onFailure?:()=>void) {
    if(active.current)return;
    const operationId=crypto.randomUUID();active.current=operationId;setCorrectionId(null);
    setOperation(operationId);setKind(operationKind);setStopping(false);setReadStopError('');setError('');setNotice('');setReceipt(null);setEditor(null);setReview(null);
    try{
      const response=await request(operationId);
      if(!alive.current||active.current!==operationId)return;
      if(response.memory.project_root!==projectRoot)throw Error(t('内核返回了其他项目的记忆快照。'));
      if(response.operation_id!==operationId)throw Error(t('内核返回了其他操作的记忆结果。'));
      apply(response);
    }catch(failure){if(alive.current&&active.current===operationId){setError(failure instanceof Error?failure.message:String(failure));if(operationKind==='mutation'){setMemory(null);setImportPreview(null);setNeedsRead(true);onFailure?.();}}}
    finally{if(alive.current&&active.current===operationId){active.current='';setOperation('');setStopping(false);setReadStopError('');}}
  }
  async function read(reconcile?:ObservedMemoryStore) {
    if(active.current)return;setNativePage(0);setMemory(null);setImportPreview(null);
    await execute('read',operationId=>window.reverie.request('getMemoryManagement',{projectRoot,operationId}),response=>{
      const floor=confirmedMutationFloor.current;
      if(floor!==null){
        const observed=observedMemoryStore(response.memory);
        if(!observed||!observed.available||observed.revision<floor){
          // The wire has no stable storage generation. Only an explicit reset
          // assertion and a fresh, matching read can release this mounted floor.
          if(observed&&reconcile&&observed.available===reconcile.available&&observed.revision===reconcile.revision){
            confirmedMutationFloor.current=null;
          }else{
            setResetObservation(observed);setNeedsRead(true);
            const mismatch=!observed
              ?(language==='en-US'?'Could not verify this read against the confirmed memory operation. Read again.':'无法核实本次读取与已确认的记忆操作。请重新读取。')
              :!observed.available
              ?(language==='en-US'?'The native memory store was not found, so the confirmed operation could not be checked.':'本次未找到原生记忆库，无法核对已确认的记忆操作。')
              :(language==='en-US'?'The memory revision read is older than the confirmed operation ('+observed.revision+' < '+floor+').':'本次读取的记忆版本早于已确认的操作（'+observed.revision+' < '+floor+'）。');
            setError(mismatch);
            return;
          }
        }
      }
      if(!diagnosticRecord(response.memory.snapshot))throw Error(language==='en-US'
        ?'The memory snapshot has an invalid format. Read it again.':'本次记忆快照格式不正确，请重新读取。');
      setResetObservation(null);setMemoryReadId(response.operation_id);setMemory(response.memory);setNeedsRead(false);
    });
  }
  async function preview() {
    if(active.current)return;setImportPreview(null);
    await execute('preview',operationId=>window.reverie.request('previewLegacyMemoryImport',{projectRoot,operationId}),response=>{
      if(!diagnosticRecord(response.memory.plan))throw Error(language==='en-US'
        ?'The legacy import preview has an invalid format. Preview it again.':'旧库导入预览格式不正确，请重新预览。');
      setImportPreview({
        plan:response.memory.plan,nativeAvailable:response.memory.native_available,
        writePolicy:!Object.hasOwn(response.memory,'write_allowed')?'legacy'
          :response.memory.write_allowed===true?'allowed':response.memory.write_allowed===false?'denied':'unknown'
      });
    });
  }
  async function mutate(proposal:Review) {
    if(proposal.kind==='import'&&(!mayReviewImport||plan!==proposal.plan))return;
    if(proposal.kind!=='import'&&!isCurrentUniqueItem(proposal.original,proposal.expectedNativeRevision))return;
    const correctionDraft=proposal.kind==='correct'?{
      memoryId:proposal.memoryId,content:proposal.content,
      tagText:editor?.kind==='correct'&&editor.item.id===proposal.memoryId?editor.tags:JSON.stringify(proposal.tags)
    }:null;
    await execute('mutation',async operationId=>{
      const common={projectRoot,operationId,confirmed:true as const};
      if(proposal.kind==='correct')return window.reverie.request('correctMemory',{...common,memoryId:proposal.memoryId,expectedNativeRevision:proposal.expectedNativeRevision,content:proposal.content,tags:proposal.tags});
      if(proposal.kind==='delete')return window.reverie.request('deleteMemory',{...common,memoryId:proposal.memoryId,expectedNativeRevision:proposal.expectedNativeRevision,hard:proposal.hard});
      return window.reverie.request('importLegacyMemory',{...common,sourceDigest:proposal.sourceDigest});
    },response=>{
      const result=response.memory;
      const unconfirmed=()=>Error(language==='en-US'?'Could not confirm the memory operation result. Read the project memory again to check.':'无法确认记忆操作结果。请重新读取核对。');
      const verifyRevision=(actual:unknown,expected:number)=>{
        // The native CAS commits exactly one new revision for a change, or keeps the reviewed revision.
        if(typeof actual!=='number'||!Number.isSafeInteger(actual)||actual!==expected)throw unconfirmed();
      };
      if(proposal.kind==='correct'){
        if(!('changed'in result)||typeof result.changed!=='boolean')throw Error(t('内核记忆回执不完整。'));
        const replacement=diagnosticRecord(result.item);
        if(result.changed?(!replacement||typeof replacement.id!=='string'||!replacement.id.trim()
          ||replacement.id===proposal.memoryId):result.item!=null)throw unconfirmed();
        verifyRevision(result.native_revision,proposal.expectedNativeRevision+(result.changed?1:0));
        if(result.changed)confirmedMutationFloor.current=proposal.expectedNativeRevision+1;
        setNotice(t(result.changed?'记忆修正已提交。':'内核没有修改该记忆。'));
        if(result.changed&&failedCorrection?.memoryId===proposal.memoryId)updateFailedCorrection(null);
      }else if(proposal.kind==='delete'){
        if(!('deleted'in result)||typeof result.deleted!=='boolean')throw Error(t('内核记忆回执不完整。'));
        if((result.deleted||Object.hasOwn(result,'hard'))&&result.hard!==proposal.hard)throw unconfirmed();
        // A repeated soft delete of a reviewed deleted record returns true without committing again.
        const alreadySoftDeleted=!proposal.hard&&proposal.original.status==='deleted';
        if(alreadySoftDeleted&&!result.deleted)throw unconfirmed();
        const committed=result.deleted&&!alreadySoftDeleted;
        verifyRevision(result.native_revision,proposal.expectedNativeRevision+(committed?1:0));
        if(committed)confirmedMutationFloor.current=proposal.expectedNativeRevision+1;
        setNotice(t(committed?'记忆删除已提交。':'内核没有修改该记忆。'));
      }else{
        const receipt='receipt'in result?result.receipt:null;
        const nativeRevision=result.native_revision;
        // The native import binds the receipt to the reviewed source and echoes its revision.
        if(!receipt||typeof receipt!=='object'||Array.isArray(receipt)
          ||receipt.source_digest!==proposal.sourceDigest
          ||typeof receipt.imported!=='number'||!Number.isSafeInteger(receipt.imported)||receipt.imported<0
          ||typeof nativeRevision!=='number'||!Number.isSafeInteger(nativeRevision)||nativeRevision<0
          ||receipt.revision!==nativeRevision
          ||Object.hasOwn(proposal.plan,'would_import')&&receipt.imported!==proposal.plan.would_import)throw unconfirmed();
        confirmedMutationFloor.current=Math.max(confirmedMutationFloor.current??0,nativeRevision);
        setNotice(t('旧库导入已提交。'));
      }
      setReceipt(result);setMemory(null);setImportPreview(null);setNeedsRead(true);
    },()=>{if(correctionDraft)updateFailedCorrection(correctionDraft);});
  }
  async function copyDraft(text:string) {
    const attempt=++draftCopyAttempt.current;
    setDraftClipboard(null);
    try{await navigator.clipboard.writeText(text);if(alive.current&&draftCopyAttempt.current===attempt)setDraftClipboard('copied');}
    catch{if(alive.current&&draftCopyAttempt.current===attempt)setDraftClipboard('failed');}
  }
  async function stop() {
    const operationId=active.current;if(!operationId||stopping)return;
    setStopping(true);setReadStopError('');
    try{await window.reverie.request('stopContextOperation',{projectRoot,operationId});}
    catch(failure){if(alive.current&&active.current===operationId){
      const detail=failure instanceof Error?failure.message:String(failure);
      setReadStopError(detail);
      setStopping(false);
    }}
  }
  function reviewEditor() {
    if(!editor||!isCurrentUniqueItem(editor.item,editor.revision))return;setError('');
    if(editor.kind==='delete'){setReview({kind:'delete',memoryId:editor.item.id,expectedNativeRevision:editor.revision,hard:editor.hard,original:editor.item});return;}
    try{
      const tags:unknown=JSON.parse(editor.tags);if(!Array.isArray(tags)||!tags.every(tag=>typeof tag==='string'))throw Error();
      setReview({kind:'correct',memoryId:editor.item.id,expectedNativeRevision:editor.revision,content:editor.content,tags,original:editor.item});
    }catch{setError(t('标签必须是 JSON 字符串数组。'));}
  }
  const revision=memory?.snapshot.native_revision,validRevision=typeof revision==='number'&&Number.isSafeInteger(revision)&&revision>=0;
  const nativeRows=memory?.snapshot.native_items;
  // The manual read returns a new snapshot. Page navigation must not rescan
  // the whole store to validate the same IDs before slicing the next page.
  const uniqueItems=useMemo(()=>{
    const items=Array.isArray(nativeRows)?nativeRows.filter((item):item is MemoryItem=>!!item&&typeof item==='object'&&typeof item.id==='string'&&item.id.length>0):[];
    const countsById=new Map<string,number>();
    for(const item of items)countsById.set(item.id,(countsById.get(item.id)??0)+1);
    // An ambiguous ID remains raw evidence, never an individually actionable row.
    return items.filter(item=>countsById.get(item.id)===1);
  },[nativeRows]);
  // Page the display only after global ID validation. The complete snapshot,
  // raw evidence and all existing operation ownership checks remain intact.
  const lastNativePage=Math.max(0,Math.ceil(uniqueItems.length/NATIVE_MEMORY_PAGE_SIZE)-1);
  const displayedNativePage=Math.min(nativePage,lastNativePage);
  const firstNativeRow=displayedNativePage*NATIVE_MEMORY_PAGE_SIZE;
  const visibleNativeItems=uniqueItems.slice(firstNativeRow,firstNativeRow+NATIVE_MEMORY_PAGE_SIZE);
  const nativePagerBusy=!!operation||!!editor||!!review;
  function changeNativePage(next:number) {
    if(active.current||nativePagerBusy||next===displayedNativePage||next<0||next>lastNativePage)return;
    setCorrectionId(null);
    setNativePage(next);
  }
  const inventoryConfirmed=validRevision&&Array.isArray(memory?.snapshot.native_items)
    &&uniqueItems.length===memory.snapshot.native_items.length;
  function isCurrentUniqueItem(item:MemoryItem,expectedRevision:number) {
    return memory?.native_available===true&&validRevision&&revision===expectedRevision&&uniqueItems.includes(item);
  }
  const correction=memory&&correctionId&&!operation
    ?selectedCorrection({type:'memory.management',memory},projectRoot,correctionId):null;
  const legacy=memory?.snapshot.legacy;
  const legacyDiagnostic=legacy&&typeof legacy==='object'&&'diagnostic' in legacy?legacy.diagnostic:null;
  // Native revision/rows share a read transaction, but the external legacy
  // inspection is separate. Stored-form evidence does not undo persisted redaction.
  const nativeProvenanceText=memory?.native_available===true
    ?(Array.isArray(memory.snapshot.native_items)&&memory.snapshot.native_payloads_returned_as_stored===true
      &&memory.snapshot.native_model_projection_applied===false
      ?(language==='en-US'?'Native records are returned as stored, without model projection. Redactions already present in storage are not undone.':'原生记录按存储形式返回，未应用模型投影；已存储的脱敏内容不会被还原。')
      :(language==='en-US'?'Could not confirm that native records were returned as stored without model projection. See the raw snapshot.':'无法确认本次原生记录是否按存储形式返回且未应用模型投影。请查看原始快照。'))
    :null;
  const legacyTimingText=memory?.native_available===true&&validRevision
    &&diagnosticRecord(legacyDiagnostic)!==null&&Array.isArray(diagnosticRecord(legacy)?.records)
    ?(language==='en-US'?'The native revision applies only to the native memory store. Legacy-source checks are separate from the native read transaction.':'原生版本号只对应原生记忆库；旧库检查独立进行，不属于同一次读取事务。')
    :null;
  const legacySummary=legacyReadSummary(legacy);
  const legacySummaryText=legacySummary?.kind==='absent'?(language==='en-US'?'No legacy memory source was detected.':'未检测到旧记忆库来源。')
    :legacySummary?.kind==='verified'?(legacySummary.count===0
      ?(language==='en-US'?'A legacy memory store was confirmed, but no records were returned.':'已确认旧记忆库存在，本次未返回记录。')
      :(language==='en-US'?'A legacy memory store was confirmed; '+legacySummary.count+' legacy records were returned.':'已确认旧记忆库存在，本次返回 '+legacySummary.count+' 条旧库记录。'))
    :null;
  const legacyReadIssue=legacyDiagnostic&&typeof legacyDiagnostic==='object'&&!Array.isArray(legacyDiagnostic)
    &&'present'in legacyDiagnostic&&legacyDiagnostic.present===true&&'ownership'in legacyDiagnostic
    ?legacyDiagnostic.ownership:null;
  const unsupportedSqliteNotice=language==='en-US'
    ?'This version does not support the detected legacy SQLite schema. See diagnostics.'
    :'检测到当前版本不支持的旧版 SQLite 架构。请查看诊断。';
  const legacyIssues=diagnosticRecord(legacyDiagnostic)?.issues;
  const legacyReadNotice=legacyReadIssue==='unreadable'
    ?positivelyUnsupportedSqlite(legacyDiagnostic)?unsupportedSqliteNotice
      :incompleteLegacyJsonNotice(legacyDiagnostic,language)??(language==='en-US'?'The legacy memory store exists but could not be read.':'旧记忆库存在，但本次未能读取。')
    :legacyReadIssue==='conflict'
      ?(language==='en-US'?'Legacy memory ownership conflicts with the current project.':'旧记忆库归属与当前项目冲突。')
      :legacyReadIssue==='unknown'&&Array.isArray(legacyIssues)&&legacyIssues.length>0
        &&legacyIssues.every(issue=>typeof issue==='string'&&issue.trim())
        ?(language==='en-US'
          ?'A legacy memory store was detected, but its ownership or source could not be confirmed. See the raw diagnostics.'
          :'检测到旧记忆库，但未能确认其归属或来源。请查看原始诊断。')
        :null;
  // A genuinely absent native store has revision zero and an empty inventory.
  // Keep contradictory or incomplete replies visible as raw evidence, without claiming absence.
  const nativeAbsent=memory?.native_available===false&&observedMemoryStore(memory)?.available===false;
  const verifiedLegacyOnly=Boolean(nativeAbsent&&legacy&&typeof legacy==='object'
    &&'records' in legacy&&Array.isArray(legacy.records)&&legacy.records.length>0
    &&legacyDiagnostic&&typeof legacyDiagnostic==='object'
    &&'present' in legacyDiagnostic&&legacyDiagnostic.present===true
    &&'ownership' in legacyDiagnostic&&legacyDiagnostic.ownership==='verified'
    &&'issues' in legacyDiagnostic&&Array.isArray(legacyDiagnostic.issues)&&legacyDiagnostic.issues.length===0);
  const diagnostic=plan?.diagnostic,sourceDigest=diagnostic&&typeof diagnostic==='object'&&'source_digest'in diagnostic?diagnostic.source_digest:null;
  const legacySourceAbsent=Boolean(plan?.can_import===false&&diagnostic&&typeof diagnostic==='object'&&!Array.isArray(diagnostic)
    &&'present' in diagnostic&&diagnostic.present===false&&'ownership' in diagnostic&&diagnostic.ownership==='absent'
    &&'record_count' in diagnostic&&diagnostic.record_count===0&&'issues' in diagnostic&&Array.isArray(diagnostic.issues)&&diagnostic.issues.length===0);
  const legacySourceBlocked=Boolean(plan?.can_import===false&&diagnostic&&typeof diagnostic==='object'
    &&'present' in diagnostic&&diagnostic.present===true);
  const detectedLegacyRecordCount=diagnostic&&typeof diagnostic==='object'&&!Array.isArray(diagnostic)
    &&'present' in diagnostic&&diagnostic.present===true&&'record_count' in diagnostic
    &&(!('ownership' in diagnostic)||(diagnostic.ownership!=='unreadable'&&diagnostic.ownership!=='conflict'))
    &&(diagnostic.record_count!==0||('ownership' in diagnostic&&diagnostic.ownership==='verified'
      &&'issues' in diagnostic&&Array.isArray(diagnostic.issues)&&diagnostic.issues.length===0))?diagnostic.record_count:null;
  const writePolicy=importPreview?.writePolicy;
  const source=diagnosticRecord(diagnostic),conflicts=plan?.destination_conflicts,count=source?.record_count;
  // A verified archived JSON source has explicit null schema/revision, not missing provenance.
  const archivedJsonSource=source?.schema_version===null&&source.revision===null
    &&hasCompleteOwnerEvidence(source.owner_evidence,projectRoot);
  // The native preview checks both retained records and deletion markers.
  // A native destination, source count and returned conflict list must agree
  // before describing a particular destination conflict rather than a generic blocker.
  const verifiedDestinationConflict=legacySourceBlocked&&source&&(source.schema_version===2||archivedJsonSource)
    &&source.ownership==='verified'&&Array.isArray(source.issues)&&source.issues.length===0
    &&importPreview?.nativeAvailable===true&&typeof sourceDigest==='string'&&/^[0-9a-f]{64}$/i.test(sourceDigest)
    &&typeof count==='number'&&Number.isSafeInteger(count)&&count>0&&plan?.would_import===count
    &&Array.isArray(conflicts)&&conflicts.length>0&&conflicts.length<=count
    &&conflicts.every(id=>typeof id==='string'&&id.trim().length>0);
  const destinationConflictNotice=language==='en-US'
    ?'The destination reports a conflicting memory ID (an existing record or a deletion marker). Nothing was imported. See diagnostics.'
    :'目标库报告记忆 ID 冲突（可能为现有记录或删除标记）。本次未导入。请查看诊断。';
  const writeRestriction=writePolicy==='denied'?(language==='en-US'?' Project permissions also prevent writes.':'当前项目也不允许写入。'):'';
  const incompleteJsonNotice=legacySourceBlocked?incompleteLegacyJsonNotice(diagnostic,language):null;
  const previewNotice=legacySourceAbsent?null:verifiedDestinationConflict
    ?destinationConflictNotice+writeRestriction
    :legacySourceBlocked&&positivelyUnsupportedSqlite(diagnostic)
    ?unsupportedSqliteNotice+writeRestriction
    :incompleteJsonNotice?incompleteJsonNotice+writeRestriction
    :legacySourceBlocked
    ?writePolicy==='denied'?'检测到旧库，但当前不能导入。请查看诊断。当前项目也不允许写入。':'检测到旧库，但当前不能导入。请查看诊断。'
    :writePolicy==='denied'?'当前项目可预览旧库，但不允许写入。'
    :writePolicy==='legacy'?'旧内核未提供预览权限，确认时由内核检查。'
    :writePolicy==='unknown'?'无法确认写入权限，仅可预览旧库。':null;
  const dualLegacyNotice=language==='en-US'
    ?'The core reports that both legacy SQLite and JSON exist, but no import source has been selected. The returned records and count do not show that the two stores were compared or merged.'
    :'内核报告旧版 SQLite 与 JSON 同时存在，尚未确定导入来源。本次返回的记录与数量不代表两个旧库已比较或合并。';
  const previewProgress=language==='en-US'
    ?(stopping?'Stopping the legacy preview; waiting for the original request…':'Previewing legacy memory (read-only)…')
    :(stopping?'正在停止旧库预览，等待原请求结束…':'正在只读预览旧记忆库…');
  return <section className="context-section project-memory" aria-labelledby="project-memory-title">
    <div inert={!!review}>
      <h2 id="project-memory-title">{t('项目 MemoryOS 管理')}</h2>
      <p>{t('读取原始存储与来源证据；修正、删除和导入均需完整审阅与明确确认。')}</p><code>{projectRoot}</code>
      <div className="context-actions"><button ref={readButton} type="button" className="secondary-button" disabled={!!operation} onClick={()=>void read()}>{t('读取项目记忆')}</button><button type="button" className="secondary-button" disabled={!!operation} onClick={()=>void preview()}>{t('预览旧库导入')}</button>{operation&&<button type="button" className="secondary-button" disabled={stopping} onClick={()=>void stop()}>{kind==='preview'?(language==='en-US'?'Stop preview':'停止预览'):t(kind==='read'?'停止读取':'停止操作')}</button>}</div>
      {operation&&<p role="status">{kind==='preview'?previewProgress:t(kind==='read'?(stopping?'正在停止记忆读取，等待原请求结束…':'正在读取项目记忆…'):(stopping?'正在请求停止，等待原记忆操作结束…':'正在处理记忆操作…'))}</p>}
      {operation&&readStopError&&<p role="alert" className="context-notice error">{language==='en-US'
        ?'Could not confirm the stop request. Still waiting for the original request.':'无法确认停止请求；仍在等待原请求结束。'} {readStopError}</p>}
      {error&&<p role="alert" className="context-notice error">{error}</p>}{notice&&<p role="status">{notice}</p>}{needsRead&&!resetObservation&&<p>{t('请重新读取核对结果，不要自动重试。')}</p>}
      {resetObservation&&<div className="context-evidence"><p id={resetReadHint}>{language==='en-US'
        ?'Only use this option if you restored or reset this project’s memory store. It re-reads the store and does not change it.'
        :'仅在你确实恢复或重置过此项目的记忆库时使用。此操作只会重新读取，不会改动记忆。'}</p><button ref={resetReadButton} type="button" className="secondary-button" aria-describedby={resetReadHint} disabled={!!operation}
        onBlur={event=>{if(event.relatedTarget&&event.relatedTarget!==event.currentTarget.ownerDocument.body)resetReadFocusOrigin.current=null;}}
        onClick={event=>{
          const source=event.currentTarget;
          if(source.ownerDocument.activeElement===source)resetReadFocusOrigin.current=source;
          void read(resetObservation);
        }}>{language==='en-US'?'I restored or reset the memory store. Read again.':'我已恢复或重置记忆库，重新读取'}</button></div>}
      {memory&&<div className="context-evidence"><p>{memory.native_available===true?t('原生记忆库可用。'):memory.native_available===false?(nativeAbsent?t('原生记忆库尚不存在。'):language==='en-US'
        ?'Could not confirm whether the native memory store exists. See the raw memory snapshot.':'无法确认原生记忆库是否存在。请查看原始记忆快照。'):<>{language==='zh-CN'?'原生记忆库状态：':'Native memory store status: '}<span>{t('未知')}</span></>}</p><p>{t('原生版本')}：{memory.native_available===true&&validRevision?String(revision):'—'}</p>{nativeProvenanceText&&<p>{nativeProvenanceText}</p>}{legacySummaryText&&<p>{legacySummaryText}</p>}{legacyTimingText&&<p>{legacyTimingText}</p>}<RawMemorySnapshot key={memoryReadId} snapshot={memory.snapshot}/>
        {legacyReadNotice&&<p role="status" className="context-notice">{legacyReadNotice}</p>}
        {hasReportedDualLegacySources(legacyDiagnostic)&&<p className="context-notice">{dualLegacyNotice}</p>}
        {verifiedLegacyOnly&&<p role="status">{t('当前显示的是旧库快照，不是原生记忆。')}</p>}
        {memory.native_available===true&&!inventoryConfirmed&&<p role="status">{language==='en-US'?'The native memory list could not be confirmed.':'无法确认原生记忆列表。'}</p>}
        {memory.native_available===true&&inventoryConfirmed&&uniqueItems.length===0&&<p role="status">{Array.isArray(memory.snapshot.retained_event_links)&&memory.snapshot.retained_event_links.length>0
          ?(language==='en-US'?'No native memory records were returned. The retained event-link list in the snapshot is not empty; that alone does not confirm any historical content.':'本次未返回原生记忆条目。快照中的保留事件关联列表非空，但仅凭该列表不能确认历史内容。')
          :(language==='en-US'?'No native memory records were returned.':'本次未返回原生记忆条目。')}</p>}
        {lastNativePage>0&&<nav className="context-actions" aria-label={language==='en-US'?'Native memory pages':'原生记忆分页'}>
          <button type="button" className="secondary-button" disabled={nativePagerBusy} aria-disabled={nativePagerBusy||displayedNativePage===0} onClick={()=>changeNativePage(displayedNativePage-1)}>{t('上一页')}</button>
          <p aria-live="polite">{language==='en-US'
            ?'Returned identifiable native records '+(firstNativeRow+1)+'–'+(firstNativeRow+visibleNativeItems.length)+' of '+uniqueItems.length
            :'返回的可识别原生记录 '+(firstNativeRow+1)+'–'+(firstNativeRow+visibleNativeItems.length)+' / '+uniqueItems.length}</p>
          <button type="button" className="secondary-button" disabled={nativePagerBusy} aria-disabled={nativePagerBusy||displayedNativePage===lastNativePage} onClick={()=>changeNativePage(displayedNativePage+1)}>{t('下一页')}</button>
        </nav>}
        {visibleNativeItems.map(item=>{return <article key={item.id}><details><summary>{item.id} · {item.status==='active'||item.status==='deleted'||item.status==='superseded'?item.status:t('未知')} · {typeof item.version==='number'&&Number.isSafeInteger(item.version)&&item.version>0?String(item.version):t('未知')}</summary><NativeMemoryRowObservations item={item}/><pre>{JSON.stringify(item,null,2)}</pre></details><div className="context-actions">{(['correct','delete'] as const).map(action=><button key={action} type="button" className="secondary-button" aria-label={t(labels[action])+' '+item.id} disabled={!!operation||memory.native_available!==true||!validRevision||(action==='correct'&&item.status!=='active')||typeof item.content!=='string'||!Array.isArray(item.tags)||!item.tags.every(tag=>typeof tag==='string')} onClick={()=>{setEditor({kind:action,item,revision:revision as number,content:String(item.content),tags:JSON.stringify(item.tags),hard:false});setError('');}}>{t(labels[action])}</button>)}
          {item.scope==='project'&&item.status==='active'&&<button type="button" className="secondary-button" disabled={!!operation}
            aria-label={t('查看上次纠正')+' '+item.id} aria-expanded={correctionId===item.id&&!!correction}
            onClick={()=>setCorrectionId(current=>current===item.id?null:item.id)}>{t('查看上次纠正')}</button>}
        </div>{correctionId===item.id&&correction&&<section className="context-evidence" aria-label={t('查看上次纠正')}>
          {correction.status==='verified'?<>
            {correction.before.content===correction.after.content&&<p>{language==='en-US'?'The before and after text is identical.':'纠正前后正文相同。'}</p>}
            <p>{t('纠正前')} · v{correction.before.version}</p><pre>{correction.before.content}</pre>
            {correction.before.tags===null?<p>{language==='en-US'?'Tags before correction are unconfirmed.':'纠正前标签未确认。'}</p>:<>
              <p>{language==='en-US'?'Tags before correction (JSON)':'纠正前标签 JSON'}</p>
              <pre aria-label={language==='en-US'?'Tags before correction (JSON)':'纠正前标签 JSON'}>{JSON.stringify(correction.before.tags,null,2)}</pre>
            </>}
            <p>{t('纠正后')} · v{correction.after.version}</p><pre>{correction.after.content}</pre>
            {correction.after.tags===null?<p>{language==='en-US'?'Tags after correction are unconfirmed.':'纠正后标签未确认。'}</p>:<>
              <p>{language==='en-US'?'Tags after correction (JSON)':'纠正后标签 JSON'}</p>
              <pre aria-label={language==='en-US'?'Tags after correction (JSON)':'纠正后标签 JSON'}>{JSON.stringify(correction.after.tags,null,2)}</pre>
            </>}
            <p>{t('生效时间')} <time dateTime={correction.effectiveAt}>{correction.effectiveAt}</time></p>
            <p>{t('纠正证据')} · <time dateTime={correction.evidence.timestamp}>{correction.evidence.timestamp}</time></p>
          </>:<p>{t(correction.status==='none'?'这条记忆没有纠正记录。':'无法核实上次纠正。')}</p>}
        </section>}</article>})}
      </div>}
      {failedCorrection&&<section className="context-evidence" aria-label={t('未确认保存的草稿')}>
        <h3>{t('未确认保存的草稿')}</h3><code>{failedCorrection.memoryId}</code>
        <p>{t('仅可复制，不会自动提交。')}</p>
        <p>{t('替换正文')}</p>
        <pre role="region" aria-label={t('替换正文')} aria-describedby={draftClipboard==='failed'?draftKeyboardHint:undefined} tabIndex={draftClipboard==='failed'?0:undefined} onKeyDown={draftClipboard==='failed'?selectCopyFallback:undefined}>{failedCorrection.content}</pre>
        <button type="button" className="secondary-button" onClick={()=>void copyDraft(failedCorrection.content)}>{t('复制')} · {t('替换正文')}</button>
        <p>{t('标签 JSON')}</p>
        <pre role="region" aria-label={t('标签 JSON')} aria-describedby={draftClipboard==='failed'?draftKeyboardHint:undefined} tabIndex={draftClipboard==='failed'?0:undefined} onKeyDown={draftClipboard==='failed'?selectCopyFallback:undefined}>{failedCorrection.tagText}</pre>
        <div className="context-actions">
          <button type="button" className="secondary-button" onClick={()=>void copyDraft(failedCorrection.tagText)}>{t('复制')} · {t('标签 JSON')}</button>
          <button type="button" className="secondary-button" onClick={()=>updateFailedCorrection(null)}>{t('关闭')}</button>
        </div>
        {draftClipboard&&<p role="status">
          <span>{t(draftClipboard==='copied'?'已复制':'无法复制草稿，请选择文本后手动复制。')}</span>
          {draftClipboard==='failed'&&<> <span id={draftKeyboardHint}>{language==='zh-CN'
            ?'按 Tab 聚焦正文或标签，再按 Ctrl（Mac 上为 ⌘）+A 选中。'
            :'Tab to the draft text or tags, then press Ctrl+A (⌘+A on Mac) to select it.'}</span></>}
        </p>}
      </section>}
      {editor&&<div className="context-evidence"><code>{editor.item.id} · {String(editor.revision)}</code>{editor.kind==='correct'?<><label>{t('替换正文')}<textarea rows={5} value={editor.content} onChange={event=>setEditor({...editor,content:editedContent(editor.content,event.target.value)})} onPaste={event=>{
        if(!Array.from(event.clipboardData.types).includes('text/plain'))return;
        event.preventDefault();const input=event.currentTarget,start=rawOffset(editor.content,input.selectionStart),end=rawOffset(editor.content,input.selectionEnd),text=event.clipboardData.getData('text/plain'),prefix=editor.content.slice(0,start)+text;
        setEditor({...editor,content:prefix+editor.content.slice(end)});const cursor=prefix.replace(/\r\n?/g,'\n').length;requestAnimationFrame(()=>{if(input.isConnected)input.setSelectionRange(cursor,cursor);});
      }}/></label><label>{t('标签 JSON')}<input value={editor.tags} onChange={event=>setEditor({...editor,tags:event.target.value})}/></label></>:<><label><input type="checkbox" checked={editor.hard} onChange={event=>setEditor({...editor,hard:event.target.checked})}/>{t('硬删除')}</label><p>{t('硬删除不是安全擦除，不删除会话原文或来源事件。')}</p></>}<div className="context-actions"><button type="button" className="secondary-button" onClick={()=>setEditor(null)}>{t('取消')}</button><button type="button" className="primary-button" onClick={reviewEditor}>{t('审阅'+labels[editor.kind])}</button></div></div>}
      {plan&&<div className="context-evidence">
        <h3>{t('旧库预览摘要')}</h3>
        {legacySourceAbsent&&<p>{language==='en-US'?'No legacy memory source was detected.':'未检测到旧记忆库来源。'}</p>}
        {typeof detectedLegacyRecordCount==='number'&&Number.isSafeInteger(detectedLegacyRecordCount)&&detectedLegacyRecordCount>=0&&
          <p>{t('发现 {count} 条旧库记录。',{count:detectedLegacyRecordCount})}</p>}
        <pre aria-label={t('旧库导入计划')}>{JSON.stringify(plan,null,2)}</pre>
        {previewNotice&&<p role="status" className="context-notice">{t(previewNotice)}</p>}
        {legacySourceBlocked&&hasReportedDualLegacySources(diagnostic)&&<p className="context-notice">{dualLegacyNotice}</p>}
        {mayReviewImport&&plan.can_import===true&&typeof sourceDigest==='string'&&sourceDigest&&<button type="button" className="secondary-button" disabled={!!operation} onClick={()=>setReview({kind:'import',sourceDigest,plan})}>{t('审阅导入')}</button>}</div>}
      {receipt!==null&&<details className="context-evidence" open><summary>{t('记忆操作回执')}</summary><MemoryOperationReceiptSummary receipt={receipt}/><pre aria-label={t('记忆操作回执')}>{JSON.stringify(receipt,null,2)}</pre></details>}
    </div>
    {review&&<MemoryReview projectRoot={projectRoot} review={review} cancel={()=>setReview(null)} confirm={()=>{const proposal=review;setReview(null);void mutate(proposal);}}/>}
  </section>;
}
