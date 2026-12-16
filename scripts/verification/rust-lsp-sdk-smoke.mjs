import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [executableArgument, outputArgument] = process.argv.slice(2);
if (!executableArgument || !outputArgument) throw Error('Usage: node rust-lsp-sdk-smoke.mjs <release-executable> <fresh-evidence-directory>');
const executable = path.resolve(executableArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive:true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
let project = path.join(root, 'project-LSP😀');
const app = path.join(root, 'app'), auditPath = path.join(root, 'lsp-audit.jsonl');
for (const directory of [project, path.join(app,'.reverie'), path.join(project,'.reverie')]) fs.mkdirSync(directory,{recursive:true});
fs.writeFileSync(path.join(project,'源码 😀.rs'),'😀fn symbol() {}\r\nsecond line\n');
fs.writeFileSync(path.join(root,'outside.rs'),'PRIVATE_OUTSIDE_FIXTURE\n');
const fixture = path.join(project,'lsp-fixture.mjs');
fs.copyFileSync(fileURLToPath(new URL('./rust-lsp-smoke.mjs',import.meta.url)),fixture);
const checks = [], captures = [], exits = [], sourceSha = crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex');
const waitFor = async predicate => {
  const deadline = Date.now()+10000;
  while (!predicate()) {
    if (Date.now()>=deadline) throw Error('LSP process/readback condition did not complete');
    await new Promise(resolve=>setTimeout(resolve,20));
  }
};
const audit = ()=>fs.existsSync(auditPath)?fs.readFileSync(auditPath,'utf8').trim().split('\n').filter(Boolean).map(line=>JSON.parse(line)):[];
const alive = pid=>{try {process.kill(pid,0);return true;}catch(error){if(error.code==='ESRCH')return false;throw error;}};
let bridge, stage, providerFailure, data, session;
const server = http.createServer(async(request,response)=>{
  try {
    assert.equal(request.url,'/v1/chat/completions');
    let text='';for await(const chunk of request)text+=chunk;
    const body=JSON.parse(text);captures.push(body);
    assert(stage,'Unexpected Provider request');
    let message;
    if(body.messages.at(-1).role==='tool') {
      const result=JSON.parse(body.messages.at(-1).content);
      assert.equal(result.success,stage.success,JSON.stringify(result));
      if(result.success) {
        const details=JSON.parse(result.output);
        assert.equal(details.query_type,'lsp');
        assert.equal(details.position_encoding,'utf-16');
        assert.equal(details.budget_scope,'complete_output');
        assert(result.output.length && [...result.output].length/4<=12000);
        if(stage.action!=='status')assert(details.items.length>0,JSON.stringify(details));
      }
      message={role:'assistant',content:'LSP runtime evidence verified.'};
    } else {
      const definition=body.tools.find(tool=>tool.function.name==='codebase-retrieval');
      assert(definition.function.parameters.properties.query_type.enum.includes('lsp'));
      message={role:'assistant',content:null,tool_calls:[{id:`lsp-${captures.length}`,type:'function',function:{name:stage.alias??'codebase-retrieval',arguments:JSON.stringify({query_type:'lsp',query:stage.query??'源码 😀.rs',lsp_action:stage.action,line:0,character:5,server_id:'manual:fixture'})}}]};
    }
    response.writeHead(200,{'content-type':'application/json'});
    response.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));
  } catch(error){providerFailure=error;response.destroy(error);}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
  models:[{model:'lsp-fixture',profile_id:'lsp-fixture',provider:'openai-chat',base_url:`http://127.0.0.1:${server.address().port}/v1`,api_key:'LOCAL_LSP_FIXTURE_ONLY'}],
  active_model_source:'standard',active_model_index:0,security:{permission_level:'read_only',permission_mode:'full_access'}}));
async function open(){
  bridge=startBridge(executable,project,app,{NO_PROXY:[process.env.NO_PROXY,'127.0.0.1','localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const initialized=await bridge.request('initialize',{projectRoot:project});
  assert.equal(initialized.type,'state',JSON.stringify(initialized));
  data=initialized.state.workspace.project_data_dir;
  project=initialized.state.workspace.project_root??project;
}
async function close(){
  if(!bridge)return;
  await bridge.request('shutdown');const exit=await bridge.closed;exits.push(exit);
  fs.writeFileSync(path.join(root,`sdk-events-${exits.length}.json`),JSON.stringify(bridge.events,null,2));
  assert.equal(exit.code,0,exit.stderr);bridge=undefined;
}
async function status(){const reply=await bridge.request('getLspStatus');assert.equal(reply.type,'lsp.status',JSON.stringify(reply));return reply;}
const findReview=reply=>reply.servers.find(server=>server.server_id==='manual:fixture');
async function grant(action,value){
  const review=findReview(await status());
  const payload={serverId:review.server_id,identitySha256:review.identity_sha256,authorizationRevision:review.authorization_revision,[action==='setLspTrust'?'trusted':'enabled']:value};
  const reply=await bridge.request(action,payload);
  assert.equal(reply.type,'lsp.status',JSON.stringify(reply));return payload;
}
async function run(action,{success=true,query,alias}={}){
  stage={action,success,query,alias};
  const result=await bridge.request('runPrompt',{sessionId:session,runId:`lsp-sdk-${crypto.randomUUID()}`,prompt:`Inspect approved LSP ${action}.`,noIndex:true},60000);
  assert.ifError(providerFailure);assert.equal(result.type,'prompt.result',JSON.stringify(result));assert.equal(result.result.success,true,JSON.stringify(result));stage=undefined;
}
let readback;
try {
  await open();
  fs.writeFileSync(path.join(project,'.reverie/lsp.json'),JSON.stringify({fixture:{command:process.execPath,args:[fixture,'--serve','--duplicate','--duplicate'],
    extensions:['.rs'],language_id:'rust',trusted:true,enabled:true,request_timeout_ms:800,
    initializationOptions:{fixture:true},settings:{fixture:{enabled:true}},
    env:{LSP_FIXTURE_AUDIT:auditPath,LSP_FIXTURE_ROOT:project,LSP_FIXTURE_SECRET:'SYNTHETIC_LSP_SECRET_ONLY'}}}));
  const initial=await status(),review=findReview(initial);
  assert(review && !review.trusted && !review.enabled);assert(!fs.existsSync(auditPath));
  session=(await bridge.request('createSession',{name:'LSP SDK acceptance'})).session.id;
  await run('workspace_symbols',{query:'symbol',success:false});assert(!fs.existsSync(auditPath));
  const stale=await grant('setLspTrust',true);
  assert.equal(findReview(await status()).enabled,false);
  assert.equal((await bridge.request('setLspTrust',stale)).type,'error');
  await grant('setLspEnabled',true);assert(!fs.existsSync(auditPath));
  checks.push('Public management requires exact identity/revision; raw trust flags and trust alone cannot start or enable servers');
  for(const [action,query,alias] of [['workspace_symbols','symbol','codebase_retrieval'],['document_symbols'],['definitions'],['diagnostics'],['status','']])await run(action,{query,alias});
  assert.equal(audit().filter(item=>item.method==='initialize').length,1);
  assert(!JSON.stringify(bridge.events).includes('SYNTHETIC_LSP_SECRET_ONLY'));
  assert(audit().some(item=>item.method==='client-reply:workspace/applyEdit' && item.rejected));
  checks.push('Five real Agent LSP queries and compatibility alias preserve UTF-16/evidence/budget, reuse one approved server, reject server edits and redact secrets');
  stage={action:'workspace_symbols',query:'cancel',success:false};
  const runId=`lsp-stop-${crypto.randomUUID()}`;
  const pending=bridge.request('runPrompt',{sessionId:session,runId,prompt:'Inspect cancellable LSP query.',noIndex:true},30000);
  await waitFor(()=>audit().some(item=>item.method==='workspace/symbol' && item.query==='cancel'));
  const stopped=await bridge.request('stopPrompt',{sessionId:session,runId});assert.equal(stopped.type,'run.control');
  const cancelled=await pending;assert.equal(cancelled.result.state,'cancelled');stage=undefined;
  assert(audit().some(item=>item.method==='$/cancelRequest'));
  checks.push('Actual Stop cancels the pending LSP request without replay or a later successful run state');
  await grant('setLspTrust',false);
  const started=audit().find(item=>item.event==='started');
  await waitFor(()=>!alive(started.pid) && !alive(started.child_pid));
  const count=audit().length;
  await run('workspace_symbols',{query:'symbol',success:false});assert.equal(audit().length,count);
  checks.push('Revocation retires the real process tree and prevents new calls through cached definitions');
  await grant('setLspTrust',true);await grant('setLspEnabled',true);
  const old=findReview(await status());fs.appendFileSync(fixture,'\n// Identity mutation fixture\n');
  const changed=findReview(await status());assert.equal(changed.status,'approval_invalidated');assert.notEqual(changed.identity_sha256,old.identity_sha256);
  assert.equal((await bridge.request('setLspEnabled',{serverId:old.server_id,identitySha256:old.identity_sha256,authorizationRevision:old.authorization_revision,enabled:true})).type,'error');
  await grant('setLspTrust',true);await grant('setLspEnabled',true);
  await run('workspace_symbols',{query:'symbol'});
  const database=new DatabaseSync(path.toNamespacedPath(path.join(data,'lsp/approvals.sqlite3')),{readOnly:true});
  try {
    assert.equal(database.prepare('PRAGMA integrity_check').get().integrity_check,'ok');
    readback={meta:database.prepare('SELECT * FROM lsp_meta').all(),grants:database.prepare('SELECT * FROM lsp_grants').all()};
    assert(readback.grants.some(row=>row.id==='manual:fixture' && row.enabled===1 && row.trusted===1));
  } finally {database.close();}
  await close();
  await waitFor(()=>audit().filter(item=>item.event==='started').every(item=>!alive(item.pid) && !alive(item.child_pid)));
  await open();assert.equal(findReview(await status()).enabled,true);
  await run('workspace_symbols',{query:'symbol'});await close();
  await waitFor(()=>audit().filter(item=>item.event==='started').every(item=>!alive(item.pid) && !alive(item.child_pid)));
  checks.push('Changed script invalidates prior approval; explicit reapproval, independent SQLite, second SDK process and normal shutdown preserve identity and release children');
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,executable,executable_sha256:sourceSha,requests:captures.length,exits,
    scope:'Windows native SDK/Agent and local deterministic LSP only; linked worktree, plugin runtime, GUI and other platforms remain separate.'},null,2));
  console.log(JSON.stringify({passed:true,checks:checks.length,root,requests:captures.length}));
}catch(error){
  fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({passed:false,error:error.stack,checks,executable,executable_sha256:sourceSha},null,2));
  throw error;
}finally{
  fs.writeFileSync(path.join(root,'provider-requests.json'),JSON.stringify(captures,null,2));
  if(readback)fs.writeFileSync(path.join(root,'independent-readback.json'),JSON.stringify(readback,null,2));
  if(bridge){fs.writeFileSync(path.join(root,'sdk-events-failed.json'),JSON.stringify(bridge.events,null,2));await close();}
  await new Promise(resolve=>server.close(resolve));
}
