import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { randomUUID } from "node:crypto";
import path from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { assertCoreResponse } from "./core-actions";
import { samePath } from "./workspace-lifecycle";
import { TerminalCommandNotStartedError, TerminalManager, type TerminalRecord } from "./session-workspace";

const fake = vi.hoisted(() => ({ spawn:vi.fn(), path:vi.fn(), persist:vi.fn(), remove:vi.fn(), append:vi.fn(),
  read:vi.fn(), fileOpen:vi.fn(), fileWrite:vi.fn(), fileClose:vi.fn(), stop:vi.fn(), files:new Map<string,Buffer>() }));
vi.mock("node-pty", () => ({spawn:fake.spawn}));
vi.mock("node:child_process", () => ({execFile:fake.stop}));
async function writeScript(file:string,value:string|Buffer){
  fake.files.set(file,Buffer.from(value).subarray(0,1));
  await fake.fileWrite(file);
  fake.files.set(file,Buffer.from(value));
}
vi.mock("node:fs/promises", () => ({
  mkdir:vi.fn(), realpath:fake.path, access:vi.fn(),
  stat:async (file:string) => ({isFile:()=>true,isDirectory:()=>true,size:fake.files.get(file)?.length || 0}),
  writeFile:async (file:string, value:string|Buffer, options?:{flag?:string}) => {
    if(options?.flag==="wx" && fake.files.has(file)) throw new Error("Existing file");
    if(options?.flag==="wx" && !file.endsWith(".log"))return writeScript(file,value);
    fake.files.set(file,Buffer.from(value));
  },
  appendFile:async(file:string,value:Buffer)=>{await fake.append(file,value);fake.files.set(file,Buffer.concat([fake.files.get(file) || Buffer.alloc(0),value]));},
  readFile:async(file:string)=>{fake.read(file);return fake.files.get(file)?.toString();},
  readdir:async(dir:string)=>[...fake.files.keys()].filter(file=>path.dirname(file)===dir).map(file=>path.basename(file)),
  open:async(file:string,mode:string,permissions?:number)=>{
    if(mode==="wx"){
      await fake.fileOpen(file,mode,permissions);
      if(fake.files.has(file))throw new Error("Existing file");
      fake.files.set(file,Buffer.alloc(0));
      return {writeFile:(body:string)=>writeScript(file,body),close:fake.fileClose};
    }
    const data=fake.files.get(file) || Buffer.alloc(0);
    return {stat:async()=>({size:data.length}),read:async(buffer:Buffer)=>({bytesRead:data.copy(buffer)}),close:vi.fn()};
  },
  rename:async(from:string,to:string)=>{await fake.persist(to);fake.files.set(to,fake.files.get(from)!);fake.files.delete(from);},
  rm:async(file:string)=>{await fake.remove(file);fake.files.delete(file);},
}));
function ptyDouble(pid:number) {
  let data:(value:string)=>void, end:(value:{exitCode:number})=>void;
  return {pid, write:vi.fn(), resize:vi.fn(), kill:vi.fn(), pause:vi.fn(), resume:vi.fn(),
    onData:(callback:typeof data)=>{data=callback;},onExit:(callback:typeof end)=>{end=callback;},
    output:(text:string)=>data(text),exit:(exitCode:number)=>end({exitCode})};
}
const source=readFileSync(path.join(__dirname,"main.ts"),"utf8");
const start=source.indexOf('ipcMain.handle("desktop:workbench",');
const end=source.indexOf('\nipcMain.handle(',start+1);
if(start<0 || end<0)throw new Error("Missing workbench handler");
const handler=new Function("deps", 'const {ipcMain, mainWindow, bridge, terminals, path, attachmentRoot, assertCoreResponse, samePath, coordinator, actions, TerminalCommandNotStartedError} = deps; '+stripTypeScriptTypes(source.slice(start,end)));
const projectRoot=path.resolve("项目 根目录"), sessionId="reply";
const ordinary={projectRoot,sessionId}, aio={...ordinary,assistantId:"aio" as const};
const request=(overrides:Record<string,unknown>={})=>({...ordinary, requestId:randomUUID(),code:"print('中文')\r\n\r\nprint('two')\r\n",language:"python",...overrides});
function setup(){
  const emit=vi.fn(); const terminals=new TerminalManager(emit);
  const webContents={mainFrame:{}};
  const trusted={sender:webContents,senderFrame:webContents.mainFrame};
  const bridge={getProjectRoot:vi.fn(()=>path.resolve("other project")),request:vi.fn(async(_action:string,owner:Record<string,unknown>)=>({
    type:"session",session:{id:owner.sessionId,metadata:{workspace_path:owner.projectRoot,assistant_id:owner.assistantId}},sessions:[]
  }))};
  const attachmentRoot=vi.fn((root:string)=>path.resolve(root));
  let handle!:(event:unknown,operation:string,payload:Record<string,unknown>)=>Promise<any>;
  handler({ipcMain:{handle:(_name:string,callback:typeof handle)=>{handle=callback;}},mainWindow:{webContents},bridge,terminals,path,attachmentRoot,assertCoreResponse,samePath,coordinator:{list:()=>[]},actions:async()=>[{id:"action",cwd:".",command:"echo manual",envRefs:[]}],TerminalCommandNotStartedError});
  const route=(op:string,payload:Record<string,unknown>,event:object=trusted)=>handle(event,op,payload);
  const run=(payload:Record<string,unknown>=request(),event?:object)=>route("terminal-run-block",payload,event);
  return {terminals,route,run,bridge,emit,trusted,attachmentRoot};
}
const devices:ReturnType<typeof ptyDouble>[]=[];
beforeEach(()=>{
  vi.resetAllMocks(); fake.files.clear(); devices.length=0;
  vi.stubEnv("PATH",path.resolve("mock bin"));
  fake.stop.mockImplementation((_exe:string,_args:string[],_options:unknown,callback:()=>void)=>callback());
  fake.path.mockImplementation(async (value:string)=>path.resolve(value));
  fake.spawn.mockImplementation(()=>{const device=ptyDouble(100+devices.length);devices.push(device);return device;});
});
afterEach(()=>vi.unstubAllEnvs());

it.each([ordinary,aio])("checks the original session without changing navigation ($assistantId)",async owner=>{
  const {bridge,run,attachmentRoot}=setup();const req=request(owner);
  const result=await run(req);
  expect(bridge.request).toHaveBeenCalledExactlyOnceWith("getSession",{...owner,select:false,markRead:false,limit:1});
  expect(attachmentRoot).toHaveBeenCalledWith(projectRoot);
  expect(result).toMatchObject({...owner,requestId:req.requestId,status:"submitted",language:"python",reused:false,
    terminal:{...owner,requestId:req.requestId,cwd:projectRoot,pid:100,state:"running"}});
  expect(result.terminal.assistantId).toBe("assistantId" in owner?owner.assistantId:undefined);
  expect(result).not.toHaveProperty("code");expect(result.terminal).not.toHaveProperty("command");
});
it.each([{projectRoot:undefined},{projectRoot:"."},{projectRoot:7},{sessionId:" "},{sessionId:12},{assistantId:"other"},{requestId:""},{requestId:"not-a-uuid"},{language:"ruby"},{language:"constructor"},{code:"   \r\n"},{code:"a\0b"},{code:4}])("rejects malformed block %j before fallback",async invalid=>{
  const {bridge,run,attachmentRoot}=setup();await expect(run(request(invalid))).rejects.toThrow(/invalid/i);
  expect(bridge.getProjectRoot).not.toHaveBeenCalled();expect(attachmentRoot).not.toHaveBeenCalled();
  expect(bridge.request).not.toHaveBeenCalled();expect(fake.spawn).not.toHaveBeenCalled();
});
it("denies subframes and other windows before session lookup",async()=>{
  const {run,trusted,bridge}=setup();
  for(const event of [{...trusted,sender:{}},{...trusted,senderFrame:{}}])await expect(run(request(),event)).rejects.toThrow(/frame/i);
  expect(bridge.request).not.toHaveBeenCalled();expect(fake.spawn).not.toHaveBeenCalled();
});
it.each([{id:"other"},{metadata:{}},{metadata:{workspace_path:path.resolve("other")}},{metadata:{workspace_path:projectRoot,assistant_id:"aio"}},{metadata:{workspace_path:projectRoot,assistant_id:"other"}}])("refuses mismatched native owner %j",async mismatch=>{
  const {run,bridge}=setup();bridge.request.mockResolvedValueOnce({type:"session",session:{id:sessionId,metadata:{workspace_path:projectRoot,assistant_id:undefined},...mismatch},sessions:[]} as any);
  await expect(run()).rejects.toThrow(/owner/i);expect(fake.spawn).not.toHaveBeenCalled();
});
it("refuses an AiO reply with ordinary metadata",async()=>{
  const {run,bridge}=setup();bridge.request.mockResolvedValueOnce({type:"session",session:{id:sessionId,metadata:{workspace_path:projectRoot,assistant_id:undefined}},sessions:[]});
  await expect(run(request(aio))).rejects.toThrow(/owner/i);expect(fake.spawn).not.toHaveBeenCalled();
});
it("admits one copy of the same concurrent request and rejects replay after exit",async()=>{
  const {run}=setup();const req=request();const results=await Promise.allSettled([run(req),run(req)]);
  expect(results.filter(r=>r.status==="fulfilled")).toHaveLength(1);expect(devices).toHaveLength(1);
  devices[0].exit(7);await expect(run({...req,code:"print(2)"})).rejects.toThrow(/already/i);expect(devices).toHaveLength(1);
});
it("reserves capacity before awaiting manual creation",async()=>{
  const {route}=setup();
  const results=await Promise.allSettled(Array.from({length:17},()=>route("terminal-create",ordinary)));
  expect(devices).toHaveLength(16);
  expect(results.filter(r=>r.status==="rejected" && /16/.test(String(r.reason)))).toHaveLength(1);
});
it("counts pending manual, action and block starts toward the same 16 slots",async()=>{
  const {route,run,terminals}=setup();
  const starts=Array.from({length:21},(_,i)=>i%3===0?run():i%3===1?route("terminal-create",ordinary):route("action-run",{...ordinary,id:"action",confirmed:true}));
  const results=await Promise.allSettled(starts);
  expect(devices).toHaveLength(16);expect(terminals.active()).toHaveLength(16);
  const refused=results.filter(r=>r.status==="rejected" && /16/.test(String(r.reason)) || r.status==="fulfilled" && r.value.status==="not-started" && /16/.test(r.value.error));
  expect(refused).toHaveLength(5);
  expect(await run()).toMatchObject({status:"not-started",error:expect.stringMatching(/16/)});devices[0].exit(0);await run();expect(terminals.active()).toHaveLength(16);
});

it("keeps busy and interactive terminals intact, then reuses only the drained script tab",async()=>{
  const {route,run}=setup();const manual=await route("terminal-create",ordinary);
  await route("terminal-write",{...ordinary,id:manual.id,data:"incomplete "});
  const a=await run();const input={...ordinary,id:a.terminal.id,requestId:a.requestId};
  await route("terminal-write",{...input,data:"answer\r"});
  devices[1].output("old output\r\n");const b=await run();expect(b.reused).toBe(false);
  devices[1].exit(7);const old=await route("terminal-read",input);
  expect(old.record.exitCode).toBe(7);expect(old.text).toBe("old output\r\n");
  const [c,d]=await Promise.all([run(),run()]);const reused=[c,d].filter(r=>r.reused);
  expect(reused).toHaveLength(1);expect(reused[0].terminal.id).toBe(a.terminal.id);
  expect(reused[0].terminal.logPath).toBe(a.terminal.logPath);expect(reused[0].terminal.pid).not.toBe(a.terminal.pid);
  expect(devices[0].write.mock.calls).toEqual([["incomplete "]]);expect(devices[1].write.mock.calls).toEqual([["answer\r"]]);
  const device=devices[reused[0].terminal.pid-100];expect(device.write).not.toHaveBeenCalled();
  devices[1].output("late old callback");devices[1].exit(9);device.output("next output");
  const next={...input,requestId:reused[0].requestId};const result=await route("terminal-read",next);
  expect(result.text).toContain("old output\r\n");expect(result.text).toContain("next output");expect(result.text).toContain("7");expect(result.text).not.toContain("late old callback");
  expect(result.record.state).toBe("running");
  for(const op of ["terminal-write","terminal-resize","terminal-read","terminal-close"]){
    for(const requestId of [undefined,a.requestId])await expect(route(op,{...input,requestId,data:"stale",cols:90,rows:20,confirmed:true})).rejects.toThrow(/conversation|changed/i);
  }
  expect(device.write).not.toHaveBeenCalled();expect(device.resize).not.toHaveBeenCalled();expect(device.kill).not.toHaveBeenCalled();
  await route("terminal-write",{...next,data:"\x03"});await route("terminal-resize",{...next,cols:80,rows:21});
  expect(device.write).toHaveBeenCalledExactlyOnceWith("\x03");expect(device.resize).toHaveBeenCalledExactlyOnceWith(80,21);
});
it("does not reuse a tab while prior output is still pending",async()=>{
  const {run,route}=setup();const first=await run();let finish!:()=>void;
  fake.append.mockImplementationOnce(()=>new Promise<void>(resolve=>{finish=resolve;}));
  devices[0].output("unflushed");devices[0].exit(0);
  const next=await run();expect(next.reused).toBe(false);
  finish();const read=await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  expect(read.text).toBe("unflushed");expect((await run()).terminal.id).toBe(first.terminal.id);
});
it.each([{assistantId:"aio"},{sessionId:"different"},{projectRoot:path.resolve("other")},{language:"javascript"}])("does not reuse across %j",async change=>{
  const {run,route}=setup();const first=await run();devices[0].exit(0);
  await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  const next=await run(request(change));expect(next.reused).toBe(false);expect(next.terminal.id).not.toBe(first.terminal.id);
});

it("scopes manual terminals, actions, live and historical access by assistant",async()=>{
  const {route,terminals}=setup();const manual=await route("terminal-create",ordinary);
  const task=await route("action-run",{...aio,id:"action",confirmed:true});
  expect(task.assistantId).toBe("aio");expect((await route("terminals",ordinary)).terminals).toEqual([manual]);
  expect((await route("terminals",aio)).terminals).toEqual([task]);expect(terminals.active()).toHaveLength(2);
  expect((await route("terminals",{projectRoot})).terminals).toEqual([]);
  for(const op of ["terminal-write","terminal-resize","terminal-read","terminal-close"]){
    await expect(route(op,{...ordinary,id:task.id,data:"wrong",cols:90,rows:40,confirmed:true})).rejects.toThrow(/conversation/i);
    await expect(route(op,{...aio,id:manual.id,data:"wrong",cols:90,rows:40,confirmed:true})).rejects.toThrow(/conversation/i);
  }
  devices[0].output("manual only");devices[1].output("action only");devices.forEach(device=>device.exit(0));
  await route("terminal-read",{...ordinary,id:manual.id});await route("terminal-read",{...aio,id:task.id});
  const cold=setup();expect((await cold.route("terminals",ordinary)).terminals.map((t:TerminalRecord)=>t.id)).toEqual([manual.id]);
  expect((await cold.route("terminals",aio)).terminals.map((t:TerminalRecord)=>t.id)).toEqual([task.id]);
  await expect(cold.route("terminal-read",{...ordinary,id:task.id})).rejects.toThrow(/conversation/i);
  expect((await cold.route("terminal-read",{...aio,id:task.id})).text).toBe("action only");expect(devices).toHaveLength(2);
});
it.each([ordinary,aio])("limits cold terminal resize to the stored owner and request ($assistantId)",async owner=>{
  const warm=setup();const result=await warm.run(request(owner));
  const selected={...owner,id:result.terminal.id,requestId:result.requestId,cols:94,rows:32};
  devices[0].output("preserved\r\n");
  if(!("assistantId" in owner))devices[0].exit(7);
  await warm.route("terminal-read",selected);
  const cold=setup();const list=await cold.route("terminals",owner);
  expect(list.active).toBe(0);expect(list.terminals[0].state).toBe("assistantId" in owner?"interrupted":"exited");
  for(const changed of [{id:"absent"},{projectRoot:path.resolve("elsewhere")},{sessionId:"other"},{assistantId:"assistantId" in owner?undefined:"aio"}]){
    await expect(cold.route("terminal-resize",{...selected,...changed})).rejects.toThrow(/conversation/i);
  }
  await expect(cold.route("terminal-resize",selected)).resolves.toEqual({resized:true});
  for(const requestId of [undefined,randomUUID()])await expect(cold.route("terminal-resize",{...selected,requestId})).rejects.toThrow(/changed/i);
  await expect(cold.route("terminal-write",{...selected,data:"ignored"})).rejects.toThrow(/conversation/i);
  await expect(cold.route("terminal-close",{...selected,confirmed:true})).rejects.toThrow(/conversation/i);
  expect((await cold.route("terminal-read",selected)).text).toBe("preserved\r\n");
  await cold.terminals.closeAll();expect(fake.spawn).toHaveBeenCalledTimes(1);
  for(const call of [devices[0].resize,devices[0].write,devices[0].kill,fake.stop,cold.emit])expect(call).not.toHaveBeenCalled();
  if("assistantId" in owner)devices[0].exit(0);
  await warm.terminals.closeAll();
});
it("cold history never spawns or marks a recorded command tab reusable",async()=>{
  const {route,run}=setup();const first=await run();devices[0].exit(7);
  await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  const cold=setup();const list=await cold.route("terminals",ordinary);expect(list.terminals[0]).toMatchObject({exitCode:7,state:"exited"});
  expect(devices).toHaveLength(1);expect((await cold.run()).reused).toBe(false);
});
it("does not replay after uncertain post-spawn metadata failure",async()=>{
  const {terminals,run}=setup();const req=request();fake.persist.mockRejectedValueOnce(new Error("cannot persist"));
  await expect(run(req)).rejects.toThrow(/cannot persist/);await expect(run(req)).rejects.toThrow(/already/i);
  expect(devices).toHaveLength(1);expect(terminals.active()).toHaveLength(1);
});
it("stops pending launches when closing",async()=>{
  const {run,terminals}=setup();let resume!:(path:string)=>void;
  fake.path.mockImplementationOnce(()=>new Promise<string>(resolve=>{resume=resolve;}));
  const start=run();await vi.waitFor(()=>expect(resume).toBeTypeOf("function"));
  const closing=terminals.closeAll();resume(projectRoot);expect(await start).toMatchObject({status:"not-started",error:expect.stringMatching(/clos/i)});await closing;
  expect(devices).toHaveLength(0);
});
it("does not spawn when the project root disappears or redirects",async()=>{
  const {run}=setup();fake.path.mockRejectedValueOnce(new Error("project missing"));expect(await run()).toMatchObject({status:"not-started",error:"project missing"});
  fake.path.mockResolvedValueOnce(path.resolve("elsewhere"));expect(await run()).toMatchObject({status:"not-started",error:expect.stringMatching(/directory|project|root/i)});
  expect(devices).toHaveLength(0);
});
it("surfaces a missing interpreter without a default shell fallback",async()=>{
  const {run}=setup();fake.path.mockImplementation(async (value:string)=>{if(/python/i.test(path.basename(value)))throw Object.assign(new Error("missing"),{code:"ENOENT"});return path.resolve(value);});
  expect(await run()).toMatchObject({status:"not-started",error:expect.stringMatching(/python/i)});expect(devices).toHaveLength(0);
});
it("keeps a possibly spawned command non-replayable after synchronous PTY failure",async()=>{
  const {run,route}=setup();await route("terminal-create",ordinary);const req=request();
  fake.spawn.mockImplementationOnce(()=>{throw new Error("interpreter unavailable");});
  await expect(run(req)).rejects.toThrow(/interpreter unavailable/);
  await expect(run(req)).rejects.toThrow(/already been submitted/i);expect(fake.spawn).toHaveBeenCalledTimes(2);
  expect([...fake.files.keys()].some(file=>file.endsWith(".py"))).toBe(false);expect(devices[0].write).not.toHaveBeenCalled();
});

const windows=process.platform==="win32";
it("keeps an AiO conversation with no project binding out of the user terminal",async()=>{
  const {bridge,run}=setup();bridge.request.mockResolvedValueOnce({type:"session",session:{id:sessionId,metadata:{assistant_id:"aio"}},sessions:[]} as any);
  await expect(run(request(aio))).rejects.toThrow(/owner/i);expect(devices).toHaveLength(0);
});
it("keeps one stop request while a confirmed close and quit race",async()=>{
  const {terminals,route,run}=setup();const first=await run();
  const closing=route("terminal-close",{...ordinary,id:first.terminal.id,requestId:first.requestId,confirmed:true});
  const quit=terminals.closeAll();await new Promise(resolve=>setImmediate(resolve));
  expect(fake.stop.mock.calls.length+devices[0].kill.mock.calls.length).toBe(1);
  devices[0].exit(7);await Promise.all([closing,quit]);expect(terminals.active()).toEqual([]);
  expect([...fake.files.keys()].some(file=>file.endsWith(".py"))).toBe(false);
});
it("rejects redirected terminal storage before script creation",async()=>{
  const {run}=setup();fake.path.mockImplementation(async (value:string)=>path.basename(value)==="terminals"?path.resolve("other"):path.resolve(value));
  expect(await run()).toMatchObject({status:"not-started",error:expect.stringMatching(/directory/)});expect(fake.fileOpen).not.toHaveBeenCalled();expect(devices).toHaveLength(0);
});
it("reports failed cleanup and leaves that tab ineligible for reuse",async()=>{
  const {route,run,emit}=setup();const first=await run();
  fake.remove.mockImplementation(async(file:string)=>{if(file.endsWith(".py"))throw new Error("cannot remove script");});
  devices[0].exit(0);await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  expect(emit).toHaveBeenCalledWith(expect.objectContaining({type:"terminal.error",requestId:first.requestId,error:expect.stringContaining("cannot remove script")}));
  expect((await run()).reused).toBe(false);
});
it.runIf(windows)("uses a UTF-8 BOM for Windows PowerShell when pwsh is absent",async()=>{
  const {run}=setup();fake.path.mockImplementation(async (value:string)=>{if(path.basename(value)==="pwsh.exe")throw Object.assign(new Error("missing"),{code:"ENOENT"});return path.resolve(value);});
  const code="Write-Output '中文'\r\n";await run(request({language:"powershell",code}));
  const [exe,args]=fake.spawn.mock.calls[0];expect(path.basename(exe)).toBe("powershell.exe");
  expect(fake.files.get(path.join(projectRoot,args[3]))).toEqual(Buffer.from("\ufeff"+code));
});
it("cleans up an exclusively created partial script on write failure",async()=>{
  const {run}=setup();fake.fileWrite.mockRejectedValueOnce(new Error("disk full"));
  expect(await run()).toMatchObject({status:"not-started",error:"disk full"});
  expect([...fake.files.keys()].filter(file=>file.endsWith(".py"))).toEqual([]);
  expect(fake.fileClose).toHaveBeenCalledTimes(1);expect(devices).toHaveLength(0);
});
it("never removes someone else's script after an exclusive create conflict",async()=>{
  const {run}=setup();fake.fileOpen.mockImplementationOnce((file:string)=>fake.files.set(file,Buffer.from("keep")));
  expect(await run()).toMatchObject({status:"not-started",error:"Existing file"});
  expect([...fake.files.values()].map(value=>value.toString())).toEqual(["keep"]);
  expect(fake.remove).not.toHaveBeenCalled();expect(devices).toHaveLength(0);
});
it("drains a pending script before closeAll resolves",async()=>{
  const {run,terminals}=setup();let resume!:()=>void;
  fake.fileWrite.mockImplementationOnce(()=>new Promise<void>(resolve=>{resume=resolve;}));
  const start=run();await vi.waitFor(()=>expect(resume).toBeTypeOf("function"));
  let done=false;const closing=terminals.closeAll().then(()=>{done=true;});
  await new Promise(resolve=>setImmediate(resolve));const early=done;
  resume();expect(await start).toMatchObject({status:"not-started",error:expect.stringMatching(/closing/)});await closing;
  expect(early).toBe(false);expect(done).toBe(true);expect(devices).toHaveLength(0);
  expect([...fake.files.keys()].some(file=>file.endsWith(".py"))).toBe(false);
});
it.each([true,false])("awaits script exit and final persistence at quit, already exited=%s",async exited=>{
  const {run,terminals}=setup();const first=await run(request(aio));let resume!:()=>void;
  fake.persist.mockImplementationOnce(()=>new Promise<void>(resolve=>{resume=resolve;}));
  devices[0].output("last output");if(exited)devices[0].exit(7);
  let done=false;const closing=terminals.closeAll().then(()=>{done=true;});
  await new Promise(resolve=>setImmediate(resolve));const beforeExit=done;
  if(!exited)devices[0].exit(7);
  await vi.waitFor(()=>expect(resume).toBeTypeOf("function"));const beforeDrain=done;
  resume();await closing;
  expect([beforeExit,beforeDrain,done]).toEqual([false,false,true]);
  expect(fake.files.get(first.terminal.logPath)?.toString()).toBe("last output");
  expect(JSON.parse(fake.files.get(first.terminal.logPath+".json")!.toString())).toMatchObject({exitCode:7,requestId:first.requestId});
  expect([...fake.files.keys()].some(file=>file.endsWith(".py"))).toBe(false);
  expect(fake.stop.mock.calls.length+devices[0].kill.mock.calls.length).toBe(exited?0:1);
});
it.runIf(windows)("rejects a Windows root relative to the current drive",async()=>{
  const {bridge,run}=setup();await expect(run(request({projectRoot:"\\folder"}))).rejects.toThrow(/invalid/i);
  expect(bridge.request).not.toHaveBeenCalled();expect(devices).toHaveLength(0);
});
it.each(["bash","sh","powershell","cmd","python","javascript"])("passes a whole %s script via a generated path, preserves input and reports exit",async language=>{
  const {run,route,emit}=setup();const code="first '中文' \"\\path with spaces\"\r\n\r\nsecond line\r\n";
  if(language==="cmd" && !windows){expect(await run(request({language,code}))).toMatchObject({status:"not-started",error:expect.stringMatching(/cmd/i)});return;}
  const result=await run(request({language,code}));
  const [exe,args,options]=fake.spawn.mock.calls[0];
  expect(path.isAbsolute(exe)).toBe(true);expect(options.cwd).toBe(projectRoot);
  const names:Record<string,RegExp>={bash:/^bash$/,sh:/^sh$/,powershell:/^(powershell|pwsh)$/,cmd:/^cmd$/,python:/^python3?$/,javascript:/^node$/};
  expect(path.basename(exe).replace(/\.exe$/i,"")).toMatch(names[language]);
  const ext:Record<string,string>={bash:"bash",sh:"sh",powershell:"ps1",cmd:"cmd",python:"py",javascript:"js"};
  const scripts=[...fake.files.keys()].filter(name=>name.endsWith("."+ext[language]));expect(scripts).toHaveLength(1);
  const file=scripts[0];expect(path.dirname(file)).toBe(path.join(projectRoot,".reverie","desktop","terminals"));
  expect(fake.fileOpen).toHaveBeenCalledExactlyOnceWith(file,"wx",0o600);
  const relative=path.relative(projectRoot,file);
  expect(args).toEqual(language==="powershell"?["-NoLogo","-NoProfile","-File",relative]:
    language==="cmd"?["/d","/q","/v:off","/c","chcp 65001>nul && "+relative]:[relative.split(path.sep).join("/")]);
  expect(fake.files.get(file)?.toString().replace(/^\uFEFF/,"")).toBe(["sh","bash"].includes(language)?code.replace(/\r\n/g,"\n"):code);
  expect(args.join(" ")).toContain(path.basename(file));expect(args.join(" ")).not.toContain("first");
  expect(args.join(" ")).not.toContain(projectRoot);expect(devices[0].write).not.toHaveBeenCalled();
  devices[0].output("stdout\r\nstderr\r\n");devices[0].exit(7);
  const tail=await route("terminal-read",{...ordinary,id:result.terminal.id,requestId:result.requestId});
  expect(tail.text).toBe("stdout\r\nstderr\r\n");expect(tail.record.exitCode).toBe(7);
  expect(emit).toHaveBeenCalledWith(expect.objectContaining({type:"terminal.exit",terminalId:result.terminal.id,requestId:result.requestId,record:expect.objectContaining({exitCode:7})}));
  expect(fake.files.has(file)).toBe(false);
});

it("interpreter identity keeps different Python environments separate even with one shared target",async()=>{
  const {run,route}=setup();const exe=windows?"python.exe":"python3";
  const a=path.resolve("env A","bin"), b=path.resolve("环境 B","bin"), target=path.resolve("system",exe);
  fake.path.mockImplementation(async(value:string)=>path.basename(value)===exe?target:path.resolve(value));
  vi.stubEnv("PATH",a);const first=await run();devices[0].exit(0);
  await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  vi.stubEnv("PATH",b);const second=await run();
  expect(second.reused).toBe(false);expect(second.terminal.id).not.toBe(first.terminal.id);
  const entries=[path.join(a,exe),path.join(b,exe)];
  expect(fake.spawn.mock.calls.map(call=>call[0])).toEqual(entries);
  expect([first.terminal.shell,second.terminal.shell]).toEqual(entries);
});
it("interpreter identity keeps the sh invocation name when it links to bash",async()=>{
  const {run}=setup();const entry=path.resolve("mock bin",windows?"sh.exe":"sh"), target=path.resolve("system",windows?"bash.exe":"bash");
  fake.path.mockImplementation(async(value:string)=>value===entry?target:path.resolve(value));
  const result=await run(request({language:"sh",code:"echo ok"}));
  expect(fake.path).toHaveBeenCalledWith(entry);expect(fake.spawn.mock.calls[0][0]).toBe(entry);
  expect(result.terminal.shell).toBe(entry);
});
it("interpreter identity reuses a drained tab only while the same entry keeps the same target",async()=>{
  const {run,route}=setup();const exe=windows?"python.exe":"python3";
  let target=path.resolve("system A",exe);
  fake.path.mockImplementation(async(value:string)=>path.basename(value)===exe?target:path.resolve(value));
  const first=await run();devices[0].exit(0);
  await route("terminal-read",{...ordinary,id:first.terminal.id,requestId:first.requestId});
  const second=await run();expect(second.reused).toBe(true);expect(second.terminal.id).toBe(first.terminal.id);
  devices[1].exit(0);await route("terminal-read",{...ordinary,id:second.terminal.id,requestId:second.requestId});
  target=path.resolve("system B",exe);const third=await run();
  expect(third.reused).toBe(false);expect(third.terminal.id).not.toBe(first.terminal.id);
  expect(third.terminal.shell).toBe(first.terminal.shell);
});
it.runIf(windows)("interpreter identity skips PATH entries relative to the current drive",async()=>{
  const {run}=setup();const bin=path.resolve("absolute bin");
  vi.stubEnv("PATH",["\\relative",bin].join(path.delimiter));await run();
  expect(fake.path).not.toHaveBeenCalledWith("\\relative\\python.exe");
  expect(fake.spawn.mock.calls[0][0]).toBe(path.join(bin,"python.exe"));
});

it("late subscription keeps the final exit when initial metadata is still being written",async()=>{
  const {run,route,terminals}=setup();let resume!:()=>void;
  fake.persist.mockImplementationOnce(()=>new Promise<void>(resolve=>{resume=resolve;}));
  const started=run();await vi.waitFor(()=>expect(resume).toBeTypeOf("function"));
  devices[0].output("fast exit\r\n");devices[0].exit(7);resume();
  const ack=await started;await terminals.closeAll();
  const read=await route("terminal-read",{...ordinary,id:ack.terminal.id,requestId:ack.requestId});
  expect(read).not.toHaveProperty("persistenceError");expect(read.text).toBe("fast exit\r\n");
  expect(read.record).toMatchObject({state:"exited",exitCode:7,requestId:ack.requestId});
  expect(JSON.parse(fake.files.get(ack.terminal.logPath+".json")!.toString())).toEqual(read.record);
  expect(fake.spawn).toHaveBeenCalledTimes(1);expect(fake.stop).not.toHaveBeenCalled();
});
it.each(["append","exit metadata","cleanup"])("late subscription retains %s failure along with remaining output",async kind=>{
  const {run,route,emit}=setup();const req=request(aio);const ack=await run(req);
  const selected={...aio,id:ack.terminal.id,requestId:ack.requestId};
  const reason=new Error(kind+" failed");
  if(kind==="append"){fake.append.mockRejectedValueOnce(reason);devices[0].output("lost");}
  if(kind==="exit metadata")fake.persist.mockRejectedValueOnce(reason);
  if(kind==="cleanup")fake.remove.mockImplementation(async(file:string)=>{if(file.endsWith(".py"))throw reason;});
  devices[0].output("retained\r\n");devices[0].exit(7);
  const read=await route("terminal-read",selected);
  expect(emit).toHaveBeenCalledWith(expect.objectContaining({type:"terminal.error",requestId:req.requestId,error:String(reason)}));
  expect(read).toMatchObject({record:{state:"exited",exitCode:7,requestId:req.requestId},text:"retained\r\n",persistenceError:String(reason)});
  expect(await route("terminal-read",selected)).toEqual(read);
  expect(JSON.stringify(await route("terminals",aio))).not.toContain(reason.message);
  expect(fake.files.get(ack.terminal.logPath+".json")!.toString()).not.toContain(reason.message);
  await expect(route("terminal-read",{...selected,assistantId:undefined})).rejects.toThrow(/conversation/);
  await expect(route("terminal-read",{...selected,requestId:randomUUID()})).rejects.toThrow(/changed/);
  await expect(run(req)).rejects.toThrow(/already/);expect(devices).toHaveLength(1);
  const next=await run(request(aio));expect(next.reused).toBe(false);expect(next.terminal.id).not.toBe(selected.id);
  expect(await route("terminal-read",{...aio,id:next.terminal.id,requestId:next.requestId})).not.toHaveProperty("persistenceError");
});
it("late subscription exposes an initial metadata failure without accepting a repeat submission",async()=>{
  const {run,route,terminals}=setup();const req=request();fake.persist.mockRejectedValueOnce(new Error("record unavailable"));
  await expect(run(req)).rejects.toThrow("record unavailable");const [record]=terminals.active();devices[0].exit(0);
  expect(await route("terminal-read",{...ordinary,id:record.id,requestId:req.requestId})).toMatchObject({
    persistenceError:"Error: record unavailable",record:{state:"exited",exitCode:0}});
  await expect(run(req)).rejects.toThrow(/already/);expect(fake.spawn).toHaveBeenCalledTimes(1);
});
it("does not reopen live metadata during an exit refresh on Windows",async()=>{
  const {run,terminals}=setup();
  const ack=await run();
  devices[0].exit(0);
  expect(await terminals.load(projectRoot,sessionId)).toContainEqual(expect.objectContaining({id:ack.terminal.id,exitCode:0}));
  expect(fake.read).not.toHaveBeenCalledWith(ack.terminal.logPath+".json");
  await terminals.closeAll();
});
it("ignores only the native exit race when fitting a finished command",async()=>{
  const {run,route}=setup();
  const ack=await run();
  const target={...ordinary,id:ack.terminal.id,requestId:ack.requestId,cols:80,rows:24};
  devices[0].resize.mockImplementationOnce(()=>{throw new Error("Cannot resize a pty that has already exited");});
  await route("terminal-resize",target);
  devices[0].resize.mockImplementationOnce(()=>{throw new Error("invalid dimensions");});
  await expect(route("terminal-resize",target)).rejects.toThrow("invalid dimensions");
  devices[0].exit(0);
});

it.skipIf(process.platform !== "win32")("accepts the same native drive path but refuses a different prefixed directory", async () => {
  const {run,bridge}=setup();
  const prefixed=path.toNamespacedPath(projectRoot);
  expect(prefixed).not.toBe(projectRoot);
  bridge.request.mockResolvedValueOnce({type:"session",session:{id:sessionId,metadata:{workspace_path:prefixed,assistant_id:undefined}},sessions:[]});
  await expect(run()).resolves.toMatchObject({terminal:{projectRoot,sessionId}});
  bridge.request.mockResolvedValueOnce({type:"session",session:{id:sessionId,metadata:{workspace_path:prefixed+"-other",assistant_id:undefined}},sessions:[]});
  await expect(run()).rejects.toThrow(/owner/i);
  expect(devices).toHaveLength(1);
});

it("reports a definite pre-spawn failure and permits a later explicit retry of that request",async()=>{
  const {run}=setup();const req=request();
  fake.path.mockImplementation(async (value:string)=>{if(/python/i.test(path.basename(value)))throw Object.assign(new Error("missing"),{code:"ENOENT"});return path.resolve(value);});
  const failure=await run(req);
  expect(failure).toMatchObject({...ordinary,requestId:req.requestId,language:"python",status:"not-started",error:expect.stringMatching(/python/i)});
  expect(failure).not.toHaveProperty("terminal");expect(fake.spawn).not.toHaveBeenCalled();
  fake.path.mockImplementation(async (value:string)=>path.resolve(value));
  expect(await run(req)).toMatchObject({requestId:req.requestId,status:"submitted"});
  expect(devices).toHaveLength(1);
});
