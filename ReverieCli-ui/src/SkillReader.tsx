import {useCallback, useEffect, useRef, useState} from 'react';
import {createPortal} from 'react-dom';
import {X} from 'lucide-react';
import {useDialogFocus} from './dialog-focus';
import {useI18n} from './i18n';
import type {SkillRecord} from './types';
import './skill-reader.css';

export type SkillReaderOwner={projectRoot:string;sessionId?:string;assistantId?:'aio'};
type SkillSource=Pick<SkillRecord,'key'|'name'|'path'|'scope'|'root'|'plugin_id'>;
const sourceFields=['key','name','path','scope','root','plugin_id'] as const;
function skillSource(skill:SkillRecord):SkillSource {
  const {key,name,path,scope,root,plugin_id}=skill;
  return {key,name,path,scope,root,plugin_id};
}
function matchesSkillSource(expected:SkillSource,actual:unknown):boolean {
  return !!actual&&typeof actual==='object'&&!Array.isArray(actual)&&
    sourceFields.every(field=>typeof expected[field]==='string'&&(actual as Record<string,unknown>)[field]===expected[field]);
}
type BodyPage={body:string;hash:string;total:number;next:number|null;source:SkillSource};
type BodyValidationKey="技能正文返回格式无效。请重新读取。"|"技能来源或内容已变化。请重新读取。";
type BodyReadError={key:BodyValidationKey}|{message:string};
class BodyValidationError extends Error {
  constructor(readonly key:BodyValidationKey){super(key);}
}

export function SkillReader({skill,owner,close}:{skill:SkillRecord;owner:SkillReaderOwner;close:()=>void}) {
  const {t}=useI18n(),dialog=useRef<HTMLDivElement>(null),retry=useRef<HTMLButtonElement>(null);
  useDialogFocus(dialog,close);
  const [page,setPage]=useState<BodyPage|null>(null),[busy,setBusy]=useState(false),[error,setError]=useState<BodyReadError|null>(null);
  const current=useRef<BodyPage|null>(null),sequence=useRef(0),pending=useRef(false),keepFocus=useRef(false),retryFocus=useRef(false);
  // Track the source behind an existing read without adding an automatic
  // request when labels for the same name/path change.
  const latestSkill=useRef(skill);
  latestSkill.current=skill;
  const read=useCallback(async(offset:number,origin?:HTMLButtonElement)=>{
    if(pending.current)return;
    keepFocus.current=Boolean(dialog.current?.contains(document.activeElement));
    retryFocus.current=Boolean(origin&&origin===document.activeElement);
    pending.current=true;const token=++sequence.current,previous=offset?current.current:null,source=skillSource(latestSkill.current);
    if(!offset){current.current=null;setPage(null);}
    setBusy(true);setError(null);
    try {
      const response=await window.reverie.request('lookupSkill',{
        operation:'inspect',skill_name:skill.name,max_body_chars:12000,body_offset:offset,
        projectRoot:owner.projectRoot,...(owner.sessionId?{sessionId:owner.sessionId}:{draft:true}),
        ...(owner.assistantId?{assistantId:owner.assistantId}:{}),
      });
      if(token!==sequence.current)return;
      const data=response?.data;
      if(!data||typeof data!=='object'||Array.isArray(data))throw new BodyValidationError("技能正文返回格式无效。请重新读取。");
      const body=data.body,total=data.total_body_chars,next=data.next_body_offset;
      if(typeof body!=='string'||!Number.isSafeInteger(total)||Number(total)<0||data.body_offset!==offset||typeof data.complete!=='boolean')throw new BodyValidationError("技能正文返回格式无效。请重新读取。");
      const end=offset+Array.from(body).length;
      if(end>Number(total)||data.complete!==(end>=Number(total))||(data.complete?next!==null:next!==end||end<=offset))throw new BodyValidationError("技能正文返回格式无效。请重新读取。");
      if(!matchesSkillSource(source,data)||!matchesSkillSource(source,latestSkill.current)||typeof data.content_hash!=='string'||!/^[a-f0-9]{64}$/.test(data.content_hash)||offset&&(!previous||!matchesSkillSource(source,previous.source)||previous.hash!==data.content_hash||previous.total!==total||previous.next!==offset))throw new BodyValidationError("技能来源或内容已变化。请重新读取。");
      const value={body:(previous?.body??'')+body,hash:data.content_hash,total:Number(total),next:next as number|null,source};
      current.current=value;setPage(value);
    } catch(failure) {
      if(token!==sequence.current)return;
      current.current=null;setPage(null);setError(failure instanceof BodyValidationError?{key:failure.key}:{message:failure instanceof Error?failure.message:String(failure)});
    } finally {
      if(token===sequence.current){pending.current=false;setBusy(false);}
    }
  // Locale only changes presentation; it must not invalidate a verified or in-flight read.
  },[skill.name,skill.path,owner.projectRoot,owner.sessionId,owner.assistantId]);
  useEffect(()=>{void read(0);return()=>{sequence.current++;pending.current=false;};},[read]);
  useEffect(()=>{
    if(busy||!keepFocus.current||!dialog.current)return;
    const active=document.activeElement;
    if(error&&retryFocus.current){
      // The originating button may disappear. Do not pull focus off a newer target.
      if(!active||active===document.body)retry.current?.focus();
    }else if(!dialog.current.contains(active))(dialog.current.querySelector<HTMLElement>('pre')??dialog.current).focus();
    keepFocus.current=false;retryFocus.current=false;
  },[page,busy,error]);
  const sourceChanged=page!==null&&!matchesSkillSource(page.source,skill);
  const displayedPage=sourceChanged?null:page;
  const displayedError:BodyReadError|null=sourceChanged?{key:"技能来源或内容已变化。请重新读取。"}:error;
  return createPortal(<div className="modal-backdrop skill-reader-backdrop" onMouseDown={close}>
    <div ref={dialog} className="form-modal skill-reader" role="dialog" aria-modal="true" aria-label={`${t("技能正文")} · ${skill.name}`} tabIndex={-1} onMouseDown={event=>event.stopPropagation()}>
      <div className="form-modal-header"><div><h2>{t("技能正文")} · {skill.name}</h2><p>{skill.scope}{skill.plugin_id?` · ${skill.plugin_id}`:''}</p></div><button type="button" className="icon-button" aria-label={t("关闭")} onClick={close}><X size={16}/></button></div>
      <div className="skill-reader-content" aria-busy={busy}>
        <code className="skill-reader-path">{skill.path}</code>
        {displayedPage&&<><code className="skill-reader-path">SKILL.md SHA-256 · {displayedPage.hash}</code><pre aria-label={t("技能正文")} tabIndex={0}>{displayedPage.body}</pre><p role="status">{Array.from(displayedPage.body).length} / {displayedPage.total} · {t("字符")}{displayedPage.next===null?` · ${t("正文已全部读取")}`:''}</p></>}
        {busy&&<p role="status">{t("正在读取技能正文…")}</p>}
        {displayedError&&<p role="alert" className="error">{"key" in displayedError?t(displayedError.key):displayedError.message}</p>}
      </div>
      <div className="form-modal-footer"><button ref={retry} type="button" className="secondary-button" disabled={busy} onClick={event=>void read(0,event.detail===0?event.currentTarget:undefined)}>{t("重新读取")}</button>{displayedPage?.next!=null&&<button type="button" className="primary-button" disabled={busy} onClick={event=>void read(displayedPage.next!,event.detail===0?event.currentTarget:undefined)}>{t("继续读取")}</button>}</div>
    </div>
  </div>,document.body);
}
