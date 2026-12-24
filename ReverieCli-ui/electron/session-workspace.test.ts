import { mkdtemp, readFile, rm, appendFile, writeFile, stat } from "node:fs/promises";
import path from "node:path";
import { tmpdir } from "node:os";
import { afterEach, expect, it } from "vitest";
import { RunJournal, saveActions, actions, saveGoal, loadGoal, goalInstructions, appendLog, readLogTail, atomicJson, LOG_FILE_BYTES, LOG_REPLAY_BYTES } from "./session-workspace";
const roots:string[]=[];
async function fixture(){const root=await mkdtemp(path.join(tmpdir(),"reverie-journal-"));roots.push(root);return root;}
afterEach(async()=>{for(const root of roots.splice(0)){if(!path.resolve(root).startsWith(path.resolve(tmpdir())+path.sep))throw new Error("Unsafe cleanup");await rm(root,{recursive:true,force:true});}});
it("serializes notification snapshots in enqueue order",async()=>{
  const root=await fixture();const file=path.join(root,"notifications.json");const notifications:number[]=[];
  const writes=Array.from({length:100},(_,index)=>{notifications.push(index);return atomicJson(file,notifications);});
  await Promise.all(writes);expect(JSON.parse(await readFile(file,"utf8"))).toEqual(Array.from({length:100},(_,index)=>index));
});
it("recovers unfinished runs conservatively and exports ordered evidence without credentials",async()=>{const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"session",{prompt:"api_key=hidden-secret",authorization:"Bearer hidden-token"},"actual model");await journal.update(record.id,{state:"running"});journal.event(record.id,{type:"tool.start",command:"https://user:pass@example.invalid",args:{password:"private"}});journal.event(record.id,{type:"tool.end",exit_code:7});await journal.update(record.id,{});await appendFile(path.join(root,".reverie/desktop/runs",`${record.id}.json.jsonl`),'{"partial":');const rebooted=new RunJournal();const recovered=await rebooted.detail(root,record.id);expect(recovered.state).toBe("interrupted");expect(recovered.unknownEffects).toContain("never replays");expect(recovered.events?.map(value=>value.type)).toEqual(["tool.start","tool.end"]);const exported=await readFile(await rebooted.export(root,record.id),"utf8");expect(exported).not.toContain("hidden-secret");expect(exported).not.toContain("hidden-token");expect(exported).not.toContain("user:pass");expect(exported).not.toContain('"private"');expect(exported).toContain("[redacted]");});
it.each(["queued","running","paused","waiting_pause"])("preserves the original native-queued task identity despite a local %s interruption projection",async state=>{
  const root=await fixture();const journal=new RunJournal();const input={prompt:"Original\r\n原文 😀",assistantId:"aio"};
  const record=await journal.start(root,"owner",input,"original model");
  const retained={executionRoot:path.join(root,"retained-task"),taskWorkspaceId:"original-task",beforeRef:`refs/reverie/runs/${record.id}/before`};
  await journal.update(record.id,{state,...retained});
  const rebooted=new RunJournal();expect((await rebooted.list(root))[0].state).toBe("interrupted");
  const restored=await rebooted.start(root,"owner",input,"original model",record.id);
  expect(restored).toMatchObject({id:record.id,createdAt:record.createdAt,state:"queued",input,...retained});
  const saved=JSON.parse(await readFile(path.join(root,".reverie","desktop","runs",`${record.id}.json`),"utf8"));
  expect(saved).toMatchObject(retained);
});
it.each(["completed","cancelled","failed","interrupted","waiting_user"])("refuses to overwrite a terminal or explicitly interrupted %s journal during queued restoration",async state=>{
  const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"owner",{prompt:"Original"},"model");
  await journal.finish(record.id,{retained:true},state);
  const file=path.join(root,".reverie","desktop","runs",`${record.id}.json`);const before=await readFile(file);
  await expect(new RunJournal().start(root,"owner",{prompt:"Original"},"model",record.id)).rejects.toThrow("Only the original native-queued task may resume.");
  expect(await readFile(file)).toEqual(before);
});
it("rejects a duplicate queued restoration without replacing an active run or its pending evidence",async()=>{
  const root=await fixture();const journal=new RunJournal();const input={prompt:"Original"};const record=await journal.start(root,"owner",input,"model");
  journal.event(record.id,{type:"tool.end",effect:"retained once"});await journal.update(record.id,{state:"running"});
  const file=path.join(root,".reverie","desktop","runs",`${record.id}.json`);const before=await readFile(file);
  await expect(journal.start(root,"owner",input,"model",record.id)).rejects.toThrow("already active");
  expect(await readFile(file)).toEqual(before);
  await journal.finish(record.id,{success:true},"completed");const detail=await journal.detail(root,record.id);
  expect(detail.state).toBe("completed");expect(detail.events?.map(event=>event.effect)).toEqual(["retained once"]);
});
it("admits only one overlapping restoration of the same original queued task",async()=>{
  const root=await fixture();const original=new RunJournal();const input={prompt:"Original"};const record=await original.start(root,"owner",input,"model");
  const retained={executionRoot:path.join(root,"retained-task"),taskWorkspaceId:"original-task",beforeRef:`refs/reverie/runs/${record.id}/before`};await original.update(record.id,retained);
  const rebooted=new RunJournal();const restored=await Promise.allSettled([rebooted.start(root,"owner",input,"model",record.id),rebooted.start(root,"owner",input,"model",record.id)]);
  expect(restored.filter(result=>result.status==="fulfilled")).toHaveLength(1);
  expect(restored.filter(result=>result.status==="rejected")).toHaveLength(1);
  expect(await rebooted.detail(root,record.id)).toMatchObject({id:record.id,createdAt:record.createdAt,state:"queued",...retained});
  await rebooted.finish(record.id,{success:true},"completed");
});
it.each(["session","project"])("refuses a mismatched %s journal owner without replacing its saved bytes",async kind=>{
  const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"owner",{prompt:"Original"},"model");
  const file=path.join(root,".reverie","desktop","runs",`${record.id}.json`);
  if(kind==="project")await writeFile(file,JSON.stringify({...record,projectRoot:path.join(root,"different")}));
  const before=await readFile(file);
  await expect(new RunJournal().start(root,kind==="session"?"different":"owner",{prompt:"Original"},"model",record.id)).rejects.toThrow("Only the original native-queued task may resume.");
  expect(await readFile(file)).toEqual(before);
});
it("persists explicit action configuration and user verification without executing commands",async()=>{const root=await fixture();const action={id:"initialize",name:"Initialize",command:"exit 7",cwd:".",envRefs:["TEST_TOKEN"],kind:"initialize" as const};await saveActions(root,[action]);expect(await actions(root)).toEqual([action]);await expect(saveActions(root,[{...action,cwd:"../outside"}])).rejects.toThrow("relative");await expect(saveActions(root,[{...action,envRefs:["TOKEN=value"]}])).rejects.toThrow("names");const goal={title:"Goal",conditions:"Real tests pass",steps:[{id:"step",text:"Test",state:"verified" as const,source:"user"}],validationCommands:"exit 0",revisions:[]};await saveGoal(root,"first",goal);expect(await loadGoal(root,"first")).toEqual(goal);expect(await loadGoal(root,"second")).toBeNull();});
it("loads the saved goal for its owner with explicit manual verification states",async()=>{
  const root=await fixture();const goal={title:"Fix actual bug",conditions:"Runtime must pass",steps:[{id:"one",text:"Run tests",state:"implemented" as const,source:"user"}],validationCommands:"npm test",revisions:[]};
  await saveGoal(root,"owner",goal);const text=goalInstructions(await loadGoal(root,"owner"));expect(text).toContain(goal.conditions);expect(text).toContain("[implemented] Run tests");expect(text).toContain("user-reported, not proof");expect(goalInstructions(await loadGoal(root,"other"))).toBe("");
});
it("rotates long and legacy logs and replays a bounded UTF-8 tail",async()=>{
  const root=await fixture();const log=path.join(root,"output.log");await writeFile(log,"旧记录 😀\n".repeat(1000000));
  await appendLog(log,"最新记录 😀\n".repeat(10000));expect((await stat(`${log}.previous`)).size).toBeLessThanOrEqual(LOG_FILE_BYTES);
  const tail=await readLogTail(log);expect(tail.truncated).toBe(true);expect(Buffer.byteLength(tail.text)).toBeLessThanOrEqual(LOG_REPLAY_BYTES);expect(tail.text).not.toContain("�");expect(tail.text).toContain("最新记录");
  await appendLog(log,"a".repeat(LOG_FILE_BYTES));await appendLog(log,"end\n");expect((await stat(log)).size).toBeLessThanOrEqual(LOG_FILE_BYTES);expect((await stat(`${log}.previous`)).size).toBeLessThanOrEqual(LOG_FILE_BYTES);
});
it("retains bounded complete journal events and marks oversized evidence explicitly",async()=>{
  const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"owner",{prompt:"test"},"model");
  for(let index=0;index<12;index++){journal.event(record.id,{type:"tool.end",index,content:"x".repeat(800000)});await journal.update(record.id,{});}
  journal.event(record.id,{type:"tool.end",content:"y".repeat(2*LOG_REPLAY_BYTES)});await journal.finish(record.id,{success:true},"completed");
  const detail=await journal.detail(root,record.id);expect(detail.logTruncated).toBe(true);expect(detail.events?.at(-1)?.type).toBe("run.event-truncated");expect(detail.events?.some(event=>event.type==="tool.end")).toBe(true);expect(Buffer.byteLength(JSON.stringify(detail.events))).toBeLessThanOrEqual(LOG_REPLAY_BYTES);
});
it("records burst loss explicitly without growing the pending disk queue",async()=>{
  const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"owner",{},"model");
  for(let index=0;index<50;index++)journal.event(record.id,{type:"tool.end",index,content:"x".repeat(800000)});
  await journal.finish(record.id,{success:true},"completed");const detail=await journal.detail(root,record.id);
  expect(detail.events?.at(-1)?.type).toBe("run.events-dropped");expect(detail.events?.at(-1)?.events).toBe(48);
  expect((await stat(path.join(root,".reverie/desktop/runs",`${record.id}.json.jsonl`))).size).toBeLessThan(2*LOG_REPLAY_BYTES);
});
it("keeps the first complete current event when only the previous log is omitted",async()=>{
  const root=await fixture();const file=path.join(root,"events.jsonl");const event=JSON.stringify({type:"first",body:"x".repeat(LOG_REPLAY_BYTES-Buffer.byteLength(JSON.stringify({type:"first",body:""})+"\n"))})+"\n";
  await writeFile(`${file}.previous`,"old\n");await writeFile(file,event);
  expect((await readLogTail(file,true)).text.startsWith('{"type":"first"')).toBe(true);
});
it("keeps desktop delivery in journal exports without copying private tool content",async()=>{
  const root=await fixture();const journal=new RunJournal();const record=await journal.start(root,"owner",{},"model");
  const disposition={delivery:"delivered_unverified",retry:"unsafe"};
  const event={type:"tool_end",tool_name:"computer_clipboard_set",arguments:{text:"private clipboard"},output:JSON.stringify({ok:true,data:{text:"private clipboard",image:"private base64",disposition,complete:false}}),success:true};
  const original=structuredClone(event);journal.event(record.id,event);
  journal.event(record.id,{type:"tool_end",tool_name:"type_text",arguments:{text:"private input"},error:JSON.stringify({ok:false,error:{code:"TIMEOUT",message:"private input",disposition}})});
  await journal.finish(record.id,{success:true},"completed");
  const detail=await journal.detail(root,record.id);
  expect(detail.events?.[0]?.output).toEqual({disposition,complete:false});
  expect(event).toEqual(original);
  const exported=await readFile(await journal.export(root,record.id),"utf8");
  expect(exported).not.toContain("private clipboard");expect(exported).not.toContain("private base64");expect(exported).not.toContain("private input");
  expect(exported).toContain("delivered_unverified");expect(exported).toContain("unsafe");expect(exported).toContain("TIMEOUT");
});
