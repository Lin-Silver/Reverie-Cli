// Local-only plugin catalogue and invocation parity. No external model or executable plugins.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {fileURLToPath} from 'node:url';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination,child]=process.argv.slice(2);
assert(binary && destination);
const exe=fs.realpathSync(binary), out=path.resolve(destination);
fs.mkdirSync(out,{recursive:true});
if(child!=='--isolated') {
  const tmp=fs.mkdtempSync(path.join(out,'tmp-'));
  const env={
    HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TEMP:tmp,TMP:tmp,TMPDIR:tmp,
    NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',
    PATH:path.dirname(process.execPath),REVERIE_PLUGIN_FAKE_KEY:'synthetic-test-only',
    ...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,windir:process.env.SystemRoot}:{LANG:'C'}),
  };
  const run=spawnSync(process.execPath,[fileURLToPath(import.meta.url),exe,out,'--isolated'],{
    env,windowsHide:true,stdio:'inherit',timeout:180000,
  });
  if(run.error)throw run.error;
  process.exit(run.status??1);
}
assert.equal(process.env.REVERIE_PLUGIN_FAKE_KEY,'synthetic-test-only');
const root=fs.mkdtempSync(path.join(out,'case-'));
const project=path.join(root,'work'), app=path.join(root,'app'), pkg=path.join(root,'catalogue');
for(const dir of [project,path.join(app,'.reverie'),path.join(pkg,'commands')])fs.mkdirSync(dir,{recursive:true});
const save=(name,value)=>fs.writeFileSync(name,JSON.stringify(value,null,2));
const report={sha256:createHash('sha256').update(fs.readFileSync(exe)).digest('hex'),attempts:[],calls:[],exits:[],checks:[]};
const server=http.createServer(async (req,res)=>{
  const parts=[];
  for await(const part of req)parts.push(part);
  const body=JSON.parse(Buffer.concat(parts));
  const prompt=JSON.stringify(body.messages);
  report.calls.push({model:body.model,hasExpansion:prompt.includes('APPROVED_TEMPLATE target=中文'),hasStale:prompt.includes('STALE_LOCAL_TEST')});
  res.setHeader('Content-Type','application/json');
  res.end(JSON.stringify({id:'catalogue-test',model:'catalogue-fixture',
    choices:[{index:0,message:{role:'assistant',content:'fixture reply'},finish_reason:'stop'}],
    usage:{prompt_tokens:40,completion_tokens:2,total_tokens:42}}));
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
save(path.join(app,'.reverie','config.json'),{
  models:[{model:'catalogue-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key_env:'REVERIE_PLUGIN_FAKE_KEY'}],
  mode:'reverie',active_model_index:0,active_model_source:'standard',auto_index:false,stream_responses:false,api_max_retries:0,
  security:{permission_level:'read_only',permission_mode:'strict'},
});
save(path.join(pkg,'plugin.json'),{name:'fixture-commands',version:'1.0.0',license:'MIT'});
fs.writeFileSync(path.join(pkg,'LICENSE'),'MIT local testing only.\n');
const fixtures=[
  ['review','model: inherit\narguments: [target]','APPROVED_TEMPLATE target=$target'],
  ['pinned','model: placeholder-model','Requires a model override.'],
  ['forked','context: fork','Requires a separate runner.'],
  ['computed','','Literal document marker !'+String.fromCharCode(96)],
  ['variable','','Static marker $'+'{CLAUDE_PROJECT_DIR}'],
  ['hidden','user-invocable: false','Not invocable.'],
];
for(const [name,fields,body] of fixtures) {
  fs.writeFileSync(path.join(pkg,'commands',name+'.md'),'---\nname: '+name+'\ndescription: Catalogue '+name+'\n'+fields+'\n---\n'+body+'\n');
}
let sdk;
const request=async(action,payload={},expected)=>{
  const r=await sdk.request(action,payload,30000);
  if(expected)assert.equal(r.type,expected,r.error||action);
  return r;
};
const open=async()=>{
  sdk=startBridge(exe,project,app);
  await sdk.ready;
  await request('initialize',{projectRoot:project},'state');
};
const close=async()=>{
  if(!sdk)return;
  await request('shutdown');
  const exit=await sdk.closed;
  report.exits.push(exit.code);
  sdk=undefined;
  assert.equal(exit.code,0);
  assert.equal(exit.stderr,'');
};
const list=async sessionId=>(await request('listCommands',{sessionId},'commands')).commands.items.filter(i=>i.source==='plugin-markdown');
const attempt=async(sessionId,name,command,target)=>{
  const count=report.calls.length;
  const r=await request('runPrompt',{sessionId,projectRoot:project,noIndex:true,prompt:command+' '+target});
  const outcome={name,kind:r.type,state:r.result?.state,error:r.error??r.result?.error??'',requests:report.calls.length-count};
  report.attempts.push(outcome);
  return outcome;
};
try {
  await open();
  const sessionId=(await request('createSession',{name:'Command catalogue fixture'},'session.created')).session.id;
  const installed=await request('preparePlugin',{source:{kind:'directory',location:pkg}},'plugin.prepared');
  const {plugin_id:pluginId,candidate}=installed;
  await request('activatePlugin',{plugin_id:pluginId,candidate_sha256:candidate.sha256,approved_sha256:candidate.sha256},'plugin.updated');
  assert.equal((await list(sessionId)).length,0);
  await request('setPluginTrust',{pluginId,trusted:true,candidate_sha256:candidate.sha256,approval_profile_sha256:candidate.approval_profile_sha256},'plugin.updated');
  await request('setPluginEnabled',{pluginId,enabled:true},'plugin.updated');
  const entries=await list(sessionId);
  assert.equal(entries.length,fixtures.length);
  report.catalogue=entries.map(i=>({name:i.identity.name,available:i.available,diagnostics:i.diagnostics.map(d=>d.code)}));
  const index=Object.fromEntries(entries.map(i=>[i.identity.name,i]));
  for(const [name] of fixtures) {
    assert.equal(index[name].identity.plugin_id,pluginId);
    assert.equal(index[name].identity.package_sha256,candidate.sha256);
    await attempt(sessionId,name,index[name].command,'中文');
  }
  report.checks.push('installed command rows are isolated and tied to the approved package');
  const valid=index.review.command;
  await request('setPluginEnabled',{pluginId,enabled:false},'plugin.updated');
  assert.equal((await list(sessionId)).length,0);
  await attempt(sessionId,'disabled',valid,'STALE_LOCAL_TEST');
  await close();
  await open();
  assert.equal((await list(sessionId)).length,0);
  await attempt(sessionId,'disabled-restart',valid,'STALE_LOCAL_TEST');
  await attempt(sessionId,'ordinary','/ordinary-user-text','keep ordinary prompt');
  await attempt(sessionId,'near-match','/plain@note:review','ordinary non-digest text');
  await close();
  const projects=path.join(app,'.reverie/projects');
  const owners=fs.readdirSync(projects,{withFileTypes:true}).filter(e=>e.isDirectory());
  assert.equal(owners.length,1);
  const db=new DatabaseSync(path.join(projects,owners[0].name,'conversations.sqlite3'),{readOnly:true});
  try{
    report.sqlite={
      runs:db.prepare('SELECT COUNT(*) AS n FROM task_runs WHERE session_id=?').get(sessionId).n,
      stale:db.prepare("SELECT COUNT(*) AS n FROM task_runs WHERE request LIKE '%STALE_LOCAL_TEST%'").get().n,
      integrity:Object.values(db.prepare('PRAGMA integrity_check').get())[0],
    };
  }finally{db.close();}
  assert.equal(report.attempts.find(a=>a.name==='review').state,'completed');
  assert(report.calls[0].hasExpansion);
  assert.equal(report.attempts.find(a=>a.name==='ordinary').state,'completed');
  assert.equal(report.attempts.find(a=>a.name==='near-match').state,'completed');
  report.checks.push('plain prompts still work; allowed named argument reaches the loopback fixture');
  for(const row of report.catalogue){
    const a=report.attempts.find(entry=>entry.name===row.name);
    assert.equal(row.available,a.state==='completed','catalogue differs from execution: '+row.name);
    if(row.name!=='review'){
      assert.equal(row.available,false);
      assert(row.diagnostics.length>0);
      assert.equal(a.requests,0);
    }
  }
  report.checks.push('unavailable command rows reflect host restrictions before invocation');
  for(const name of ['disabled','disabled-restart']){
    const result=report.attempts.find(a=>a.name===name);
    assert.equal(result.kind,'error');
    assert.equal(result.requests,0);
    assert(!result.error.includes('STALE_LOCAL_TEST'));
    assert.match(result.error,/unavailable/i);
  }
  assert.equal(report.calls.length,3);
  assert(report.calls.every(row=>!row.hasStale && row.model==='catalogue-fixture'));
  assert.deepEqual(report.sqlite,{runs:3,stale:0,integrity:'ok'});
  report.checks.push('disabled or stale qualified commands never fall through to model or task history');
  report.passed=true;
} catch(e) {
  report.passed=false;report.error=String(e.stack);throw e;
} finally {
  try {await close();} finally {
    server.closeAllConnections();
    await new Promise(resolve=>server.close(resolve));
    save(path.join(root,'report.json'),report);
    console.log(JSON.stringify({root,passed:report.passed,checks:report.checks.length,requests:report.calls.length,exits:report.exits}));
  }
}
