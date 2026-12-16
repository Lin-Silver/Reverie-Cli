import {useEffect,useRef,useState} from 'react';
import {createPortal} from 'react-dom';
import type {CoreResponse} from './core-protocol';
import {useDialogFocus} from './dialog-focus';
import {useI18n} from './i18n';

type MemoryItem=Record<string,unknown>&{id:string};
type Review=
  |{kind:'correct';memoryId:string;expectedNativeRevision:number;content:string;tags:string[];original:MemoryItem}
  |{kind:'delete';memoryId:string;expectedNativeRevision:number;hard:boolean;original:MemoryItem}
  |{kind:'import';sourceDigest:string;plan:Record<string,unknown>};
const labels={correct:'修正',delete:'删除',import:'导入'};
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
  const {t}=useI18n();
  const [memory,setMemory]=useState<CoreResponse<'getMemoryManagement'>['memory']|null>(null);
  const [plan,setPlan]=useState<Record<string,unknown>|null>(null),[review,setReview]=useState<Review|null>(null);
  const [editor,setEditor]=useState<{kind:'correct'|'delete';item:MemoryItem;revision:number;content:string;tags:string;hard:boolean}|null>(null);
  const [receipt,setReceipt]=useState<unknown>(null),[notice,setNotice]=useState(''),[needsRead,setNeedsRead]=useState(false);
  const [operation,setOperation]=useState(''),[kind,setKind]=useState<'read'|'preview'|'mutation'>('read');
  const [stopping,setStopping]=useState(false),[error,setError]=useState('');
  const active=useRef(''),alive=useRef(true);
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;};},[]);
  async function execute<T extends {operation_id:string;memory:{project_root:string}}>(operationKind:typeof kind,request:(id:string)=>Promise<T>,apply:(response:T)=>void) {
    if(active.current)return;
    const operationId=crypto.randomUUID();active.current=operationId;
    setOperation(operationId);setKind(operationKind);setStopping(false);setError('');setNotice('');setReceipt(null);setEditor(null);setReview(null);
    try{
      const response=await request(operationId);
      if(!alive.current||active.current!==operationId)return;
      if(response.memory.project_root!==projectRoot)throw Error(t('内核返回了其他项目的记忆快照。'));
      if(response.operation_id!==operationId)throw Error(t('内核返回了其他操作的记忆结果。'));
      apply(response);
    }catch(failure){if(alive.current&&active.current===operationId){setError(failure instanceof Error?failure.message:String(failure));if(operationKind==='mutation'){setMemory(null);setPlan(null);setNeedsRead(true);}}}
    finally{if(alive.current&&active.current===operationId){active.current='';setOperation('');setStopping(false);}}
  }
  async function read() {
    if(active.current)return;setMemory(null);setPlan(null);
    await execute('read',operationId=>window.reverie.request('getMemoryManagement',{projectRoot,operationId}),response=>{setMemory(response.memory);setNeedsRead(false);});
  }
  async function preview() {
    if(active.current)return;setPlan(null);
    await execute('preview',operationId=>window.reverie.request('previewLegacyMemoryImport',{projectRoot,operationId}),response=>setPlan(response.memory.plan));
  }
  async function mutate(proposal:Review) {
    await execute('mutation',async operationId=>{
      const common={projectRoot,operationId,confirmed:true as const};
      if(proposal.kind==='correct')return window.reverie.request('correctMemory',{...common,memoryId:proposal.memoryId,expectedNativeRevision:proposal.expectedNativeRevision,content:proposal.content,tags:proposal.tags});
      if(proposal.kind==='delete')return window.reverie.request('deleteMemory',{...common,memoryId:proposal.memoryId,expectedNativeRevision:proposal.expectedNativeRevision,hard:proposal.hard});
      return window.reverie.request('importLegacyMemory',{...common,sourceDigest:proposal.sourceDigest});
    },response=>{
      const result=response.memory;
      if(proposal.kind==='correct'){
        if(!('changed'in result)||typeof result.changed!=='boolean')throw Error(t('内核记忆回执不完整。'));
        setNotice(t(result.changed?'记忆修正已提交。':'内核没有修改该记忆。'));
      }else if(proposal.kind==='delete'){
        if(!('deleted'in result)||typeof result.deleted!=='boolean')throw Error(t('内核记忆回执不完整。'));
        setNotice(t(result.deleted&&result.native_revision>proposal.expectedNativeRevision?'记忆删除已提交。':'内核没有修改该记忆。'));
      }else{
        if(!('receipt'in result)||!result.receipt)throw Error(t('内核记忆回执不完整。'));
        setNotice(t('旧库导入已提交。'));
      }
      setReceipt(result);setMemory(null);setPlan(null);setNeedsRead(true);
    });
  }
  async function stop() {
    const operationId=active.current;if(!operationId||stopping)return;
    setStopping(true);
    try{await window.reverie.request('stopContextOperation',{projectRoot,operationId});}
    catch(failure){if(alive.current&&active.current===operationId){setError(failure instanceof Error?failure.message:String(failure));setStopping(false);}}
  }
  function reviewEditor() {
    if(!editor)return;setError('');
    if(editor.kind==='delete'){setReview({kind:'delete',memoryId:editor.item.id,expectedNativeRevision:editor.revision,hard:editor.hard,original:editor.item});return;}
    try{
      const tags:unknown=JSON.parse(editor.tags);if(!Array.isArray(tags)||!tags.every(tag=>typeof tag==='string'))throw Error();
      setReview({kind:'correct',memoryId:editor.item.id,expectedNativeRevision:editor.revision,content:editor.content,tags,original:editor.item});
    }catch{setError(t('标签必须是 JSON 字符串数组。'));}
  }
  const revision=memory?.snapshot.native_revision,validRevision=typeof revision==='number'&&Number.isSafeInteger(revision)&&revision>=0;
  const items=Array.isArray(memory?.snapshot.native_items)?memory.snapshot.native_items.filter((item):item is MemoryItem=>!!item&&typeof item==='object'&&typeof item.id==='string'):[];
  const diagnostic=plan?.diagnostic,sourceDigest=diagnostic&&typeof diagnostic==='object'&&'source_digest'in diagnostic?diagnostic.source_digest:null;
  return <section className="context-section project-memory" aria-labelledby="project-memory-title">
    <div inert={!!review}>
      <h2 id="project-memory-title">{t('项目 MemoryOS 管理')}</h2>
      <p>{t('读取原始存储与来源证据；修正、删除和导入均需完整审阅与明确确认。')}</p><code>{projectRoot}</code>
      <div className="context-actions"><button type="button" className="secondary-button" disabled={!!operation} onClick={()=>void read()}>{t('读取项目记忆')}</button><button type="button" className="secondary-button" disabled={!!operation} onClick={()=>void preview()}>{t('预览旧库导入')}</button>{operation&&<button type="button" className="secondary-button" disabled={stopping} onClick={()=>void stop()}>{t(kind==='read'?'停止读取':'停止操作')}</button>}</div>
      {operation&&<p role="status">{t(kind==='read'?(stopping?'正在停止记忆读取，等待原请求结束…':'正在读取项目记忆…'):(stopping?'正在请求停止，等待原记忆操作结束…':'正在处理记忆操作…'))}</p>}
      {error&&<p role="alert" className="context-notice error">{error}</p>}{notice&&<p role="status">{notice}</p>}{needsRead&&<p>{t('请重新读取核对结果，不要自动重试。')}</p>}
      {memory&&<div className="context-evidence"><p>{t(memory.native_available?'原生记忆库可用。':'原生记忆库尚不存在。')}</p><p>{t('原生版本')}：{String(revision??'—')}</p><details open><summary>{t('原始记忆快照')}</summary><pre aria-label={t('原始记忆快照')}>{JSON.stringify(memory.snapshot,null,2)}</pre></details>
        {items.map(item=><article key={item.id}><details><summary>{item.id} · {String(item.status)} · {String(item.version)}</summary><pre>{JSON.stringify(item,null,2)}</pre></details><div className="context-actions">{(['correct','delete'] as const).map(action=><button key={action} type="button" className="secondary-button" aria-label={t(labels[action])+' '+item.id} disabled={!!operation||!memory.native_available||!validRevision||(action==='correct'&&item.status!=='active')||typeof item.content!=='string'||!Array.isArray(item.tags)||!item.tags.every(tag=>typeof tag==='string')} onClick={()=>{setEditor({kind:action,item,revision:revision as number,content:String(item.content),tags:JSON.stringify(item.tags),hard:false});setError('');}}>{t(labels[action])}</button>)}</div></article>)}
      </div>}
      {editor&&<div className="context-evidence"><code>{editor.item.id} · {String(editor.revision)}</code>{editor.kind==='correct'?<><label>{t('替换正文')}<textarea rows={5} value={editor.content} onChange={event=>setEditor({...editor,content:editedContent(editor.content,event.target.value)})} onPaste={event=>{
        if(!Array.from(event.clipboardData.types).includes('text/plain'))return;
        event.preventDefault();const input=event.currentTarget,start=rawOffset(editor.content,input.selectionStart),end=rawOffset(editor.content,input.selectionEnd),text=event.clipboardData.getData('text/plain'),prefix=editor.content.slice(0,start)+text;
        setEditor({...editor,content:prefix+editor.content.slice(end)});const cursor=prefix.replace(/\r\n?/g,'\n').length;requestAnimationFrame(()=>{if(input.isConnected)input.setSelectionRange(cursor,cursor);});
      }}/></label><label>{t('标签 JSON')}<input value={editor.tags} onChange={event=>setEditor({...editor,tags:event.target.value})}/></label></>:<><label><input type="checkbox" checked={editor.hard} onChange={event=>setEditor({...editor,hard:event.target.checked})}/>{t('硬删除')}</label><p>{t('硬删除不是安全擦除，不删除会话原文或来源事件。')}</p></>}<div className="context-actions"><button type="button" className="secondary-button" onClick={()=>setEditor(null)}>{t('取消')}</button><button type="button" className="primary-button" onClick={reviewEditor}>{t('审阅'+labels[editor.kind])}</button></div></div>}
      {plan&&<div className="context-evidence"><pre aria-label={t('旧库导入计划')}>{JSON.stringify(plan,null,2)}</pre>{plan.can_import===true&&typeof sourceDigest==='string'&&sourceDigest&&<button type="button" className="secondary-button" disabled={!!operation} onClick={()=>setReview({kind:'import',sourceDigest,plan})}>{t('审阅导入')}</button>}</div>}
      {receipt!==null&&<details className="context-evidence" open><summary>{t('记忆操作回执')}</summary><pre aria-label={t('记忆操作回执')}>{JSON.stringify(receipt,null,2)}</pre></details>}
    </div>
    {review&&<MemoryReview projectRoot={projectRoot} review={review} cancel={()=>setReview(null)} confirm={()=>{const proposal=review;setReview(null);void mutate(proposal);}}/>}
  </section>;
}
