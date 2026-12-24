import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Terminal as XTerminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import "@xterm/xterm/css/xterm.css";
import { ArrowDown, ArrowUp, Bell, Plus, RefreshCw, TerminalSquare } from "lucide-react";
import type { Goal, LocalNotification, ProjectAction, RunRecord, TerminalRecord } from "../electron/session-workspace";
import type { DesktopState, RatsState, ToolRecord } from "./types";
import type { CoreAction, CorePayload } from "./core-protocol";
import { useI18n } from "./i18n";
import { WorkspaceManager } from "./WorkspaceManager";
import { sameCommandOwner, sameCommandProject } from "./markdown-command";
import { MarkdownTerminalSelectionContext } from "./markdown-terminal-selection";

type Capabilities={tools:ToolRecord[];skills:DesktopState["skills"];plugins:DesktopState["plugins"];rats:RatsState|null;mode:string};
class StaleRequest extends Error {}
type TerminalStopScope={key:string};
const isTerminalUtcTimestamp=(value:unknown)=>{
  if(typeof value!=="string")return false;
  const time=Date.parse(value);
  // TerminalManager creates lifecycle timestamps with Date.toISOString().
  return Number.isFinite(time) && new Date(time).toISOString()===value;
};
const sameOrdinaryTerminal=(left:TerminalRecord,right:TerminalRecord)=>
  left.requestId===undefined && right.requestId===undefined && left.id===right.id
    && Number.isSafeInteger(left.pid) && left.pid>0 && left.pid===right.pid
    && isTerminalUtcTimestamp(left.createdAt) && left.createdAt===right.createdAt
    && typeof left.projectRoot==="string" && typeof right.projectRoot==="string" && sameCommandOwner(left,right);
export function SessionWorkbench({root,sessionId,assistantId,running,state,onDraft,onNavigate}:{root:string;sessionId:string;assistantId?:'aio';running:boolean;state:DesktopState;onDraft:(value:string)=>void;onNavigate:(root:string,id:string,assistantId?:'aio')=>void}) {
  const {t}=useI18n();const [tab,setTab]=useState("terminal");const [error,setError]=useState("");const [actionBusy,setBusy]=useState(false);const [runDetailPending,setRunDetailPending]=useState(false);const busy=actionBusy || runDetailPending;const [notice,setNotice]=useState("");
  const [terminalError,setTerminalError]=useState<{key:string;message:string}|null>(null);
  const [copyFeedback,setCopyFeedback]=useState<{key:string;error?:string}|null>(null);
  const [stopError,setStopError]=useState<{scope:TerminalStopScope;message:string}|null>(null);
  const copyAttempt=useRef(0);
  const [records,setTerminals]=useState<TerminalRecord[]>([]);const [selectedId,setSelected]=useState("");const [cwd,setCwd]=useState(".");const [hasSelection,setHasSelection]=useState(false);const [searchDraft,setSearchDraft]=useState<{owner:{key:string};text:string}|null>(null);
  const [actions,setActions]=useState<ProjectAction[]>([]);const [editing,setEditing]=useState<ProjectAction|null>(null);const [confirm,setConfirm]=useState<{text:string;action:()=>Promise<void>;stopScope?:TerminalStopScope}|null>(null);
  const [runInventory,setRunInventory]=useState<{owner:{key:string};rows:RunRecord[];status:"loading"|"confirmed"|"failed"}|null>(null);const [detail,setDetail]=useState<RunRecord|null>(null);
  const [goal,setGoal]=useState<Goal|null>(null);const [goalDirty,setGoalDirty]=useState(false);
  const [notifications,setNotifications]=useState<LocalNotification[]>([]);const [muted,setMuted]=useState(false);const [filterRoot,setFilterRoot]=useState(true);const [notificationSupported,setNotificationSupported]=useState(false);
  const [capabilities,setCapabilities]=useState<Capabilities|null>(null);
  const ownerKey=`${root}\0${sessionId}\0${assistantId || ""}`;const owner=useRef({key:ownerKey});if(owner.current.key!==ownerKey)owner.current={key:ownerKey};const refreshSequence=useRef(0);const dirty=useRef(goalDirty);dirty.current=goalDirty;
  const ownedRuns=runInventory?.owner===owner.current?runInventory:null;
  const search=searchDraft?.owner===owner.current?searchDraft.text:"";
  const [terminalOwner,setTerminalOwner]=useState(ownerKey);const terminals=terminalOwner===ownerKey?records:[];const selected=terminalOwner===ownerKey?selectedId:"";
  const terminalHost=useRef<HTMLDivElement>(null);const term=useRef<XTerminal|null>(null);const find=useRef<{owner:{key:string};key:string;addon:SearchAddon}|null>(null);const selectedTerminal=terminals.find(value=>value.id===selected);const selectedRequest=selectedTerminal?.requestId;const terminalState=useRef(selectedTerminal?.state);terminalState.current=selectedTerminal?.state;
  const terminalKey=ownerKey+"\0"+selected+"\0"+(selectedRequest || "");
  const searchCurrentTerminal=(text:string)=>{
    const current=find.current;
    if(current?.owner===owner.current && current.key===terminalKey)current.addon.findNext(text);
  };
  const stopKey=tab==="terminal" && selectedTerminal ? JSON.stringify([terminalKey,selectedTerminal.pid,selectedTerminal.createdAt]) : "";
  const stopScope=useRef<TerminalStopScope>({key:stopKey});
  useLayoutEffect(()=>{
    const scope={key:stopKey};
    stopScope.current=scope;
    return()=>{if(stopScope.current===scope)stopScope.current={key:""};};
  },[stopKey]);
  const activeConfirm=confirm && (!confirm.stopScope || confirm.stopScope.key===stopKey && confirm.stopScope===stopScope.current)?confirm:null;
  const reportError=useCallback((e:unknown)=>{if(!(e instanceof StaleRequest))setError(e instanceof Error?e.message:String(e));},[]);
  const call=useCallback(async<T,>(operation:string,payload:Record<string,unknown>={})=>{const expected=owner.current;if(expected.key!==ownerKey)throw new StaleRequest();const result=await window.reverie.workbench(operation,{...payload,projectRoot:root,sessionId,...(assistantId?{assistantId}:{})}) as T;if(owner.current!==expected)throw new StaleRequest();return result;},[root,sessionId,assistantId,ownerKey]);
  const request=useCallback(async<Action extends CoreAction>(method:Action,payload:CorePayload<Action>)=>{const expected=owner.current;if(expected.key!==ownerKey)throw new StaleRequest();const result=await window.reverie.request(method,payload);if(owner.current!==expected)throw new StaleRequest();return result;},[ownerKey]);
  const act=useCallback(async(fn:()=>Promise<void>)=>{const expected=owner.current;if(expected.key!==ownerKey)return;setBusy(true);setError("");try{await fn();}catch(e){if(owner.current===expected)reportError(e);}finally{if(owner.current===expected)setBusy(false);}},[ownerKey,reportError]);
  const runDetailSelection=useRef<object|null>(null);
  const readRunDetail=useCallback(async(id:string)=>{
    const expected=owner.current;if(expected.key!==ownerKey)return;
    const selection={};runDetailSelection.current=selection;
    const ownsSelection=()=>owner.current===expected && runDetailSelection.current===selection;
    setDetail(previous=>previous?.id===id?previous:null);setRunDetailPending(true);setError("");
    try{const result=await call<RunRecord>("run-detail",{id});if(ownsSelection())setDetail(result);}
    catch(e){if(ownsSelection())reportError(e);}
    finally{if(ownsSelection())setRunDetailPending(false);}
  },[call,ownerKey,reportError]);
  const refresh=useCallback(async()=>{const expected=owner.current;if(expected.key!==ownerKey)return;const sequence=++refreshSequence.current;const ownsRefresh=()=>owner.current===expected && sequence===refreshSequence.current;
    setRunInventory(current=>({owner:expected,rows:current?.owner===expected?current.rows:[],status:"loading"}));
    try{const [terminalResult,actionResult,,goalResult,notificationResult]=await Promise.all([call<{terminals:TerminalRecord[]}>("terminals"),call<{actions:ProjectAction[]}>("actions"),call<{runs:RunRecord[]}>("runs").then(runResult=>{
      if(ownsRefresh())setRunInventory({owner:expected,rows:runResult.runs,status:"confirmed"});
    },e=>{
      if(ownsRefresh())setRunInventory(current=>({owner:expected,rows:current?.owner===expected?current.rows:[],status:"failed"}));
      throw e;
    }),call<{goal:Goal|null}>("goal"),call<{notifications:LocalNotification[];muted:boolean;supported:boolean}>("notifications")]);if(!ownsRefresh())return;setTerminals(current=>terminalResult.terminals.map(next=>{
    if(next.state!=="running")return next;
    // An earlier list response may arrive after the initial read already observed exit.
    if(next.requestId)return current.find(item=>item.id===next.id && item.requestId===next.requestId && item.state==="exited") ?? next;
    return current.find(item=>(item.state==="exited" || item.state==="interrupted") && sameOrdinaryTerminal(item,next)) ?? next;
  }));setSelected(current=>terminalResult.terminals.some(item=>item.id===current)?current:terminalResult.terminals.at(-1)?.id || "");setActions(actionResult.actions);if(!dirty.current)setGoal(goalResult.goal);setNotifications(notificationResult.notifications);setMuted(notificationResult.muted);setNotificationSupported(notificationResult.supported);
    }catch(e){
      if(!ownsRefresh())throw new StaleRequest();
      throw e;
    }
  },[call,ownerKey]);
  useEffect(()=>{setGoalDirty(false);dirty.current=false;setEditing(null);setDetail(null);setRunDetailPending(false);setError("");setNotice("");setBusy(false);setGoal(null);setSearchDraft(current=>current?.owner===owner.current?current:null);setTerminalOwner(ownerKey);setTerminals([]);setSelected("");setActions([]);setCapabilities(null);setConfirm(null);setNotifications([]);setNotificationSupported(false);},[ownerKey]);
  const commandTerminal=useContext(MarkdownTerminalSelectionContext);
  useEffect(()=>{if(!commandTerminal || !sameCommandOwner(commandTerminal.owner,{projectRoot:root,sessionId,assistantId}))return;const value=commandTerminal.terminal;if(!sameCommandOwner(value,commandTerminal.owner))return;refreshSequence.current++;setTerminals(current=>[...current.filter(item=>item.id!==value.id),value]);setSelected(value.id);commandTerminal.onSelected?.();},[commandTerminal,root,sessionId,assistantId]);
  useEffect(()=>{let stopped=false;let timer:ReturnType<typeof setTimeout>;const expected=owner.current;const poll=async(initial=false)=>{if(initial)await act(refresh);else try{await refresh();}catch(e){if(!stopped && owner.current===expected)reportError(e);}if(!stopped)timer=setTimeout(()=>void poll(),2500);};void poll(true);return()=>{stopped=true;clearTimeout(timer);if(owner.current===expected)owner.current={key:ownerKey};};},[act,refresh,reportError,ownerKey]);
  const copyTerminalSelection=useCallback(async(terminal:XTerminal)=>{
    if(term.current!==terminal || !terminal.hasSelection())return;
    const expected=owner.current;
    const attempt=++copyAttempt.current;
    const isCurrent=()=>copyAttempt.current===attempt && owner.current===expected && term.current===terminal;
    setCopyFeedback(null);
    try{
      await navigator.clipboard.writeText(terminal.getSelection());
      if(isCurrent())setCopyFeedback({key:terminalKey});
    }catch(error){
      if(isCurrent())setCopyFeedback({key:terminalKey,error:error instanceof Error?error.message:String(error)});
    }
  },[terminalKey]);
  useEffect(()=>{if(tab!=="terminal" || !selected || !terminalHost.current)return;setCopyFeedback(null);const expected=owner.current;const terminal=new XTerminal({cursorBlink:true,scrollback:10000,convertEol:false,fontFamily:"Cascadia Code, Consolas, monospace",fontSize:13,theme:{yellow:getComputedStyle(document.documentElement).getPropertyValue("--amber").trim(),brightYellow:getComputedStyle(document.documentElement).getPropertyValue("--amber").trim(),green:getComputedStyle(document.documentElement).getPropertyValue("--green").trim(),red:getComputedStyle(document.documentElement).getPropertyValue("--red").trim(),background:getComputedStyle(document.documentElement).getPropertyValue("--bg").trim() || "#101218",foreground:getComputedStyle(document.documentElement).getPropertyValue("--text").trim() || "#ddd"}});const fit=new FitAddon();const finder=new SearchAddon();terminal.loadAddon(fit);terminal.loadAddon(finder);terminal.open(terminalHost.current);term.current=terminal;find.current={owner:expected,key:terminalKey,addon:finder};let disposed=false;let initializing=true;const pending:Array<{sequence?:number;data:string}>=[];
    const host=terminalHost.current;
    const origin=document.activeElement;
    const pendingRun=document.querySelector<HTMLButtonElement>('.answer-code-toolbar [aria-busy="true"]');
    const mayFocus=origin===document.body ? !pendingRun || pendingRun.dataset.terminalRequest===selectedRequest
      : host.contains(origin) || (origin instanceof HTMLButtonElement && (origin.closest(".session-workbench")?.contains(host) && (!selectedRequest || origin.closest(".terminal-tabs"))
        || (selectedRequest && origin.dataset.terminalRequest===selectedRequest)));
    const target={id:selected,...(selectedRequest?{requestId:selectedRequest}:{})};
    const reportTerminalError=(error:unknown)=>{if(!disposed && owner.current===expected && term.current===terminal)reportError(error);};
    let liveError=false;
    const unsubscribe=window.reverie.onEvent(event=>{if(disposed || owner.current!==expected || event.requestId!==selectedRequest)return;
      if(event.type==="terminal.error" && event.terminalId===selected){
        if(selectedRequest && (event.session_id!==sessionId || event.assistant_id!==assistantId || typeof event.project_root!=="string" || !sameCommandProject(event.project_root,root)))return;
        liveError=true;setTerminalError({key:terminalKey,message:String(event.error)});
      }
      if(event.type==="terminal.data" && event.terminalId===selected){if(initializing)pending.push({sequence:Number(event.sequence),data:String(event.data || "")});else terminal.write(String(event.data || ""));}if(event.type==="terminal.exit" && event.terminalId===selected){const data=`\r\n[${t("退出码")}: ${(event.record as TerminalRecord).exitCode}]\r\n`;if(initializing)pending.push({data});else terminal.write(data);void refresh().catch(reportTerminalError);}});
    void call<{record?:TerminalRecord;text:string;sequence?:number;truncated?:boolean;persistenceError?:string}>("terminal-read",target).then(result=>{if(!disposed){
      const record=result.record;
      if(selectedRequest && (!record || record.id!==selected || record.requestId!==selectedRequest || !sameCommandOwner(record,{projectRoot:root,sessionId,assistantId})))throw new Error("终端记录与当前命令不一致，请刷新终端。");
      if(!liveError && result.persistenceError)setTerminalError({key:terminalKey,message:result.persistenceError});
      if(selectedRequest && record && record.state!=="running"){
        setTerminals(current=>current.map(item=>item.id===selected && item.requestId===selectedRequest?record:item));
      } else if(!selectedRequest && record?.id===selected && (record.state==="exited" || record.state==="interrupted")
        && typeof record.projectRoot==="string" && sameCommandOwner(record,{projectRoot:root,sessionId,assistantId})) {
        setTerminals(current=>current.map(item=>item.state==="running" && sameOrdinaryTerminal(item,record)
          ? {...item,state:record.state,exitCode:record.exitCode} : item));
      }
      if(result.truncated)setNotice(t("日志较长，仅显示最近内容"));terminal.write(result.text);for(const item of pending)if(item.sequence===undefined || item.sequence>(result.sequence || 0))terminal.write(item.data);pending.length=0;initializing=false;
      if(mayFocus && document.activeElement===origin && !host.closest("[inert]"))terminal.focus();
    }}).catch(e=>{if(!disposed){initializing=false;for(const item of pending)terminal.write(item.data);pending.length=0;reportError(e);}});
    const input=terminal.onData(data=>{if(terminalState.current!=="running")return;void call("terminal-write",{...target,data}).catch(reportTerminalError);});
    terminal.attachCustomKeyEventHandler(event=>{if(event.type!=="keydown")return true;if(event.ctrlKey && event.shiftKey && event.code==="KeyC"){void copyTerminalSelection(terminal);return false;}if(event.ctrlKey && event.shiftKey && event.code==="KeyV"){void navigator.clipboard.readText().then(data=>{if(!disposed && terminalState.current==="running")terminal.paste(data);}).catch(e=>{if(!disposed)reportError(e);});return false;}return true;});
    const selection=terminal.onSelectionChange(()=>setHasSelection(terminal.hasSelection()));setHasSelection(terminal.hasSelection());
    const resize=()=>{if(disposed)return;try{fit.fit();void call("terminal-resize",{...target,cols:terminal.cols,rows:terminal.rows}).catch(reportTerminalError);}catch{/* hidden pane */}};const observer=new ResizeObserver(resize);observer.observe(terminalHost.current);requestAnimationFrame(resize);
    const mutation=new MutationObserver(()=>{terminal.options.theme={yellow:getComputedStyle(document.documentElement).getPropertyValue("--amber").trim(),brightYellow:getComputedStyle(document.documentElement).getPropertyValue("--amber").trim(),green:getComputedStyle(document.documentElement).getPropertyValue("--green").trim(),red:getComputedStyle(document.documentElement).getPropertyValue("--red").trim(),background:getComputedStyle(document.documentElement).getPropertyValue("--bg").trim(),foreground:getComputedStyle(document.documentElement).getPropertyValue("--text").trim()};});mutation.observe(document.documentElement,{attributes:true,attributeFilter:["data-theme"]});
    return()=>{disposed=true;observer.disconnect();mutation.disconnect();unsubscribe();input.dispose();selection.dispose();setHasSelection(false);terminal.dispose();term.current=null;find.current=null;};
  },[selected,selectedRequest,terminalKey,tab,call,refresh,t,copyTerminalSelection]);
  useEffect(()=>{const show=(event:Event)=>{const detail=(event as CustomEvent).detail;if(detail?.commandOwner && !sameCommandOwner(detail.commandOwner,{projectRoot:root,sessionId,assistantId}))return;if(detail?.sessionTab && !detail.terminalSelection)setTab(detail.sessionTab);};const select=(event:Event)=>setTab((event as CustomEvent).detail.tab);window.addEventListener("reverie:session-tab",select);window.addEventListener("reverie:workbench",show);return()=>{window.removeEventListener("reverie:session-tab",select);window.removeEventListener("reverie:workbench",show);};},[root,sessionId,assistantId]);
  const createTerminal=()=>act(async()=>{const value=await call<TerminalRecord>("terminal-create",{cwd});setTerminals(current=>[...current,value]);setSelected(value.id);setTab("terminal");});
  const closeSelectedTerminal=(target:TerminalRecord,text:string)=>{
    const scope=stopScope.current;
    const isCurrent=()=>stopScope.current===scope;
    setConfirm({text,stopScope:scope,action:async()=>{
      if(!isCurrent())return;
      await act(async()=>{
        setStopError(null);
        try {
          await call("terminal-close",{id:target.id,...(target.requestId?{requestId:target.requestId}:{}),confirmed:true});
        } catch(error) {
          if(isCurrent() && !(error instanceof StaleRequest))setStopError({scope,message:error instanceof Error?error.message:String(error)});
          return;
        }
        // A real close changes the same owner's inventory even if another tab is selected.
        await refresh();
      });
    }});
  };
  const actionTerminalStatus=(record:TerminalRecord)=>{
    if(record.state==="running")return `${t("运行中")} ${Math.round((Date.now()-Date.parse(record.createdAt))/1000)}s`;
    const label=record.state==="interrupted"?t("中断待核对")
      :record.state==="exited"&&typeof record.exitCode==="number"&&Number.isSafeInteger(record.exitCode)
        ?`${t(record.exitCode===0?"验证通过":"运行失败")} · ${record.exitCode}`
        :t("退出码未知");
    return record.state==="exited"&&isTerminalUtcTimestamp(record.endedAt)?`${label} · ${record.endedAt}`:label;
  };
  const runAction=(action:ProjectAction)=>setConfirm({text:`${t("运行这个项目动作？")}\n${action.name}\n${root}/${action.cwd}\n${action.command}\n${t("环境变量引用")}: ${action.envRefs.join(", ") || t("无")}\n${action.kind==="initialize"?t("初始化只在此次确认后执行"):""}`,action:()=>act(async()=>{const value=await call<TerminalRecord>("action-run",{id:action.id,confirmed:true});setTerminals(current=>[...current,value]);setSelected(value.id);setTab("terminal");})});
  const savePlan=()=>act(async()=>{if(!goal)return;const next={...goal,revisions:[...goal.revisions,{at:new Date().toISOString(),source:"user",summary:goal.title}]};await call("save-goal",{goal:next});window.dispatchEvent(new Event("reverie:goal-changed"));setGoal(next);setGoalDirty(false);if(running)await request("steerPrompt",{projectRoot:root,sessionId,prompt:`Updated user goal at ${next.revisions.at(-1)!.at}: ${JSON.stringify(next)}`});setNotice(t(running?"计划已保存，等待安全点接收":"计划已保存"));});
  const capabilitiesRefresh=()=>act(async()=>{const expected=owner.current;const [tools,skills,plugins,rats]=await Promise.all([window.reverie.request("listTools",{mode:state.workspace.mode}),window.reverie.request("listSkills",{}),window.reverie.request("listPlugins",{}),window.reverie.request("ratsStateCached",{})]);if(owner.current===expected)setCapabilities({tools:tools.tools,skills:skills.skills,plugins:plugins.plugins,rats:rats.rats,mode:state.workspace.mode});});
  return <div className="session-workbench"><nav className="workbench-toolbar">{[["workspaces","独立工作目录"],["terminal","用户终端"],["actions","项目动作"],["runs","运行记录"],["goal","目标与计划"],["notifications","通知"],["capabilities","生效能力"]].map(([value,label])=><button type="button" key={value} className={tab===value?"active":""} onClick={()=>{setTab(value);if(value==="capabilities")void capabilitiesRefresh();}}>{value==="notifications"?<Bell size={12}/>:null}{t(label)}{value==="notifications" && notifications.filter(item=>!item.read).length ? ` (${notifications.filter(item=>!item.read).length})`:""}</button>)}<button type="button" disabled={busy} aria-label={t("刷新")} onClick={()=>void act(refresh)}><RefreshCw size={14}/></button></nav>
    {error && <div className="persistent-error" role="alert">{error}</div>}{notice && <div role="status" className="composer-status">{notice}</div>}{busy && <div role="status">{t("正在加载")}</div>}
    {tab==="workspaces" && <WorkspaceManager root={root} sessionId={sessionId} onNavigate={onNavigate}/> }
    {tab==="terminal" && <><div className="workbench-toolbar"><input aria-label={t("终端相对目录")} value={cwd} onChange={e=>setCwd(e.target.value)}/><button type="button" disabled={busy || !sessionId} onClick={()=>void createTerminal()}><Plus size={13}/>{t("新终端")}</button><input aria-label={t("终端搜索")} value={search} onChange={e=>{const text=e.target.value;setSearchDraft({owner:owner.current,text});searchCurrentTerminal(text);}}/><button type="button" disabled={!selected || !search} onClick={()=>{if(search)searchCurrentTerminal(search);}}>{t("查找下一个")}</button><button type="button" onClick={()=>term.current?.clear()}>{t("清屏")}</button><button type="button" disabled={!hasSelection} onClick={()=>{const terminal=term.current;if(terminal)void copyTerminalSelection(terminal);}}>{t("复制选中")}</button><button type="button" onClick={()=>{const text=term.current?.getSelection();const position=term.current?.getSelectionPosition();if(text && selectedTerminal)onDraft(`${t("用户终端选中日志")}\n${selectedTerminal.cwd}\n${selectedTerminal.shell} · PID ${selectedTerminal.pid}\n${t("行")}: ${position?.start.y ?? "?"}-${position?.end.y ?? "?"}\n\n${text}`);else setNotice(t("请先选择要附加的日志"));}}>{t("选中日志加入草稿")}</button></div>
      <div className="terminal-tabs">{terminals.map(item=><button type="button" key={item.id} className={item.id===selected?"active":""} onClick={()=>setSelected(item.id)}><TerminalSquare size={13}/>{item.command || item.shell.split(/[\\/]/).at(-1)} · {item.pid} · {item.state==="running"?t("运行中"):item.state==="interrupted"?t("中断待核对"):item.state==="exited" && typeof item.exitCode==="number" && Number.isSafeInteger(item.exitCode)?`${t("退出码")} ${item.exitCode}`:t("退出码未知")}</button>)}</div>
      {selectedTerminal && <div className="workbench-toolbar"><code>{selectedTerminal.cwd}</code><small>{t("用户手动终端")} · {selectedTerminal.shell}</small>{selectedTerminal.state==="running" && <button type="button" onClick={()=>closeSelectedTerminal(selectedTerminal,`${t("结束此终端及子进程？")}\n${selectedTerminal.cwd}\nPID ${selectedTerminal.pid}`)}>{t("结束进程")}</button>}</div>}
      {stopError?.scope.key===stopKey && stopError.scope===stopScope.current && <div className="persistent-error" role="alert">{stopError.message}</div>}
      {terminalError?.key===terminalKey && <div className="persistent-error" role="alert">{terminalError.message}</div>}
      {copyFeedback?.key===terminalKey && (copyFeedback.error!==undefined ? <div className="persistent-error" role="alert">{copyFeedback.error}</div> : <div className="composer-status" role="status">{t("已复制")}</div>)}
      <div className="terminal-host" ref={terminalHost} onContextMenu={event=>{event.preventDefault();setNotice(t("Ctrl Shift C 复制 · Ctrl Shift V 粘贴 · Ctrl C 中断"));}}/>
      {!sessionId && <p>{t("请先创建或选择会话")}</p>}
    </>}
    {tab==="actions" && <div className="session-scroll"><p>{t("只有手动确认才执行项目命令；配置只保存环境变量名称。")}</p><button type="button" onClick={()=>setEditing({id:crypto.randomUUID(),name:"",command:"",cwd:".",envRefs:[],kind:"test"})}>{t("添加项目动作")}</button>{actions.map(action=>{const latest=terminals.filter(item=>item.actionId===action.id).at(-1);return <article className="action-row" key={action.id}>
      <strong>{action.name}</strong><code>{action.cwd} · {action.command}</code><small>{latest?actionTerminalStatus(latest):t("未运行")}</small>
      <button type="button" onClick={()=>setEditing(action)}>{t("编辑")}</button><button type="button" disabled={busy || latest?.state==="running"} onClick={()=>runAction(action)}>{t("运行")}</button>
      {latest && <button type="button" onClick={()=>{setSelected(latest.id);setTab("terminal");}}>{t("打开结果")}</button>}
      <button type="button" onClick={()=>void act(async()=>{const next=actions.filter(item=>item.id!==action.id);await call("save-actions",{actions:next});setActions(next);})}>{t("删除配置")}</button>
    </article>})}
      {editing && <form className="action-editor" onSubmit={e=>{e.preventDefault();void act(async()=>{const next=[...actions.filter(item=>item.id!==editing.id),editing];await call("save-actions",{actions:next});setActions(next);setEditing(null);});}}><label>{t("名称")}<input required value={editing.name} onChange={e=>setEditing({...editing,name:e.target.value})}/></label><label>{t("动作类型")}<select value={editing.kind} onChange={e=>setEditing({...editing,kind:e.target.value as ProjectAction["kind"]})}>{["test","build","dev","initialize","custom"].map(value=><option key={value}>{value}</option>)}</select></label><label>{t("命令")}<textarea required value={editing.command} onChange={e=>setEditing({...editing,command:e.target.value})}/></label><label>{t("相对工作目录")}<input value={editing.cwd} onChange={e=>setEditing({...editing,cwd:e.target.value})}/></label><label>{t("环境变量引用")}<input value={editing.envRefs.join(", ")} onChange={e=>setEditing({...editing,envRefs:e.target.value.split(/[,\s]+/).filter(Boolean)})}/></label><button type="submit" disabled={busy}>{t("保存")}</button><button type="button" onClick={()=>setEditing(null)}>{t("取消")}</button></form>}
    </div>}
    {tab==="runs" && <div className="session-scroll">{ownedRuns?.rows.map(run=><button type="button" className="run-row" key={run.id} onClick={()=>void readRunDetail(run.id)}><strong>{run.state}</strong><span>{run.sessionId} · {run.model} · {run.branch}</span><small>{run.createdAt} · PID {run.pid || t("未知")}</small></button>)}{(!ownedRuns || ownedRuns.status==="loading") && !ownedRuns?.rows.length && <p role="status">{t("正在读取运行记录…")}</p>}{ownedRuns?.status==="failed" && <p role="status">{t(ownedRuns.rows.length?"刷新失败。以下是上次确认的运行记录。":"无法读取运行记录。可刷新重试。")}</p>}{ownedRuns?.status==="confirmed" && !ownedRuns.rows.length && <p role="status">{t("暂无运行记录")}</p>}{ownedRuns && detail && <article className="run-detail"><strong>{detail.id}</strong><p>{t("代码实现、界面完成与验证证据分别检查；模型报告完成不表示测试通过。")}</p><p>{detail.unknownEffects}</p>{detail.logTruncated && <p role="status">{t("日志较长，仅显示最近内容")}</p>}<button type="button" onClick={()=>void act(async()=>{const result=await call<{path:string}>("run-export",{id:detail.id});setNotice(`${t("摘要已导出")}: ${result.path}`);})}>{t("导出 Markdown 摘要")}</button><button type="button" onClick={()=>onNavigate(detail.projectRoot,detail.sessionId)}>{t("打开所属会话")}</button>{detail.events?.map((event,index)=><details key={index}><summary>{String(event.at || "")} · {String(event.type || "")} · {String(event.tool || event.name || "")}</summary><pre>{JSON.stringify(event,null,2)}</pre></details>)}<pre>{JSON.stringify(detail.result,null,2)}</pre></article>}</div>}
    {tab==="goal" && <div className="session-scroll"><p>{t("用户勾选验证通过前，请核对真实命令及退出码。计划不会自动执行。")}</p>{!goal?<button type="button" disabled={!sessionId} onClick={()=>{setGoal({title:"",conditions:"",steps:[],validationCommands:"",revisions:[]});setGoalDirty(true);}}>{t("添加目标")}</button>:<><label>{t("目标")}<input value={goal.title} onChange={e=>{setGoal({...goal,title:e.target.value});setGoalDirty(true);}}/></label><label>{t("完成条件")}<textarea value={goal.conditions} onChange={e=>{setGoal({...goal,conditions:e.target.value});setGoalDirty(true);}}/></label>{goal.steps.map((step,index)=><div className="goal-step" key={step.id}><input value={step.text} onChange={e=>{setGoal({...goal,steps:goal.steps.map(item=>item.id===step.id?{...item,text:e.target.value,source:"user"}:item)});setGoalDirty(true);}}/><select value={step.state} onChange={e=>{setGoal({...goal,steps:goal.steps.map(item=>item.id===step.id?{...item,state:e.target.value as typeof step.state,source:"user"}:item)});setGoalDirty(true);}}>{[["pending","待完成"],["implemented","代码已实现"],["verified","验证通过"],["blocked","受阻"]].map(([value,label])=><option key={value} value={value}>{t(label)}</option>)}</select><small>{step.source}</small><button type="button" disabled={!index} aria-label={t("上移步骤")} onClick={()=>{const steps=[...goal.steps];[steps[index-1],steps[index]]=[steps[index],steps[index-1]];setGoal({...goal,steps});setGoalDirty(true);}}><ArrowUp size={12}/></button><button type="button" disabled={index===goal.steps.length-1} aria-label={t("下移步骤")} onClick={()=>{const steps=[...goal.steps];[steps[index+1],steps[index]]=[steps[index],steps[index+1]];setGoal({...goal,steps});setGoalDirty(true);}}><ArrowDown size={12}/></button><button type="button" onClick={()=>{setGoal({...goal,steps:goal.steps.filter(item=>item.id!==step.id)});setGoalDirty(true);}}>×</button></div>)}<button type="button" onClick={()=>{setGoal({...goal,steps:[...goal.steps,{id:crypto.randomUUID(),text:"",state:"pending",source:"user"}]});setGoalDirty(true);}}>{t("添加步骤")}</button><label>{t("验证命令")}<textarea value={goal.validationCommands} onChange={e=>{setGoal({...goal,validationCommands:e.target.value});setGoalDirty(true);}}/></label><button type="button" disabled={busy || !goalDirty} onClick={()=>void savePlan()}>{t("保存计划")}</button><button type="button" onClick={()=>void act(async()=>{await call("save-goal",{goal:null});window.dispatchEvent(new Event("reverie:goal-changed"));setGoal(null);setGoalDirty(false);})}>{t("撤下目标")}</button>{running && <><button type="button" onClick={()=>void act(async()=>{const response=await request("pausePrompt",{projectRoot:root,sessionId});setNotice(response.state==="paused"?t("已在工具边界暂停"):t("等待工具边界暂停"));})}>{t("暂停任务")}</button><button type="button" onClick={()=>setConfirm({text:t("继续前请核对当前文件、工具和外部进程；已完成动作不会自动重放。"),action:()=>act(async()=>{await request("continuePrompt",{projectRoot:root,sessionId});setNotice(t("任务已继续"));})})}>{t("继续任务")}</button></>}<details><summary>{t("更新来源")}</summary><pre>{JSON.stringify(goal.revisions,null,2)}</pre></details></>}</div>}
    {tab==="notifications" && <div className="session-scroll"><div className="workbench-toolbar"><label><input type="checkbox" checked={muted} onChange={e=>void act(async()=>{await call("notification-mute",{muted:e.target.checked});setMuted(e.target.checked);})}/>{t("静音系统通知")}</label><label><input type="checkbox" checked={filterRoot} onChange={e=>setFilterRoot(e.target.checked)}/>{t("仅当前项目")}</label><small>{notificationSupported?t("系统支持通知，实际送达状态见各条记录"):t("系统通知不可用；应用内列表仍然保留")}</small></div>{notifications.filter(item=>!filterRoot || item.projectRoot.toLowerCase()===root.toLowerCase()).map(item=><article className="notification-row" key={item.id}><button type="button" onClick={()=>{onNavigate(item.projectRoot,item.sessionId,item.assistantId);void call("notification-read",{id:item.id}).then(()=>refresh()).catch(reportError);}}><strong>{item.read?"":"● "}{item.title}</strong><p>{item.body}</p><small>{item.projectRoot} · {item.sessionId} · {item.osState}</small></button><button type="button" onClick={()=>void act(async()=>{await call("notification-read",{id:item.id});await refresh();})}>{t("标为已读")}</button></article>)}</div>}
    {tab==="capabilities" && <div className="session-scroll"><button type="button" disabled={busy} onClick={()=>void capabilitiesRefresh()}>{t("刷新生效能力")}</button><p>{t("授权状态只采用服务报告；安装或启用不表示账号已授权。")}</p>{capabilities && <><strong>{capabilities.mode} · {capabilities.tools.length} {t("当前可调用工具")}</strong><details open><summary>{t("技能作用域与固定状态")}</summary>{capabilities.skills.records.map(skill=><div key={skill.key}><strong>{skill.name}</strong> · {skill.scope} · {skill.root} · {skill.pinned?t("固定"):t("可发现")} · {skill.shadowed?t("同名遮蔽"):""}<small>{skill.path}</small></div>)}<pre>{JSON.stringify(capabilities.skills.errors,null,2)}</pre></details><details open><summary>{t("插件与连接")}</summary>{capabilities.plugins.records.map(plugin=><div className="capability-row" key={plugin.id}><strong>{plugin.name} · {plugin.version}</strong><p>{plugin.enabled?t("已启用"):t("已禁用")} · {plugin.trusted?t("已信任"):t("未信任")} · {plugin.status_label} · {plugin.protocol_label}</p><p>{t("授权")}: {t("未报告，不能确认账号连接")}</p><p>{t("可调用")}: {capabilities.tools.filter(tool=>tool.kind==="runtime-plugin" && (tool.name.startsWith(plugin.id) || tool.tags.includes(plugin.id))).length || `${plugin.tool_count} ${t("声明数量，以工具列表为准")}`}</p><code>{plugin.entry_path}</code><button type="button" onClick={()=>void act(async()=>{await window.reverie.request("setPluginEnabled",{pluginId:plugin.id,enabled:!plugin.enabled});await capabilitiesRefresh();})}>{t(plugin.enabled?"禁用":"启用")}</button></div>)}</details><details><summary>RATS · {t("连接与权限交集")}</summary>{capabilities.rats?.services.map(service=><div key={service.serviceId}><strong>{service.product} · {service.productVersion}</strong><p>{service.connection} · {service.sessionActive?t("会话已连接"):t("会话未连接")} · {service.enabled?t("已启用"):t("已禁用")}</p><p>{t("授权权限")}: {service.permissions.join(", ")}</p><p>{t("服务声明权限")}: {service.declaredPermissions?.join(", ")}</p><p>{service.error}</p></div>)}</details><details><summary>{t("内核工具详情")}</summary>{capabilities.tools.map(tool=><div key={tool.name}><code>{tool.name}</code> · {tool.kind} · {tool.supported_modes.join(", ")}<small>{tool.description}</small></div>)}</details></>}</div>}
    {activeConfirm && <div className="workbench-confirm" role="alertdialog" aria-modal="true" aria-label={t("确认操作")} onKeyDown={e=>{if(e.key==="Escape"){e.stopPropagation();setConfirm(null);}}}><pre>{activeConfirm.text}</pre><button type="button" autoFocus onClick={()=>setConfirm(null)}>{t("取消")}</button><button type="button" disabled={busy} onClick={()=>{const action=activeConfirm.action;setConfirm(null);void action();}}>{t("确认")}</button></div>}
  </div>;
}
