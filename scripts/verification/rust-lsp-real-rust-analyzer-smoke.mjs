import assert from 'node:assert/strict';
import {createHash,randomUUID} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,analyzer,destination]=process.argv.slice(2,5).map(item=>path.resolve(item));
const definitionsOnly=process.argv[5]==='--definitions-only';
assert(binary&&analyzer&&destination,'Usage: rust-lsp-real-rust-analyzer-smoke <kernel> <analyzer> <evidence directory>');
fs.mkdirSync(destination,{recursive:true});
const root=fs.mkdtempSync(path.join(destination,'case-'));
const project=path.join(root,'crate'),app=path.join(root,'app');
for(const folder of [path.join(project,'.reverie'),path.join(project,'src'),path.join(app,'.reverie')])fs.mkdirSync(folder,{recursive:true});
const source='pub fn milestone_measure(seed: i32) -> i32 { seed + 42 }\npub fn exercise_service() -> i32 { milestone_measure(1) }\n';
fs.writeFileSync(path.join(project,'Cargo.toml'),'[package]\nname = "lsp_acceptance_fixture"\nversion = "0.1.0"\nedition = "2024"\n');
fs.writeFileSync(path.join(project,'src/lib.rs'),source);
fs.writeFileSync(path.join(project,'.reverie/lsp.json'),JSON.stringify({analyzer:{command:analyzer,extensions:['.rs'],language_id:'rust',request_timeout_ms:6000,
 initializationOptions:{cargo:{allTargets:false,sysroot:null},checkOnSave:false}}}));
const hash=(file)=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const checks=[],results={};let action,toolResult,error;
const mock=http.createServer(async(request,response)=>{
 try{
  assert.equal(request.url,'/v1/chat/completions');
  let text='';
  for await(const chunk of request)text+=chunk;
  const body=JSON.parse(text);
  let message;
  if(body.messages.at(-1)?.role==='tool'){
   const result=JSON.parse(body.messages.at(-1).content);
   toolResult=result.success?JSON.parse(result.output):{error:result.error||result.output};
   message={role:'assistant',content:'Completed the isolated LSP query.'};
  }else{
   assert(action);
   assert(body.tools.some(tool=>tool.function.name==='codebase-retrieval'));
   const toDefinition={query_type:'lsp',query:'src/lib.rs',lsp_action:action,line:action==='references'?0:1,character:source.split('\n')[action==='references'?0:1].indexOf('milestone_measure')+4,server_id:'manual:analyzer'};
   message={role:'assistant',content:null,tool_calls:[{id:'query-'+randomUUID(),type:'function',function:{name:'codebase-retrieval',arguments:JSON.stringify(toDefinition)}}]};
  }
  response.writeHead(200,{'content-type':'application/json'});
  response.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));
 }catch(failure){error=failure;response.destroy(failure);}
});
await new Promise(resolve=>mock.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
 models:[{model:'lsp-probe',profile_id:'lsp-probe',provider:'openai-chat',base_url:'http://127.0.0.1:'+mock.address().port+'/v1',api_key:'LOCAL_ONLY'}],
 active_model_source:'standard',active_model_index:0,security:{permission_level:'read_only',permission_mode:'normal'}}));
const bridge=startBridge(binary,project,app,{CARGO_NET_OFFLINE:'true',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
const service=(result)=>result.runtime.servers.find(row=>row.id==='manual:analyzer');
const review=(result)=>{assert.equal(result.type,'lsp.status',result.error);const row=result.servers.find(row=>row.server_id==='manual:analyzer');assert(row);return row;};
const status=()=>bridge.request('getLspStatus');
async function set(kind,value){
 const row=review(await status());
 const result=await bridge.request(kind==='trusted'?'setLspTrust':'setLspEnabled',{serverId:row.server_id,identitySha256:row.identity_sha256,authorizationRevision:row.authorization_revision,[kind]:value});
 assert.equal(review(result)[kind],value);return result;
}
async function query(kind,sessionId){
 action=kind;
 for(let attempt=0;attempt<7;attempt++){
  toolResult=undefined;
  const run=await bridge.request('runPrompt',{sessionId,runId:'lsp-real-'+randomUUID(),prompt:'Read the language-service '+kind+' from this sample crate.',noIndex:true},32000);
  assert.ifError(error);
  assert.equal(run.type,'prompt.result',JSON.stringify(run));
  assert.equal(run.result.success,true,JSON.stringify(run.result));
  if(toolResult?.items?.length){assert.equal(toolResult.position_encoding,'utf-16');return toolResult;}
  await new Promise(resolve=>setTimeout(resolve,800));
 }
 throw Error('No '+kind+' from real rust-analyzer: '+JSON.stringify(toolResult));
}
try{
 await bridge.ready;
 const state=await bridge.request('initialize',{projectRoot:project});assert.equal(state.type,'state',state.error);
 const session=await bridge.request('createSession',{name:'Real language server'});assert.equal(session.type,'session.created',session.error);
 const initial=await status();assert.equal(review(initial).trusted,false);assert.equal(review(initial).executable_sha256,hash(analyzer));
 assert.equal(review(await set('trusted',true)).enabled,false);
 const enabled=await set('enabled',true);assert(!service(enabled)?.pid,'Enabling launched the analyzer without a query');
 checks.push('Official analyzer matched the reviewed executable hash; trust and enable were separate, with no eager launch');
 for(const kind of definitionsOnly?['definitions']:['definitions','references']){
  const result=await query(kind,session.session.id);
  for(const item of result.items){
   assert.equal(item.file_path.replaceAll(String.fromCharCode(92),'/'),'src/lib.rs');
   assert.equal(item.content_sha256,hash(path.join(project,'src/lib.rs')));
  }
  const lines=new Set(result.items.map(item=>item.range.start.line));
  assert(lines.has(0),'The declaration must retain its source position');
  if(kind==='references')assert(lines.has(1),'Find references must include the actual call site');
  results[kind]=result.items;
 }
 const running=service(await status());assert(Number.isInteger(running?.pid)&&running.pid>0);
 checks.push(definitionsOnly?'Real analyzer returned a definition over the native Rust SDK':'Real analyzer returned definition and references in the sample crate over the native Rust SDK');
 const revoked=await set('trusted',false);assert.equal(review(revoked).enabled,false);
 let alive=true;
 for(let n=0;n<35&&alive;n++){
  try{process.kill(running.pid,0);}catch(failure){if(failure.code==='ESRCH')alive=false;else throw failure;}
  if(alive)await new Promise(resolve=>setTimeout(resolve,100));
 }
 assert(!alive,'Revocation did not retire the analyzer process');
 checks.push('Revoking trust terminated the actual analyzer process');
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,results,kernel_sha256:hash(binary),analyzer_sha256:hash(analyzer)},null,2));
 console.log(JSON.stringify({passed:true,root,checks}));
}catch(failure){
 fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(failure.stack||failure),checks,results,toolResult},null,2));throw failure;
}finally{
 try{await bridge.request('shutdown',{},3000);await bridge.closed;}catch{bridge.child.kill();await bridge.closed.catch(()=>{});}
 mock.closeAllConnections();await new Promise(resolve=>mock.close(resolve));
}
