import * as pty from "node-pty";
import { createHash, randomUUID } from "node:crypto";
import { access, appendFile, mkdir, open, readFile, realpath, rename, stat, writeFile, readdir, rm } from "node:fs/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import path from "node:path";
import { constants } from "node:fs";
import { samePath } from "./workspace-lifecycle";
import { within } from "./attachments";
import { gitOutput } from "./workbench";

export interface TerminalRecord { id:string;projectRoot:string;sessionId:string;assistantId?:"aio";requestId?:string;language?:string;cwd:string;shell:string;pid:number;state:"running"|"exited"|"interrupted";exitCode?:number;createdAt:string;endedAt?:string;actionId?:string;command?:string;logPath:string;logTruncated?:boolean }
export interface ProjectAction { id:string;name:string;command:string;cwd:string;envRefs:string[];kind:"test"|"build"|"dev"|"initialize"|"custom" }
export interface Goal { title:string;conditions:string;steps:Array<{id:string;text:string;state:"pending"|"implemented"|"verified"|"blocked";source:string}>;validationCommands:string;revisions:Array<{at:string;source:string;summary:string}> }
export interface RunRecord { id:string;projectRoot:string;sessionId:string;createdAt:string;endedAt?:string;state:string;pid?:number;branch:string;model:string;input:unknown;result?:unknown;beforeRef?:string;afterRef?:string;events?:Record<string,unknown>[];unknownEffects?:string;processPresent?:boolean;goalContext?:string;logTruncated?:boolean;executionRoot?:string;taskWorkspaceId?:string;incorporation?:{conflicts:string[];files:string[];afterRef:string} }
export interface LocalNotification { id:string;projectRoot:string;sessionId:string;assistantId?:'aio';runId:string;kind:string;title:string;body:string;createdAt:string;read:boolean;osState:string }
const runFile=promisify(execFile);
const key=(value:string)=>createHash("sha256").update(value).digest("hex");
const store=(root:string)=>path.join(root,".reverie","desktop");
export const LOG_FILE_BYTES=8*1024*1024;
export const LOG_REPLAY_BYTES=1024*1024;
export async function appendLog(file:string,text:string):Promise<boolean>{
  const data=Buffer.from(text,"utf8");let size=0;try{size=(await stat(file)).size;}catch(error){if((error as NodeJS.ErrnoException).code!=="ENOENT")throw error;}
  let rotated=false;if(size+data.length>LOG_FILE_BYTES){await rm(`${file}.previous`,{force:true});if(size>LOG_FILE_BYTES){const handle=await open(file,"r");try{const tail=Buffer.alloc(LOG_FILE_BYTES);const {bytesRead}=await handle.read(tail,0,tail.length,size-tail.length);await writeFile(`${file}.previous`,tail.subarray(0,bytesRead));}finally{await handle.close();}await rm(file);}else if(size)await rename(file,`${file}.previous`);rotated=true;}
  let start=Math.max(0,data.length-LOG_FILE_BYTES);while(start<data.length && (data[start]&0xc0)===0x80)start++;await appendFile(file,data.subarray(start));return rotated;
}
export async function readLogTail(file:string,lineRecords=false):Promise<{text:string;truncated:boolean}>{
  const read=async(target:string,limit:number)=>{try{const handle=await open(target,"r");try{const size=(await handle.stat()).size;const length=Math.min(size,limit);const buffer=Buffer.alloc(length);const {bytesRead}=await handle.read(buffer,0,length,size-length);return {buffer:buffer.subarray(0,bytesRead),truncated:size>length};}finally{await handle.close();}}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")return {buffer:Buffer.alloc(0),truncated:false};throw error;}};
  const current=await read(file,LOG_REPLAY_BYTES);const previous=await read(`${file}.previous`,LOG_REPLAY_BYTES-current.buffer.length);const data=Buffer.concat([previous.buffer,current.buffer]);let start=0;while(start<data.length && (data[start]&0xc0)===0x80)start++;
  const truncated=current.truncated || previous.truncated;const partialFirst=previous.buffer.length?previous.truncated:current.truncated;if(lineRecords && partialFirst){const newline=data.indexOf(10,start);start=newline<0?data.length:newline+1;}
  return {text:data.subarray(start).toString("utf8"),truncated};
}
const jsonWrites = new Map<string, Promise<void>>();
export async function atomicJson(file:string,value:unknown):Promise<void>{
  const target=path.resolve(file);const serialized=JSON.stringify(value,null,2);
  const write=(jsonWrites.get(target) || Promise.resolve()).catch(()=>undefined).then(async()=>{
    await mkdir(path.dirname(target),{recursive:true});const temporary=`${target}.${randomUUID()}.tmp`;
    try{await writeFile(temporary,serialized,"utf8");await rename(temporary,target);}finally{await rm(temporary,{force:true});}
  });
  jsonWrites.set(target,write);
  try{await write;}finally{if(jsonWrites.get(target)===write)jsonWrites.delete(target);}
}
export async function readJson<T>(file:string,fallback:T):Promise<T>{try{return JSON.parse(await readFile(file,"utf8")) as T;}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")return fallback;throw error;}}
export function redact(value:unknown):unknown {
  if(Array.isArray(value))return value.map(redact);
  if(value && typeof value==="object" && "tool_name" in value) {
    const record=value as Record<string,unknown>;
    const name=String(record.tool_name || "");
    if(name.startsWith("computer_") || ["list_apps","launch_app","get_app_state","click","drag","scroll","type_text","press_key","set_value","perform_secondary_action"].includes(name)) {
      const safe=Object.fromEntries(Object.entries(record).filter(([key])=>["at","type","event","tool_name","tool_call_id","project_root","session_id","run_id","agent_id","success","status","elapsed_ms"].includes(key)));
      for(const key of ["output","error"])if(record[key]) {
        try {const envelope=typeof record[key]==="string"?JSON.parse(record[key].replace(/^Error:\s*/,"")):record[key];const payload="ok" in envelope?(envelope.ok?envelope.data:envelope.error):envelope;safe[key]=Object.fromEntries(Object.entries(payload || {}).filter(([field])=>["code","disposition","complete","truncated"].includes(field)));}
        catch {safe[key]="Computer Use result; content remains in the conversation.";}
      }
      return safe;
    }
  }
  if(value && typeof value==="object")return Object.fromEntries(Object.entries(value).map(([name,data])=>[name,/(api.?key|password|secret|authorization|access.?token|refresh.?token)/i.test(name)?"[redacted]":redact(data)]));
  if(typeof value!=="string")return value;
  let text=value.replace(/(Bearer\s+)[\w.\-/+=]+/gi,"$1[redacted]").replace(/(https?:\/\/)[^\s/@]+:[^\s/@]+@/gi,"$1[redacted]@").replace(/((?:api[_-]?key|password|access[_-]?token|secret)\s*[=:]\s*)[^\s,;]+/gi,"$1[redacted]");
  for(const [name,secret] of Object.entries(process.env))if(/(api.?key|password|secret|token)/i.test(name) && secret && secret.length>=8)text=text.split(secret).join("[redacted]");return text;
}
interface CommandBlock { projectRoot:string; sessionId:string; assistantId?:"aio"; requestId:string; language:string; code:string }
interface TerminalEntry {
  record:TerminalRecord; process:pty.IPty; writes:Promise<unknown>; sequence:number; pendingBytes:number;
  idle:boolean; failure?:string; exited:Promise<void>; stopping?:Promise<void>; interpreterTarget?:string;
}

async function blockInterpreter(language:string) {
  const windows=process.platform==="win32";
  const names:Record<string,string[]>={bash:["bash"],sh:["sh"],powershell:windows?["pwsh","powershell"]:["pwsh"],
    cmd:windows?["cmd"]:[],python:windows?["python","python3"]:["python3","python"],javascript:["node"]};
  if(!Object.hasOwn(names,language))throw new Error("Invalid Markdown command language.");
  // Resolve an explicit executable before handing the project cwd to node-pty.
  const search=(process.env.PATH || "").split(path.delimiter).map(dir=>dir.replace(/^"(.*)"$/,"$1")).filter(dir=>path.isAbsolute(dir) && (!windows || path.parse(dir).root.length>1));
  for(const name of names[language])for(const dir of search){
    const candidate=path.join(dir,name+(windows?".exe":""));
    try {
      const file=await realpath(candidate);
      if(!(await stat(file)).isFile())continue;
      await access(file,constants.X_OK);
      // Virtual environments and sh aliases depend on the path used to start the interpreter.
      return {shell:candidate,target:file};
    } catch(error) {
      if(!["ENOENT","ENOTDIR","EACCES"].includes((error as NodeJS.ErrnoException).code || ""))throw error;
    }
  }
  throw new Error("No available interpreter for "+language+" on PATH.");
}

function scriptInput(block:CommandBlock,shell:string,root:string){
  const extension:Record<string,string>={bash:"bash",sh:"sh",powershell:"ps1",cmd:"cmd",python:"py",javascript:"js"};
  const script=path.join(store(root),"terminals",randomUUID()+"."+extension[block.language]);
  const relative=path.relative(root,script);
  // Only this generated ASCII path enters cmd's command string. The body stays in the file.
  const args=block.language==="powershell" ? ["-NoLogo","-NoProfile","-File",relative]
    : block.language==="cmd" ? ["/d","/q","/v:off","/c","chcp 65001>nul && "+relative]
    : [relative.split(path.sep).join("/")];
  let body=block.code;
  if(block.language==="bash" || block.language==="sh")body=body.replace(/\r\n/g,"\n");
  if(block.language==="powershell" && path.basename(shell).toLowerCase()==="powershell.exe" && !body.startsWith("\uFEFF"))body="\uFEFF"+body;
  return {script,args,body};
}

export class TerminalCommandNotStartedError extends Error {
  constructor(message:string){super(message);this.name="TerminalCommandNotStartedError";}
}

export class TerminalManager {
  private entries=new Map<string,TerminalEntry>();
  private history=new Map<string,TerminalRecord>();
  private submitted=new Set<string>();
  private opening=new Set<Promise<void>>();
  private closing=false;
  constructor(private emit:(event:Record<string,unknown>)=>void){}
  list(root?:string,session?:string,assistantId?:"aio"):TerminalRecord[]{
    return [...this.history.values(),...[...this.entries.values()].map(item=>({...item.record}))]
      .filter(item=>(!root || samePath(item.projectRoot,root)) && (session===undefined || item.sessionId===session && item.assistantId===assistantId))
      .sort((a,b)=>a.createdAt.localeCompare(b.createdAt));
  }
  async load(root:string,session:string,assistantId?:"aio"):Promise<TerminalRecord[]>{
    if(!session)return [];
    const directory=path.join(store(root),"terminals");let files:string[];
    try{files=await readdir(directory);}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")return this.list(root,session,assistantId);throw error;}
    for(const file of files.filter(value=>/^[\w-]+\.log\.json$/.test(value))){
      // A Windows reader can block the live terminal's atomic exit rename.
      if(this.entries.has(file.slice(0,-".log.json".length)))continue;
      const record=await readJson<TerminalRecord|null>(path.join(directory,file),null);
      if(!record || file!==record.id+".log.json" || this.entries.has(record.id) || !samePath(record.projectRoot,root))continue;
      if(record.state==="running")record.state="interrupted";
      this.history.set(record.id,record);
    }
    return this.list(root,session,assistantId);
  }
  active(root?:string):TerminalRecord[]{return this.list(root).filter(item=>item.state==="running");}
  async runBlock(block:CommandBlock){
    const request=block.requestId.toLowerCase();
    if(this.submitted.has(request))throw new Error("This command request has already been submitted. Check the terminal.");
    this.submitted.add(request);
    const {projectRoot,sessionId,assistantId,requestId,language}=block;
    let processStartAttempted=false;
    try{
      const {record,reused}=await this.start(projectRoot,sessionId,".",undefined,assistantId,block,()=>{processStartAttempted=true;});
      return {projectRoot,sessionId,assistantId,requestId,language,status:"submitted" as const,reused,terminal:record};
    }catch(error){
      // Once node-pty spawn is called, a thrown error may leave process creation
      // uncertain. Keep the request reserved so this click cannot replay it.
      if(processStartAttempted || [...this.entries.values()].some(item=>item.record.requestId===requestId))throw error;
      this.submitted.delete(request);
      throw new TerminalCommandNotStartedError(error instanceof Error?error.message:String(error));
    }
  }
  async create(projectRoot:string,sessionId:string,cwd=".",action?:ProjectAction,assistantId?:"aio"):Promise<TerminalRecord>{
    return (await this.start(projectRoot,sessionId,cwd,action,assistantId)).record;
  }
  private async start(projectRoot:string,sessionId:string,cwd:string,action?:ProjectAction,assistantId?:"aio",block?:CommandBlock,onProcessStartAttempted?:()=>void){
    if(!sessionId)throw new Error("Create or select a conversation before opening a terminal.");
    if(this.closing)throw new Error("The desktop is closing.");
    if(this.active().length+this.opening.size>=16)throw new Error("The desktop allows at most 16 active user terminals.");
    let release!:()=>void;
    const pending=new Promise<void>(resolve=>{release=resolve;});
    this.opening.add(pending);
    let reserved:TerminalEntry|undefined;
    let temporary:string|undefined;
    let opened=false;
    try{
      const root=await realpath(projectRoot);
      if(block && !samePath(projectRoot,root))throw new Error("The project root has changed. Open its actual directory before running.");
      const directory=block?root:await realpath(path.resolve(root,action?.cwd || cwd));
      if(!within(root,directory) || !(await stat(directory)).isDirectory())throw new Error("Terminal directory is outside this workspace.");
      const interpreter=block ? await blockInterpreter(block.language) : undefined;
      const shell=interpreter?.shell ?? (process.platform==="win32" ? process.env.COMSPEC?.replace(/cmd\.exe$/i,"WindowsPowerShell\\v1.0\\powershell.exe") || "powershell.exe" : process.env.SHELL || "/bin/sh");
      const env:{[key:string]:string}={};for(const [name,value] of Object.entries(process.env))if(value!==undefined)env[name]=value;
      if(action)for(const name of action.envRefs){if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name) || process.env[name]===undefined)throw new Error(`Environment reference is unavailable: ${name}`);env[name]=process.env[name]!;}
      const folder=path.join(store(root),"terminals");await mkdir(folder,{recursive:true});
      if(!samePath(await realpath(folder),folder))throw new Error("Terminal log directory is outside this workspace.");
      const input=block && scriptInput(block,shell,root);
      if(input){
        const handle=await open(input.script,"wx",0o600);
        temporary=input.script;
        try{await handle.writeFile(input.body);}finally{await handle.close();}
      }
      const args=input?.args ?? (process.platform==="win32" ? ["-NoLogo","-NoProfile",...(action?["-Command",action.command]:[])] : action?["-lc",action.command]:[]);
      // A command tab is idle only after its PTY exited, output drained and metadata was saved.
      // Never write commands to a live shell or restore availability from disk.
      if(block && interpreter){
        reserved=[...this.entries.values()].find(item=>item.idle && item.record.language===block.language
          && samePath(item.record.shell,shell) && item.interpreterTarget && samePath(item.interpreterTarget,interpreter.target)
          && samePath(item.record.projectRoot,root)
          && item.record.sessionId===sessionId && item.record.assistantId===assistantId);
        if(reserved)reserved.idle=false;
      }
      const id=reserved?.record.id ?? randomUUID();
      const logPath=path.join(folder,id+".log");
      if(!reserved)await writeFile(logPath,"",{flag:"wx"});
      if(this.closing)throw new Error("The desktop is closing.");
      // Crossing into node-pty is an uncertain boundary: a synchronous throw does not prove
      // that no child process was created. Reserve the request before invoking it.
      onProcessStartAttempted?.();
      const processInstance=pty.spawn(shell,args,{name:"xterm-256color",cols:100,rows:24,cwd:directory,env,useConptyDll:process.platform==="win32"});
      const record:TerminalRecord={id,projectRoot:root,sessionId,assistantId,cwd:directory,shell,pid:processInstance.pid,state:"running",createdAt:new Date().toISOString(),logPath,...(action?{actionId:action.id,command:action.command}:{}),
        ...(block?{requestId:block.requestId,language:block.language}:{}),...(reserved?.record.logTruncated?{logTruncated:true}:{})};
      let finish!:()=>void;
      const exited=new Promise<void>(resolve=>{finish=resolve;});
      const entry:TerminalEntry={record,process:processInstance,interpreterTarget:interpreter?.target,writes:Promise.resolve(),sequence:0,pendingBytes:0,idle:false,exited};
      this.entries.set(id,entry);opened=true;this.opening.delete(pending);
      const identity={terminalId:id,project_root:root,session_id:sessionId,assistant_id:assistantId,requestId:record.requestId};
      const error=(reason:unknown)=>{entry.failure=String(reason);this.emit({type:"terminal.error",...identity,error:entry.failure});};
      if(reserved){
        const previous=reserved.record;
        entry.writes=reserved.writes.then(async()=>{
          if(await appendLog(logPath,"\r\n["+previous.language+" · exit "+previous.exitCode+"]\r\n"))record.logTruncated=true;
        }).catch(error);
      }
      processInstance.onData(data=>{
        if(record.state!=="running" || this.entries.get(id)!==entry)return;
        entry.sequence++;const size=Buffer.byteLength(data);entry.pendingBytes+=size;
        if(entry.pendingBytes>=2*LOG_REPLAY_BYTES)processInstance.pause();
        entry.writes=entry.writes.then(async()=>{
          if(await appendLog(logPath,data)){record.logTruncated=true;await atomicJson(logPath+".json",record);}
        }).catch(error).finally(()=>{entry.pendingBytes-=size;if(entry.pendingBytes<LOG_REPLAY_BYTES && record.state==="running")processInstance.resume();});
        this.emit({type:"terminal.data",...identity,data,sequence:entry.sequence});
      });
      processInstance.onExit(event=>{
        if(record.state!=="running" || this.entries.get(id)!==entry)return;
        record.state="exited";record.exitCode=event.exitCode;record.endedAt=new Date().toISOString();
        entry.writes=entry.writes.then(async()=>{
          try{await atomicJson(logPath+".json",record);}finally{if(temporary)await rm(temporary,{force:true});}
          entry.idle=Boolean(block) && entry.failure===undefined;
        }).catch(error);
        finish();
        this.emit({type:"terminal.exit",...identity,record:{...record}});
      });
      await atomicJson(logPath+".json",record).catch(reason=>{entry.failure=String(reason);throw reason;});
      return {record:{...record},reused:Boolean(reserved)};
    }finally{
      try{
        if(!opened){
          if(reserved)reserved.idle=true;
          if(temporary)await rm(temporary,{force:true});
        }
      }finally{this.opening.delete(pending);release();}
    }
  }
  private check(record:TerminalRecord|undefined,root:string,sessionId:string,assistantId?:"aio",requestId?:unknown){
    if(!record || !samePath(record.projectRoot,root) || record.sessionId!==sessionId || record.assistantId!==assistantId)throw new Error("Terminal belongs to a different conversation.");
    if(record.requestId!==requestId)throw new Error("Terminal command changed. Refresh this terminal.");
    return record;
  }
  private entry(id:string,root:string,sessionId:string,assistantId?:"aio",requestId?:unknown){
    const item=this.entries.get(id);
    this.check(item?.record,root,sessionId,assistantId,requestId);
    return item!;
  }
  write(id:string,root:string,sessionId:string,data:string,assistantId?:"aio",requestId?:unknown){const item=this.entry(id,root,sessionId,assistantId,requestId);if(item.record.state!=="running")throw new Error("Terminal already exited.");item.process.write(data);}
  resize(id:string,root:string,sessionId:string,cols:number,rows:number,assistantId?:"aio",requestId?:unknown){
    const item=this.entries.get(id);
    // The workbench also fits read-only history tabs, which have no live PTY.
    this.check(item?.record ?? this.history.get(id),root,sessionId,assistantId,requestId);
    if(item?.record.state!=="running")return;
    try{item.process.resize(Math.max(2,Math.min(500,Math.floor(cols))),Math.max(2,Math.min(300,Math.floor(rows))));}catch(error){
      // ConPTY can finish before node-pty delivers its exit event.
      if(!(error instanceof Error && error.message==="Cannot resize a pty that has already exited"))throw error;
    }
  }
  async read(id:string,root:string,sessionId:string,assistantId?:"aio",requestId?:unknown){
    if(!this.entries.has(id)){
      const record=this.check(this.history.get(id),root,sessionId,assistantId,requestId);
      const tail=await readLogTail(path.join(store(root),"terminals",id+".log"));
      return {record:{...record},...tail,truncated:tail.truncated || Boolean(record.logTruncated)};
    }
    const item=this.entry(id,root,sessionId,assistantId,requestId);const sequence=item.sequence;
    let tail:{text:string;truncated:boolean}={text:"",truncated:false};
    const read=item.writes.then(async()=>{tail=await readLogTail(item.record.logPath);});item.writes=read.catch(()=>{});await read;
    return {record:{...item.record},sequence,...tail,truncated:tail.truncated || Boolean(item.record.logTruncated),
      ...(item.failure!==undefined?{persistenceError:item.failure}:{})};
  }
  async close(id:string,root:string,sessionId:string,assistantId?:"aio",requestId?:unknown){
    const item=this.entry(id,root,sessionId,assistantId,requestId);
    if(item.record.state==="running"){
      item.stopping??=this.stop(item).catch(error=>{item.stopping=undefined;throw error;});
      await item.stopping;
    }
    await item.exited;
    await item.writes;
  }
  private async stop(item:TerminalEntry){
    if(process.platform==="win32")await runFile("taskkill",["/pid",String(item.record.pid),"/t","/f"],{windowsHide:true}).catch(()=>{if(item.record.state==="running")item.process.kill();});
    else item.process.kill();
  }
  async closeAll(){
    this.closing=true;
    await Promise.all(this.opening);
    const results=await Promise.allSettled([...this.entries.values()].map(({record})=>
      this.close(record.id,record.projectRoot,record.sessionId,record.assistantId,record.requestId)));
    for(const result of results)if(result.status==="rejected")throw result.reason;
  }
}
export async function actions(root:string):Promise<ProjectAction[]>{return readJson(path.join(root,".reverie","project-actions.json"),[]);}
export async function saveActions(root:string,value:ProjectAction[]):Promise<void>{if(!Array.isArray(value))throw new Error("Invalid project actions.");for(const action of value){if(!action.id || !action.name.trim() || !action.command.trim() || path.isAbsolute(action.cwd) || !within(root,path.resolve(root,action.cwd || ".")))throw new Error("Action needs a name, command and relative workspace directory.");if(!Array.isArray(action.envRefs) || action.envRefs.some(name=>!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)))throw new Error("Store environment variable names, not secret values.");}await atomicJson(path.join(root,".reverie","project-actions.json"),value);}
export async function loadGoal(root:string,session:string):Promise<Goal|null>{return readJson(path.join(store(root),"goals",`${key(session)}.json`),null);}
export function goalInstructions(goal:Goal|null):string {
  if(!goal)return "";
  const text=["Active goal saved by the user for this conversation.",`Title: ${goal.title}`,`Acceptance conditions: ${goal.conditions}`,"Plan states below are user-reported, not proof of tool verification.",...goal.steps.map(step=>`- [${step.state}] ${step.text}`),`Validation commands: ${goal.validationCommands}`].join("\n");
  if(text.length>32000)throw new Error("The saved goal is too large for this turn. Shorten its conditions and steps.");
  return text;
}
export async function saveGoal(root:string,session:string,value:Goal|null):Promise<void>{if(!session)throw new Error("Select a conversation before saving a goal.");await atomicJson(path.join(store(root),"goals",`${key(session)}.json`),value);}
export class RunJournal {
  private active=new Map<string,{record:RunRecord;writes:Promise<unknown>;pendingBytes:number;dropped:{events:number;bytes:number}}>();
  private starting=new Set<string>();
  private file(record:RunRecord){return path.join(store(record.projectRoot),"runs",`${record.id}.json`);}
  async start(root:string,sessionId:string,input:unknown,model:string,restoredId?:string):Promise<RunRecord>{
    if(restoredId && !/^[\w-]+$/.test(restoredId))throw new Error('Invalid restored task identity.');
    const id=restoredId || randomUUID();if(this.active.has(id) || this.starting.has(id))throw new Error('Task is already active.');
    this.starting.add(id);
    try{
      let branch="";try{branch=(await gitOutput(root,["branch","--show-current"])).trim();}catch{/* non-Git workspace */}
      const prior=restoredId ? await readJson<RunRecord|null>(path.join(store(root),'runs',`${restoredId}.json`),null) : null;
      if(prior && (prior.projectRoot.toLowerCase()!==root.toLowerCase() || prior.sessionId!==sessionId || !['queued','running','paused','waiting_pause'].includes(prior.state)))throw new Error('Only the original native-queued task may resume.');
      const record:RunRecord={id,projectRoot:root,sessionId,createdAt:prior?.createdAt || new Date().toISOString(),state:"queued",branch,model,input:redact(input),...(prior?.executionRoot?{executionRoot:prior.executionRoot}:{}),...(prior?.taskWorkspaceId?{taskWorkspaceId:prior.taskWorkspaceId}:{}),...(prior?.beforeRef?{beforeRef:prior.beforeRef}:{})};
      await atomicJson(this.file(record),record);this.active.set(record.id,{record,writes:Promise.resolve(),pendingBytes:0,dropped:{events:0,bytes:0}});return record;
    }finally{this.starting.delete(id);}
  }
  async update(id:string,patch:Partial<RunRecord>){const item=this.active.get(id);if(!item)return;Object.assign(item.record,patch);item.writes=item.writes.then(()=>atomicJson(this.file(item.record),redact(item.record)));await item.writes;}
  event(id:string,event:Record<string,unknown>){
    const item=this.active.get(id);if(!item)return;
    let line=JSON.stringify({at:new Date().toISOString(),...redact(event) as Record<string,unknown>})+"\n";
    if(Buffer.byteLength(line)>LOG_REPLAY_BYTES){line=JSON.stringify({at:new Date().toISOString(),type:"run.event-truncated",originalType:event.type,bytes:Buffer.byteLength(line),message:"This event exceeded the replay limit; inspect the original tool artifact."})+"\n";item.record.logTruncated=true;}
    const size=Buffer.byteLength(line);
    if(item.pendingBytes+size>2*LOG_REPLAY_BYTES){item.dropped.events++;item.dropped.bytes+=size;item.record.logTruncated=true;return;}
    item.pendingBytes+=size;
    item.writes=item.writes.then(async()=>{
      const file=`${this.file(item.record)}.jsonl`;
      if(await appendLog(file,line))item.record.logTruncated=true;
      if(item.pendingBytes===size && item.dropped.events){const dropped=item.dropped;item.dropped={events:0,bytes:0};await appendLog(file,JSON.stringify({at:new Date().toISOString(),type:"run.events-dropped",...dropped,message:"The event burst exceeded the disk queue limit; verify the original tool artifacts."})+"\n");}
    }).catch(error=>{item.record.unknownEffects=`Some event evidence could not be saved: ${String(error)}. Check files and processes before continuing.`;}).finally(()=>{item.pendingBytes-=size;});
  }
  async finish(id:string,result:unknown,state:string){await this.update(id,{result:redact(result),state,endedAt:new Date().toISOString(),...(["interrupted","cancelled","failed"].includes(state)?{unknownEffects:"Check incomplete tools and live processes against the current workspace before continuing. No actions were replayed."}:{})});this.active.delete(id);}
  async list(root:string):Promise<RunRecord[]>{const directory=path.join(store(root),"runs");let files:string[];try{files=await readdir(directory);}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")return [];throw error;}const result:RunRecord[]=[];for(const file of files.filter(name=>/^[\w-]+\.json$/.test(name))){const record=await readJson<RunRecord|null>(path.join(directory,file),null);if(!record)continue;if(!this.active.has(record.id) && ["running","queued","paused","waiting_pause"].includes(record.state)){record.state="interrupted";record.unknownEffects="The prior desktop did not record completion. Verify completed tools, files and processes; continuation never replays prior actions automatically.";}if(record.pid){try{process.kill(record.pid,0);record.processPresent=true;}catch{record.processPresent=false;}}result.push(record);}return result.sort((a,b)=>b.createdAt.localeCompare(a.createdAt));}
  async detail(root:string,id:string):Promise<RunRecord>{if(!/^[\w-]+$/.test(id))throw new Error("Invalid run ID.");await this.active.get(id)?.writes;const record=(await this.list(root)).find(item=>item.id===id);if(!record)throw new Error("Run record is unavailable.");const tail=await readLogTail(path.join(store(root),"runs",`${id}.json.jsonl`),true);record.logTruncated=Boolean(record.logTruncated || tail.truncated || this.active.get(id)?.record.logTruncated);record.events=tail.text.split("\n").filter(Boolean).flatMap(line=>{try{return [JSON.parse(line)]}catch{return []}});return record;}
  async export(root:string,id:string):Promise<string>{const record=await this.detail(root,id);const target=path.join(store(root),"exports",`${id}.md`);await mkdir(path.dirname(target),{recursive:true});await writeFile(target,`# Reverie run ${id}\n\nState: ${record.state}\nProject: ${record.projectRoot}\nSession: ${record.sessionId}\nModel: ${record.model}\nBranch: ${record.branch}\n\nImplementation, UI and verification must be assessed separately from the tool evidence below.\n\n\`\`\`json\n${JSON.stringify(redact(record),null,2)}\n\`\`\`\n`,"utf8");return target;}
}
