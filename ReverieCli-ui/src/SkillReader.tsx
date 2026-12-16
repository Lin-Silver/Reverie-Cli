import {useCallback, useEffect, useRef, useState} from 'react';
import {createPortal} from 'react-dom';
import {X} from 'lucide-react';
import {useDialogFocus} from './dialog-focus';
import {useI18n} from './i18n';
import type {SkillRecord} from './types';
import './skill-reader.css';

export type SkillReaderOwner={projectRoot:string;sessionId?:string;assistantId?:'aio'};
type BodyPage={body:string;hash:string;total:number;next:number|null};

export function SkillReader({skill,owner,close}:{skill:SkillRecord;owner:SkillReaderOwner;close:()=>void}) {
  const {t}=useI18n(),dialog=useRef<HTMLDivElement>(null);
  useDialogFocus(dialog,close);
  const [page,setPage]=useState<BodyPage|null>(null),[busy,setBusy]=useState(false),[error,setError]=useState('');
  const current=useRef<BodyPage|null>(null),sequence=useRef(0),pending=useRef(false),keepFocus=useRef(false);
  const read=useCallback(async(offset:number)=>{
    if(pending.current)return;
    keepFocus.current=Boolean(dialog.current?.contains(document.activeElement));
    pending.current=true;const token=++sequence.current,previous=offset?current.current:null;
    if(!offset){current.current=null;setPage(null);}
    setBusy(true);setError('');
    try {
      const response=await window.reverie.request('lookupSkill',{
        operation:'inspect',skill_name:skill.name,max_body_chars:12000,body_offset:offset,
        projectRoot:owner.projectRoot,...(owner.sessionId?{sessionId:owner.sessionId}:{draft:true}),
        ...(owner.assistantId?{assistantId:owner.assistantId}:{}),
      });
      if(token!==sequence.current)return;
      const data=response.data,body=data.body,total=data.total_body_chars,next=data.next_body_offset;
      if(typeof body!=='string'||!Number.isSafeInteger(total)||Number(total)<0||data.body_offset!==offset||typeof data.complete!=='boolean')throw Error(t("技能正文返回格式无效。请重新读取。"));
      const end=offset+Array.from(body).length;
      if(end>Number(total)||data.complete!==(end>=Number(total))||(data.complete?next!==null:next!==end||end<=offset))throw Error(t("技能正文返回格式无效。请重新读取。"));
      if(data.name!==skill.name||data.path!==skill.path||typeof data.content_hash!=='string'||!/^[a-f0-9]{64}$/.test(data.content_hash)||offset&&(!previous||previous.hash!==data.content_hash||previous.total!==total||previous.next!==offset))throw Error(t("技能来源或内容已变化。请重新读取。"));
      const value={body:(previous?.body??'')+body,hash:data.content_hash,total:Number(total),next:next as number|null};
      current.current=value;setPage(value);
    } catch(failure) {
      if(token!==sequence.current)return;
      current.current=null;setPage(null);setError(failure instanceof Error?failure.message:String(failure));
    } finally {
      if(token===sequence.current){pending.current=false;setBusy(false);}
    }
  },[skill.name,skill.path,owner.projectRoot,owner.sessionId,owner.assistantId,t]);
  useEffect(()=>{void read(0);return()=>{sequence.current++;pending.current=false;};},[read]);
  useEffect(()=>{
    if(busy||!keepFocus.current||!dialog.current)return;
    if(!dialog.current.contains(document.activeElement))(dialog.current.querySelector<HTMLElement>('pre')??dialog.current).focus();
    keepFocus.current=false;
  },[page,busy,error]);
  return createPortal(<div className="modal-backdrop skill-reader-backdrop" onMouseDown={close}>
    <div ref={dialog} className="form-modal skill-reader" role="dialog" aria-modal="true" aria-label={`${t("技能正文")} · ${skill.name}`} tabIndex={-1} onMouseDown={event=>event.stopPropagation()}>
      <div className="form-modal-header"><div><h2>{t("技能正文")} · {skill.name}</h2><p>{skill.scope}{skill.plugin_id?` · ${skill.plugin_id}`:''}</p></div><button type="button" className="icon-button" aria-label={t("关闭")} onClick={close}><X size={16}/></button></div>
      <div className="skill-reader-content" aria-busy={busy}>
        <code className="skill-reader-path">{skill.path}</code>
        {page&&<><code className="skill-reader-path">SKILL.md SHA-256 · {page.hash}</code><pre aria-label={t("技能正文")} tabIndex={0}>{page.body}</pre><p role="status">{Array.from(page.body).length} / {page.total} · {t("字符")}{page.next===null?` · ${t("正文已全部读取")}`:''}</p></>}
        {busy&&<p role="status">{t("正在读取技能正文…")}</p>}
        {error&&<p role="alert" className="error">{error}</p>}
      </div>
      <div className="form-modal-footer"><button type="button" className="secondary-button" disabled={busy} onClick={()=>void read(0)}>{t("重新读取")}</button>{page?.next!=null&&<button type="button" className="primary-button" disabled={busy} onClick={()=>void read(page.next!)}>{t("继续读取")}</button>}</div>
    </div>
  </div>,document.body);
}
