// Isolated native RC 1.0 bridge. This plugin only logs to its own temporary test
// directory and echoes JSON. No provider, external program, network or shell.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import {DatabaseSync} from 'node:sqlite';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {startBridge} from './rust-bridge-client.mjs';

// Use a short output root on Windows. The fixed package path contains two SHA-256s.
// node scripts/verification/rust-plugin-tool-sdk-smoke.mjs <cli> .runtime/rc [strict|full_access]
const [binary,destination,permissionMode='strict'] = process.argv.slice(2);
assert(['strict','full_access'].includes(permissionMode));
assert(binary && destination);
fs.mkdirSync(destination,{recursive:true});
// A separate parent passes only synthetic settings plus OS essentials. No private
// configuration or provider credential is required to test either RC phase.
if(process.argv[5]!=='--fixture-child'){
  const tmp=fs.mkdtempSync(path.resolve(destination,'tmp-'));
  const system=process.env.SystemRoot;
  const env={
    REVERIE_RC_PARENT_SENTINEL:'synthetic-only',
    REVERIE_RC_DECLARED_SENTINEL:'parent-must-not-override',
    HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TMPDIR:tmp,TEMP:tmp,TMP:tmp,
    PATH:process.platform==='win32'
      ? [path.dirname(process.execPath),path.join(system,'System32'),system].join(';')
      : path.dirname(process.execPath)+':/usr/bin:/bin',
    ...(process.platform==='win32'
      ? {SystemRoot:system,windir:system,ComSpec:path.join(system,'System32','cmd.exe')}
      : {LANG:'C',LC_CTYPE:'C'}),
  };
  const result=spawnSync(process.execPath,[
    fileURLToPath(import.meta.url),binary,destination,permissionMode,'--fixture-child',
  ],{env,stdio:'inherit',windowsHide:true,timeout:240000});
  if(result.error)throw result.error;
  process.exit(result.status??1);
}
assert.equal(process.env.REVERIE_RC_PARENT_SENTINEL,'synthetic-only');
const root=fs.mkdtempSync(path.resolve(destination,'case-'));
const project=path.join(root,'project'), foreign=path.join(root,'other'), app=path.join(root,'app'), source=path.join(root,'package');
const audit=path.join(root,'rc.jsonl');
for(const dir of [project,foreign,path.join(app,'.reverie'),source])fs.mkdirSync(dir,{recursive:true});
const save=(file,data)=>fs.writeFileSync(file,JSON.stringify(data,null,2));
const records=()=>fs.existsSync(audit)?fs.readFileSync(audit,'utf8').trim().split(/\r?\n/).filter(Boolean).map(row=>JSON.parse(row)):[];
const commands=[
  {name:'echo',description:'Echo a single string.',parameters:{type:'object',properties:{text:{type:'string'}},required:['text'],additionalProperties:false}},
  {name:'hidden',description:'Never exposed.',expose_as_tool:false,parameters:{type:'object'}},
  {name:'other',description:'Not available in Reverie.',include_modes:['gamer'],parameters:{type:'object'}},
];
const handshake={protocol_version:'1.0',plugin_id:'fixture-runtime',display_name:'Fixture Runtime',version:'1.0.0',runtime_family:'fixture',commands};
fs.writeFileSync(path.join(source,'fixture.cjs'),[
  "const fs=require('node:fs'),path=require('node:path'),os=require('node:os');",
  "const pathOk=(process.env.PATH||'').split(path.delimiter).some(dir=>fs.existsSync(path.join(dir,path.basename(process.execPath))));",
  "const tempOk=fs.realpathSync(os.tmpdir())===fs.realpathSync("+JSON.stringify(process.env.TMP)+");",
  "const platformOk=process.platform==='win32'?Boolean(process.env.SystemRoot):process.env.LANG==='C';",
  "const [method,command,args]=process.argv.slice(2);",
  "fs.appendFileSync("+JSON.stringify(audit)+",JSON.stringify({method,command,pid:process.pid,pathOk,tempOk,platformOk,inherited:process.env.REVERIE_RC_PARENT_SENTINEL==='synthetic-only',declared:process.env.REVERIE_RC_DECLARED_SENTINEL==='manifest-only',managed:Boolean(process.env.REVERIE_PLUGIN_PACKAGE_ROOT&&process.env.REVERIE_PLUGIN_DATA_ROOT)})+'\\n');",
  "if (method==='-RC') process.stdout.write("+JSON.stringify(JSON.stringify(handshake))+");",
  "else if (method==='-RC-CALL' && command==='echo') process.stdout.write(JSON.stringify({success:true,output:JSON.parse(args).text,data:{echo:JSON.parse(args).text}}));",
  "else process.exitCode=7;"
].join('\n'));
save(path.join(source,'plugin.json'),{id:'fixture-runtime',version:'1.0.0',components:[{kind:'runtime',name:'fixture-runtime',path:'fixture.cjs',protocol:'1.0',interpreter:process.execPath,env:{REVERIE_RC_DECLARED_SENTINEL:'manifest-only'}}]});
fs.writeFileSync(path.join(source,'LICENSE'),'MIT verification fixture only.\n');
save(path.join(app,'.reverie/config.json'),{mode:'reverie',models:[],auto_index:false,security:{permission_level:'full_control',permission_mode:permissionMode}});
const open=()=>startBridge(path.resolve(binary),project,app);
let sdk=open();
const report={permissionMode,checks:[],exits:[],sha256:createHash('sha256').update(fs.readFileSync(binary)).digest('hex')};
const call=async(action,payload={},kind)=>{const r=await sdk.request(action,payload,60000);if(kind)assert.equal(r.type,kind,r.error??action);return r;};
const close=async()=>{
  const current=sdk;
  await call('shutdown');
  const exit=await current.closed;
  report.exits.push(exit);
  sdk=undefined;
  assert.equal(exit.code,0,exit.stderr);
  assert.equal(exit.stderr,'');
};
const timeout=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const noRun=async (payload)=>{
  const count=records().length,r=await call('callPluginTool',payload);
  assert.doesNotMatch(r.error??'',/unknown (sdk )?action/i);
  assert(r.type==='error' || (r.type==='plugin.tool.result' && !r.success && r.data.delivery==='not_started'),JSON.stringify(r));
  assert.equal(records().length,count);
};
let sessionId,pluginId;
const name='rc_fixture_runtime_echo', args={text:'中文语句 “direct” 🙂'};
const invoke=(payload)=>{
  const marker=sdk.events.length;
  const done=call('callPluginTool',{sessionId,...payload});
  let outcome;
  done.then(r=>outcome=r,err=>outcome=err);
  const approval=async (phase)=>{
    const deadline=Date.now()+45000;
    for(;;){
      const e=sdk.events.slice(marker).find(row=>row.event?.type==='approval.request'&&row.event.phase===phase)?.event;
      if(e){
        assert.equal(e.plugin_id,pluginId);
        assert.equal(e.session_id,sessionId);
        assert.equal(e.plugin_sha256,report.approved);
        assert.deepEqual(e.scopes,['once']);
        assert.equal(e.read_only,false);
        return e;
      }
      if(outcome)throw Error('Early '+phase+': '+JSON.stringify(outcome));
      if(Date.now()>deadline)throw Error('Missing '+phase+' approval');
      await timeout(15);
    }
  };
  return {done,approval};
};
const decide=(event,decision,kind='approval.resolved')=>call('resolveApproval',{sessionId,runId:event.run_id,approvalId:event.approval_id,decision},kind);
try {
  await sdk.ready;
  await call('initialize',{projectRoot:project},'state');
  sessionId=(await call('createSession',{name:'RC standalone fixture'},'session.created')).session.id;
  const prepared=await call('preparePlugin',{source:{kind:'directory',location:source}},'plugin.prepared');
  pluginId=prepared.plugin_id;report.approved=prepared.candidate.sha256;
  await call('activatePlugin',{plugin_id:pluginId,candidate_sha256:report.approved,approved_sha256:report.approved},'plugin.updated');
  await noRun({toolName:name,arguments:args});
  report.checks.push('installed but not trusted: no registration or invocation');
  await call('setPluginTrust',{pluginId,trusted:true,candidate_sha256:report.approved,approval_profile_sha256:prepared.candidate.approval_profile_sha256},'plugin.updated');
  await noRun({name,arguments:args});
  await call('setPluginEnabled',{pluginId,enabled:true},'plugin.updated');
  const baseline=records().length;
  await noRun({name,arguments:args,sessionId:'foreign'});
  await noRun({name,arguments:args,projectRoot:foreign});
  await noRun({name,arguments:args,executionRoot:foreign});
  await noRun({toolName:'command_exec',arguments:{}});
  await noRun({name,toolName:name,arguments:{}});
  await noRun({name,arguments:['invalid']});
  await noRun({name,arguments:{text:'x'.repeat(65536)}});
  await noRun({name,arguments:args,configuration:{security:{permission_mode:'full_access'}}});
  await noRun({name,arguments:args,assistantId:'aio'});
  assert.equal((await call('getState')).state.sessions.current_session_id,sessionId);
  await noRun({name,arguments:args,trusted:true});
  assert.equal(records().length,baseline);
  report.checks.push('trust without enable, foreign owners, arbitrary tools and forged grants denied');
  const savedConfig=(await call('getConversationConfig',{sessionId},'conversation.config')).configuration;
  const restricted={...savedConfig,settings:{...savedConfig.settings,security:{permission_mode:permissionMode,permission_level:'read_only'}}};
  const readOnly=(await call('createSession',{name:'Outside approved owner',configuration:restricted},'session.created')).session.id;
  assert.notEqual(readOnly,sessionId);
  assert.equal((await call('getState')).state.sessions.current_session_id,readOnly);
  const limited=await call('callPluginTool',{sessionId:readOnly,name,arguments:args},'error');
  assert.match(limited.error,/full_control permission/);
  assert.equal(records().length,baseline);
  await call('getSession',{sessionId,select:true},'session');
  report.checks.push('selected read-only session never requests registration');
  const switched=invoke({name,arguments:args});
  const pendingRegistration=await switched.approval('register');
  await noRun({sessionId,name,arguments:args});
  await call('getSession',{sessionId:readOnly,select:true},'session');
  await decide(pendingRegistration,'once');
  const noRegistration=await switched.done;
  assert.equal(noRegistration.success,false);
  assert.equal(noRegistration.data.delivery,'not_started');
  assert.match(noRegistration.error,/owner changed/);
  assert.equal(records().length,baseline);
  assert.equal((await call('getState')).state.sessions.current_session_id,readOnly);
  await call('getSession',{sessionId,select:true},'session');
  report.checks.push('busy owner blocks duplicate, changed selection blocks initial registration');
  const denied=invoke({name,arguments:args}), first=await denied.approval('register');
  assert.equal(records().length,baseline);
  await call('resolveApproval',{sessionId:'foreign',runId:first.run_id,approvalId:first.approval_id,decision:'once'},'error');
  await call('resolveApproval',{projectRoot:foreign,runId:first.run_id,approvalId:first.approval_id,decision:'once'},'error');
  await decide(first,'session','error');
  await decide(first,'deny');
  assert.equal((await denied.done).success,false);
  assert.equal(records().length,baseline);
  report.checks.push('registration denial starts no process and cannot be saved');
  const positive=invoke({toolName:name,arguments:args});
  const reg=await positive.approval('register');
  await decide(reg,'once');
  const exec=await positive.approval('invoke');
  assert.notEqual(reg.approval_id,exec.approval_id);
  assert.equal(exec.run_id,reg.run_id);
  assert.deepEqual(exec.arguments,args);
  assert.deepEqual(records().slice(baseline).map(e=>e.method),['-RC']);
  await decide(reg,'once','error');
  await decide(exec,'global','error');
  await decide(exec,'project','error');
  await decide(exec,'once');
  const ok=await positive.done;
  assert.equal(ok.type,'plugin.tool.result',JSON.stringify(ok));
  assert.equal(ok.tool_name,name);assert.equal(ok.status,'success');assert.equal(ok.success,true);
  assert.equal(ok.output,args.text);assert.equal(ok.data.echo,args.text);
  assert.deepEqual(records().slice(baseline).map(e=>e.method),['-RC','-RC-CALL']);
  report.checks.push('approved exact plugin and tool: one registration, one Unicode call');
  for(const payload of [{name:'rc_fixture_runtime_hidden'}, {name:'rc_fixture_runtime_other'}, {name,arguments:{text:12}}]){
    const job=invoke(payload);
    await decide(await job.approval('register'),'once');
    const bad=await job.done;
    assert.equal(bad.success,false);assert.equal(bad.data.delivery,'not_started');
  }
  report.checks.push('unexposed, wrong-mode and invalid-schema commands denied');
  const stopped=invoke({name,arguments:args});
  await decide(await stopped.approval('register'),'once');
  const waiting=await stopped.approval('invoke');
  await call('stopPrompt',{sessionId,runId:waiting.run_id},'run.control');
  const cancelled=await stopped.done;
  assert.equal(cancelled.status,'cancelled');assert.equal(cancelled.success,false);
  await decide(waiting,'once','error');
  report.checks.push('Stop rejects the outstanding decision and does not replay');
  const beforeSwitch=records().length;
  const inFlight=invoke({name,arguments:args});
  await decide(await inFlight.approval('register'),'once');
  const pendingCommand=await inFlight.approval('invoke');
  const identity={sessionId,runId:pendingCommand.run_id};
  const pendingPause=await call('pausePrompt',identity,'run.control');
  assert.equal(pendingPause.state,'waiting_pause');
  await decide(pendingCommand,'once');
  const pauseDeadline=Date.now()+5000;
  while(!sdk.events.some(row=>row.event?.run_id===identity.runId && row.event.type==='run.control' && row.event.state==='paused')) {
    if(Date.now()>=pauseDeadline)throw Error('Pause did not reach a confirmed safe boundary');
    await timeout(10);
  }
  assert.deepEqual(records().slice(beforeSwitch).map(e=>e.method),['-RC']);
  await call('getSession',{sessionId:readOnly,select:true},'session');
  assert.equal((await call('continuePrompt',identity,'run.control')).state,'running');
  const noDispatch=await inFlight.done;
  assert.equal(noDispatch.success,false);
  assert.equal(noDispatch.data.delivery,'not_started');
  assert.match(noDispatch.error,/owner changed/);
  assert.deepEqual(records().slice(beforeSwitch).map(e=>e.method),['-RC']);
  await decide(pendingCommand,'once','error');
  assert.equal((await call('getState')).state.sessions.current_session_id,readOnly);
  await call('getSession',{sessionId,select:true},'session');
  report.checks.push('pause holds approved work, resume rechecks the selected session and cannot replay');
  const revoked=invoke({name,arguments:args});
  await decide(await revoked.approval('register'),'once');
  const decision=await revoked.approval('invoke');
  await call('setPluginEnabled',{pluginId,enabled:false},'plugin.updated');
  await decide(decision,'once');
  const invalid=await revoked.done;
  assert.equal(invalid.success,false);assert.equal(invalid.data.delivery,'not_started');
  assert.equal(records().filter(e=>e.method==='-RC-CALL').length,1);
  report.checks.push('disable between approvals prevents stale dispatch');
  const count=records().length;
  await close();
  sdk=open();
  await sdk.ready;
  await call('initialize',{projectRoot:project},'state');
  await decide(decision,'once','error');
  await noRun({sessionId,name,arguments:args});
  assert.equal(records().length,count);
  report.checks.push('cold restart neither accepts an old approval nor replays work');
  await close();

  const projects=path.join(app,'.reverie/projects');
  const owners=fs.readdirSync(projects,{withFileTypes:true}).filter(entry=>entry.isDirectory());
  assert.equal(owners.length,1,'a foreign request allocated another project');
  const store=new DatabaseSync(path.join(projects,owners[0].name,'conversations.sqlite3'),{readOnly:true});
  try{
    const runs=store.prepare('SELECT state,request,result,session_id FROM task_runs').all();
    const completed=runs.filter(r=>r.state==='completed').length;
    const cancelled=runs.filter(r=>r.state==='cancelled').length;
    const messages=store.prepare('SELECT COUNT(*) AS n FROM messages').get().n;
    assert.equal(completed,1);assert.equal(cancelled,1);assert.equal(messages,0);
    for(const r of runs){
      assert.equal(r.session_id,sessionId);
      assert(['completed','cancelled','failed'].includes(r.state));
      const saved=JSON.parse(r.request);
      assert.equal(saved._native_tool,true);
      assert.equal(saved.source,'runtime-plugin');
      assert(!Object.hasOwn(saved,'arguments'));
      assert(!r.request.includes(args.text) && !r.result.includes(args.text));
    }
    report.database={completed,cancelled,messages,failed:runs.length-completed-cancelled};
  }finally{store.close();}
  const security=path.join(app,'.reverie/security/approval-grants.sqlite3');
  let grants=0;
  if(fs.existsSync(security)){
    const db=new DatabaseSync(security,{readOnly:true});
    try{grants=db.prepare('SELECT COUNT(*) AS n FROM grants').get().n;}finally{db.close();}
  }
  assert.equal(grants,0);
  report.database.grants=grants;
  report.checks.push('SQLite ownership, terminal outcomes, no raw arguments, chat turns or persistent grants');
  const rows=records();
  assert(rows.some(row=>row.method==='-RC') && rows.some(row=>row.method==='-RC-CALL'));
  assert(rows.every(row=>row.declared && row.managed),'Declared/managed variables must survive');
  assert(rows.every(row=>row.pathOk && row.tempOk && row.platformOk),'Required system, PATH and temporary directories are available');
  assert(rows.every(row=>!row.inherited),'A host-only synthetic marker reached the plugin');
  report.checks.push('host-only sentinel not inherited; explicit and managed variables preserved');
  report.passed=true;
} catch(error) {
  report.passed=false;report.error=String(error.stack);throw error;
} finally {
  if(sdk)await close();
  report.audit=records();
  save(path.join(root,'report.json'),report);
  console.log(JSON.stringify({root,passed:report.passed,checks:report.checks.length,exits:report.exits.map(e=>e.code)}));
}

