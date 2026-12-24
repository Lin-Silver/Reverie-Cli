// One user-approved, read-only local LSP fixture. Neither tool executes user code.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const [binary,destination,child]=process.argv.slice(2);
assert(binary&&destination);
const exe=fs.realpathSync(binary), out=path.resolve(destination);
fs.mkdirSync(out,{recursive:true});
if(child!=='--isolated'){
 const tmp=fs.mkdtempSync(path.join(out,'tmp-'));
 const env={
  HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TEMP:tmp,TMP:tmp,TMPDIR:tmp,
  NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',PATH:path.dirname(process.execPath),
  ...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,windir:process.env.SystemRoot}:{LANG:'C'})
 };
 const run=spawnSync(process.execPath,[fileURLToPath(import.meta.url),exe,out,'--isolated'],{
  env,windowsHide:true,stdio:'inherit',timeout:150000
 });
 if(run.error)throw run.error;
 process.exit(run.status??1);
}
const root=fs.mkdtempSync(path.join(out,'case-'));
const project=path.join(root,'workspace'), app=path.join(root,'app');
const release=path.join(root,'allow-initialize'), audit=path.join(root,'lsp.jsonl'), fixture=path.join(project,'lsp-fixture.mjs');
for(const folder of [path.join(project,'.reverie'),path.join(app,'.reverie')])fs.mkdirSync(folder,{recursive:true});
const hash=name=>createHash('sha256').update(fs.readFileSync(name)).digest('hex');
const source=path.join(project,'fixture.rs');
fs.writeFileSync(source,'fn fixture() {}\n');
fs.writeFileSync(fixture,"import fs from 'node:fs';\nimport {join} from 'node:path';\nimport {pathToFileURL} from 'node:url';\nimport {setTimeout as wait} from 'node:timers/promises';\n\nconst root=process.env.FIXTURE_ROOT;\nconst audit=process.env.FIXTURE_AUDIT;\nconst gate=process.env.FIXTURE_GATE;\nconst uri=pathToFileURL(join(root,'fixture.rs')).href;\nlet unread=Buffer.alloc(0);\nconst log=(method,query)=>fs.appendFileSync(audit,JSON.stringify({method,query,pid:process.pid})+'\\n');\nconst reply=(id,result)=>{\n const payload=Buffer.from(JSON.stringify({jsonrpc:'2.0',id,result}));\n process.stdout.write(Buffer.concat([Buffer.from('Content-Length: '+payload.length+'\\r\\n\\r\\n'),payload]));\n};\nasync function handle(request){\n const {method,id,params}=request;\n log(method,params?.query);\n if(method==='initialize'){\n  const limit=Date.now()+18000;\n  while(!fs.existsSync(gate)&&Date.now()<limit)await wait(10);\n  if(!fs.existsSync(gate))throw Error('local fixture gate was never released');\n  reply(id,{capabilities:{workspaceSymbolProvider:true,positionEncoding:'utf-16'},serverInfo:{name:'local-only',version:'1'}});\n }else if(method==='workspace/symbol'){\n  reply(id,[{name:params.query,kind:12,location:{uri,range:{start:{line:0,character:0},end:{line:0,character:2}}}}]);\n }else if(method==='shutdown')reply(id,null);\n else if(method==='exit')process.exit(0);\n}\nlet loop=Promise.resolve();\nprocess.stdin.on('data',chunk=>{\n unread=Buffer.concat([unread,chunk]);\n for(;;){\n  const separator=unread.indexOf('\\r\\n\\r\\n');\n  if(separator<0)break;\n  const length=Number(/^Content-Length: (\\d+)/im.exec(unread.subarray(0,separator).toString())?.[1]);\n  if(!Number.isSafeInteger(length)||length<1||length>65536)throw Error('bad fixture frame');\n  if(unread.length<separator+4+length)break;\n  const message=JSON.parse(unread.subarray(separator+4,separator+4+length).toString());\n  unread=unread.subarray(separator+4+length);\n  loop=loop.then(()=>handle(message)).catch(error=>{process.stderr.write(error.message);process.exit(2);});\n }\n});\nprocess.stdin.on('end',()=>{loop.then(()=>process.exit(0));});\n");
const readAudit=()=>fs.existsSync(audit)?fs.readFileSync(audit,'utf8').split('\n').filter(Boolean).map(row=>JSON.parse(row)):[];
const byName=new Map(), checks=[], providerCalls=[];
let serverError;
const server=http.createServer(async(req,res)=>{
 try{
  assert.equal(req.url,'/v1/chat/completions');
  const chunks=[];for await(const chunk of req)chunks.push(chunk);
  const body=JSON.parse(Buffer.concat(chunks));
  const label=body.messages.findLast(row=>row.role==='user')?.content;
  assert(['PRIMARY','WAITING','FOLLOWUP'].includes(label),label);
  const last=body.messages.at(-1);
  providerCalls.push({label,role:last.role});
  let message;
  if(last.role==='tool'){
   const result=JSON.parse(last.content);
   let output;try{output=JSON.parse(result.output);}catch{}
   byName.set(label,{success:result.success,error:result.error,details:output});
   message={role:'assistant',content:'Fixture completed'};
  }else{
   assert(body.tools.some(entry=>entry.function?.name==='codebase-retrieval'));
   message={role:'assistant',content:null,tool_calls:[{id:'lsp-'+label,type:'function',function:{
     name:'codebase-retrieval',arguments:JSON.stringify({query_type:'lsp',lsp_action:'workspace_symbols',server_id:'manual:fixture',query:label,limit:5})
   }}]};
  }
  res.writeHead(200,{'Content-Type':'application/json'});
  res.end(JSON.stringify({choices:[{index:0,message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));
 }catch(error){serverError=error;res.destroy(error);}
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({
 mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,active_model_source:'standard',active_model_index:0,
 models:[{model:'lsp-race-fixture',profile_id:'lsp-race-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key:'LOCAL_ONLY_FIXTURE'}],
 security:{permission_level:'read_only',permission_mode:'full_access'}
}));
const conf=path.join(project,'.reverie/lsp.json');
fs.writeFileSync(conf,JSON.stringify({fixture:{
 command:process.execPath,args:[fixture],extensions:['.rs'],language_id:'rust',
 env:{FIXTURE_ROOT:project,FIXTURE_AUDIT:audit,FIXTURE_GATE:release},
 startup_timeout_ms:22000,request_timeout_ms:3000,shutdown_timeout_ms:500
}}));
const fixtures=[source,fixture,conf].map(name=>[name,hash(name)]);
const bridge=startBridge(exe,project,app);
const report={sha:hash(exe),checks,providerCalls};
const req=async(action,payload={},type)=>{
 const result=await bridge.request(action,payload,28000);
 if(type)assert.equal(result.type,type,result.error||action);
 if(serverError)throw serverError;
 return result;
};
const waitFor=async(fn, label)=>{
 const end=Date.now()+6500;
 while(!fn()&&Date.now()<end){
  if(serverError)throw serverError;
  await delay(15);
 }
 assert(fn(),label);
};
const lspStatus=async()=>req('getLspStatus',{},'lsp.status');
const review=status=>status.servers.find(item=>item.server_id==='manual:fixture');
const runtime=status=>status.runtime.servers.find(item=>item.id==='manual:fixture');
async function control(action,flag){
 const row=review(await lspStatus());
 return req(action,{serverId:row.server_id,identitySha256:row.identity_sha256,authorizationRevision:row.authorization_revision,[flag]:true},'lsp.status');
}
const events=(id)=>bridge.events.filter(message=>message.event?.run_id===id&&message.event.type==='ui.event').map(message=>message.event.event);
function check(label,pass,details){checks.push({label,pass,details});}
const turn=(session,role)=>req('runPrompt',{sessionId:session,runId:'fixture-'+role,prompt:role,noIndex:true},'prompt.result');
try{
 await bridge.ready;
 await req('initialize',{projectRoot:project},'state');
 const s1=(await req('createSession',{name:'Primary read-only LSP'},'session.created')).session.id;
 const s2=(await req('createSession',{name:'Waiting read-only LSP'},'session.created')).session.id;
 const before=review(await lspStatus());
 assert.equal(before.trusted,false);
 assert.equal(before.enabled,false);
 await control('setLspTrust','trusted');
 const enabled=review(await control('setLspEnabled','enabled'));
 assert.equal(enabled.trusted,true);
 assert.equal(enabled.enabled,true);
 assert.equal(readAudit().length,0);
 const primary=turn(s1,'PRIMARY');
 await waitFor(()=>readAudit().some(x=>x.method==='initialize'),'Primary did not reach LSP initialize.');
 const waiting=turn(s2,'WAITING');
 await waitFor(()=>events('fixture-WAITING').some(e=>e.event==='tool_start'),'Waiting tool never started.');
 // The first LSP handshake is still gated; allow the second host verifier to
 // reach the already held runtime lock before stopping only the waiting turn.
 await delay(6500);
 assert(!readAudit().some(x=>x.method==='workspace/symbol'));
 await req('stopPrompt',{sessionId:s2,runId:'fixture-WAITING'},'run.control');
 const cancelled=await waiting;
 assert.equal(cancelled.result.state,'cancelled');
 const waited=events('fixture-WAITING').find(e=>e.event==='tool_result');
 assert.match(waited?.error??'',/workspace query was cancelled/i,'The stopped turn must have reached the LSP runtime lock.');
 assert.equal(waited?.data?.delivery,'not_started');
 fs.writeFileSync(release,'continue\n');
 const first=await primary;
 assert.equal(first.result.state,'completed');
 const actual=byName.get('PRIMARY');
 assert(actual);
 check('primary returns evidence despite cancelling queued peer',actual.details?.count===1&&actual.details?.items[0]?.name==='PRIMARY'&&actual.details?.errors?.length===0,actual);
 const state=await lspStatus(), auth=review(state);
 assert.equal(auth.identity_sha256,enabled.identity_sha256);
 assert.equal(auth.authorization_revision,enabled.authorization_revision);
 assert.equal(auth.trusted,true);assert.equal(auth.enabled,true);
 check('same service remains ready',runtime(state)?.status==='ready',runtime(state)?.status);
 const next=await turn(s1,'FOLLOWUP');
 assert.equal(next.result.state,'completed');
 const later=byName.get('FOLLOWUP');
 check('subsequent turn reuses same service',later?.details?.count===1&&later.details.items[0].name==='FOLLOWUP',later);
 const received=readAudit();
 const symbols=received.filter(x=>x.method==='workspace/symbol');
 check('no replay or wire request for cancelled waiter',JSON.stringify(symbols.map(x=>x.query))===JSON.stringify(['PRIMARY','FOLLOWUP']),symbols);
 assert.equal(received.filter(x=>x.method==='initialize').length,1);
 assert(!received.some(x=>x.method==='$/cancelRequest'));
 for(const [name,sha] of fixtures)assert.equal(hash(name),sha);
 report.cancelled={state:cancelled.result.state,delivery:waited.data.delivery,cancelledToolError:waited.error};
 report.authorization={identity:auth.identity_sha256,revision:auth.authorization_revision,status:runtime(state)?.status};
 report.passed=checks.every(x=>x.pass);
 assert(report.passed,checks.filter(x=>!x.pass).map(x=>x.label).join('; '));
 console.log(JSON.stringify({passed:true,checks:checks.length,root}));
}finally{
 try{
  if(!fs.existsSync(release))fs.writeFileSync(release,'continue\n');
  await bridge.request('shutdown',{},8000);
  const exit=await bridge.closed;
  report.exit=exit;
  assert.equal(exit.code,0,exit.stderr);
 }finally{
  server.closeAllConnections();
  await new Promise(resolve=>server.close(resolve));
  report.audit=readAudit();
  report.modelResults=Object.fromEntries(byName);
  fs.writeFileSync(path.join(root,'checks.json'),JSON.stringify(report,null,2));
 }
}

