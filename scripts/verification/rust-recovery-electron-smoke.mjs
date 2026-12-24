import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn,spawnSync} from 'node:child_process';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

import {recoveryCandidate} from './rust-recovery-candidate.mjs';

const [input,destination,...args]=process.argv.slice(2);
const reuseSeed=args.length&&!args[0].startsWith('--')?args.shift():undefined;
assert(input&&destination&&!fs.existsSync(destination),'Frozen candidate and fresh evidence directory required');
const candidate=path.resolve(input),root=path.resolve(destination),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),sha=p=>createHash('sha256').update(fs.readFileSync(p)).digest('hex'),save=(name,value)=>fs.writeFileSync(path.join(root,name),JSON.stringify(value,null,2)+'\n');
const frozen=recoveryCandidate(candidate,'e0d98ca419f67388ba79e6d8bb7ed66f6f21e41076f7cdc4d7b298d81d839efc',args);
const {identity,resources}=frozen;
const sourceRoot=reuseSeed?path.resolve(reuseSeed):root;
fs.mkdirSync(root,{recursive:true});
const appRoot=path.join(sourceRoot,'app'),projectRoot=path.join(sourceRoot,'project'),runtimeRoot=path.join(sourceRoot,'desktop'),home=path.join(sourceRoot,'home'),temp=path.join(sourceRoot,'tmp'),target=path.join(sourceRoot,'kernel'),release=path.join(target,'release');
for(const p of [path.join(appRoot,'.reverie'),projectRoot,runtimeRoot,home,temp,release])fs.mkdirSync(p,{recursive:true});
for(const row of [...resources.records,{path:'reverie.exe',sha256:identity.executable_sha256,size:fs.statSync(path.join(candidate,'reverie.exe')).size}]){const source=path.join(candidate,row.path),dest=path.join(release,row.path);assert.equal(fs.statSync(source).size,row.size);assert.equal(sha(source),row.sha256);if(!reuseSeed){fs.mkdirSync(path.dirname(dest),{recursive:true});fs.copyFileSync(source,dest);}assert.equal(sha(dest),row.sha256);}
frozen.verifyStaged(release);
const original=Buffer.from([255,0,239,187,191,...Buffer.from('original\r\n😀')]),modified='  \ufeffreplacement\r\n😀  ',created='  created\r\n😀  ',prompt='  \ufeffExact GUI recovery input\r\n😀  ',existing=path.join(projectRoot,'existing.bin'),newFile=path.join(projectRoot,'new.txt');
if(!reuseSeed)fs.writeFileSync(existing,original);const originalMode=fs.statSync(existing).mode;
const seedHttp=reuseSeed?JSON.parse(fs.readFileSync(path.join(sourceRoot,'model-http.json'))):[];
const priorOptions=reuseSeed?JSON.parse(fs.readFileSync(path.join(sourceRoot,'exercise-options.json'))):null;
const modelHttp=[],controls=[],checks=[],processes=[],sdk=[],stages=[];let bridge,fixtureError;
const modelRequests=()=>seedHttp.length+modelHttp.length;
const files=()=>({existing_sha256:sha(existing),new_exists:fs.existsSync(newFile),new_sha256:fs.existsSync(newFile)?sha(newFile):null});
const server=http.createServer(async(req,res)=>{try{
  const url=new URL(req.url,'http://fixture'),reply=value=>{res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify(value));};
  if(url.pathname==='/fixture/state')return reply({...files(),model_requests:modelRequests(),current_model_requests:modelHttp.length,reused_seed_model_requests:seedHttp.length});
  if(url.pathname==='/fixture/conflict'){assert.equal(req.method,'POST');controls.push('conflict');fs.writeFileSync(existing,'external conflict');return reply(files());}
  if(url.pathname==='/fixture/reset'){assert.equal(req.method,'POST');controls.push('reset');fs.writeFileSync(existing,modified);return reply(files());}
  assert.equal(url.pathname,'/v1/chat/completions');const chunks=[];for await(const b of req)chunks.push(b);const body=JSON.parse(Buffer.concat(chunks));modelHttp.push({path:req.url,body});
  assert(!reuseSeed,'No model replay is allowed while continuing the completed native seed');
  assert.equal(body.model,'recovery-gui-fixture');assert.equal(body.stream,false);assert(body.tools?.some(t=>t.function?.name==='create_file'));assert.equal(body.messages.filter(m=>m.role==='user').at(-1).content,prompt);
  const continuation=body.messages.some(m=>m.role==='tool'),message=continuation?{role:'assistant',content:'Recovery GUI tracked writes completed.'}:{role:'assistant',content:null,tool_calls:[{id:'gui-write-existing',type:'function',function:{name:'create_file',arguments:JSON.stringify({path:'existing.bin',content:modified,overwrite:true})}},{id:'gui-write-new',type:'function',function:{name:'create_file',arguments:JSON.stringify({path:'new.txt',content:created})}}]};
  reply({choices:[{message,finish_reason:continuation?'stop':'tool_calls'}],usage:{prompt_tokens:25,completion_tokens:10}});
}catch(error){fixtureError=error;res.destroy(error);}});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(priorOptions?Number(new URL(priorOptions.base).port):0,'127.0.0.1',resolve);});const base='http://127.0.0.1:'+server.address().port;
const environment={...process.env,HOME:home,USERPROFILE:home,TEMP:temp,TMP:temp,HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:'',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',CARGO_TARGET_DIR:target,REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot,ELECTRON_RUN_AS_NODE:undefined};
if(!reuseSeed){fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,active_model_source:'standard',active_model_index:0,models:[{provider:'openai-chat',model:'recovery-gui-fixture',profile_id:'recovery-gui-profile',base_url:base+'/v1',max_context_tokens:32000}],security:{permission_level:'workspace_write',permission_mode:'strict'}}));
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark',inspectorOpen:false}}));}
const compiled=[];function collect(dir){for(const e of fs.readdirSync(path.join(uiRoot,dir),{withFileTypes:true})){const p=path.join(dir,e.name);if(e.isDirectory())collect(p);else compiled.push({path:p.replaceAll('\\','/'),sha256:sha(path.join(uiRoot,p))});}}collect('dist');collect('dist-electron');save('ui-manifest.json',compiled);
const verifiers=[process.argv[1],'scripts/verification/rust-recovery-candidate.mjs','scripts/verification/rust-builtin-distribution-smoke.mjs','scripts/verification/rust-recovery-electron-probe.cjs','scripts/verification/rust-recovery-readback.mjs','scripts/verification/rust-bridge-client.mjs'].map(p=>({path:path.resolve(p),sha256:sha(path.resolve(p))}));save('verification-manifest.json',verifiers);
const executable=path.join(release,'reverie.exe'),request=async(action,payload={})=>{const reply=await bridge.request(action,{projectRoot,...payload},30000);sdk.push({action,payload,reply});if(fixtureError)throw fixtureError;return reply;};
try{
  let inputs;
  if(reuseSeed){
    assert.equal(path.dirname(sourceRoot),path.dirname(root));assert.equal(seedHttp.length,2);assert.equal(JSON.parse(fs.readFileSync(path.join(sourceRoot,'seed.json'))).passed,true);
    inputs=JSON.parse(fs.readFileSync(path.join(sourceRoot,'inputs.json')));frozen.verifySeed(inputs);assert.equal(inputs.projectRoot,projectRoot);assert.equal(inputs.appRoot,appRoot);assert.equal(inputs.executable_sha256,identity.executable_sha256);assert.equal(inputs.original_sha256,shaBuffer(original));assert.equal(inputs.original_mode,originalMode);assert.equal(sha(existing),inputs.modified_sha256);assert.equal(sha(newFile),inputs.created_sha256);
    const priorIpc=JSON.parse(fs.readFileSync(path.join(sourceRoot,'exercise-ipc.json')));assert(!priorIpc.some(row=>row.action==='rollbackCheckpoint'));for(const row of JSON.parse(fs.readFileSync(path.join(sourceRoot,'ui-manifest.json'))))assert.equal(sha(path.join(uiRoot,row.path)),row.sha256);
    save('inputs.json',inputs);save('seed-reuse-audit.json',{passed:true,parent:sourceRoot,inputs_sha256:sha(path.join(sourceRoot,'inputs.json')),seed_sha256:sha(path.join(sourceRoot,'seed.json')),model_http_sha256:sha(path.join(sourceRoot,'model-http.json')),reused_model_requests:seedHttp.length,current_model_requests:0,no_prior_rollback:true,current_exact_modified_bytes:true,scope:'Reuse the already completed native seed; no repeated file tools/model prompt/config writes. Bind the same original loopback port as a zero-replay guard.'});checks.push('The completed native seed is reused by exact candidate/UI/input/current-file hashes, with no previous rollback and no new model run.');
  }else{
  bridge=startBridge(executable,projectRoot,appRoot,environment);await bridge.ready;await request('initialize');const empty=await request('getRecovery');assert.equal(empty.recovery.available,false);assert(!fs.existsSync(path.join(appRoot,'.reverie/recovery')));
  const sessionName='Recovery GUI native fixture',createdSession=await request('createSession',{name:sessionName}),sessionId=createdSession.session.id,runId='gui-recovery-seed',approved=new Set();let settled=false;
  const pending=request('runPrompt',{sessionId,runId,prompt,noIndex:true}).finally(()=>{settled=true;});
  while(!settled){for(const event of bridge.events.map(r=>r.event).filter(e=>e?.run_id===runId&&e.type==='approval.request')){if(approved.has(event.approval_id))continue;approved.add(event.approval_id);const answer=await request('resolveApproval',{sessionId,runId,approvalId:event.approval_id,decision:'once'});assert.equal(answer.type,'approval.resolved');}await delay(10);}
  assert.equal((await pending).type,'prompt.result');assert.equal(modelHttp.length,2);assert.equal(fs.readFileSync(existing,'utf8'),modified);assert.equal(fs.readFileSync(newFile,'utf8'),created);const observed=await request('getRecovery',{sessionId});assert.equal(observed.recovery.available,true);assert.equal(observed.recovery.checkpoints.length,1);
  inputs={...(args.length?frozen.evidence:{}),projectRoot,appRoot,sessionId,sessionName,runId,prompt,original_base64:original.toString('base64'),original_sha256:shaBuffer(original),original_mode:originalMode,modified_sha256:shaBuffer(Buffer.from(modified)),created_sha256:shaBuffer(Buffer.from(created)),conflict_sha256:shaBuffer(Buffer.from('external conflict')),checkpointId:observed.recovery.checkpoints[0].id,initial_revision:observed.recovery.revision,executable_sha256:identity.executable_sha256};save('inputs.json',inputs);save('seed.json',{passed:true,approvals:approved.size,files:files(),recovery:observed.recovery});checks.push('The actual frozen Host executes two tracked file tools over a local model, preserving raw input and an isolated native checkpoint; no headless permission override.');
  await request('shutdown');const seedExit=await bridge.closed;assert.equal(seedExit.code,0);processes.push({stage:'seed',pid:bridge.child.pid,code:seedExit.code,expired:false});bridge=undefined;
  }
  let ledgerBeforeCold;
  for(const stage of ['exercise','restart']){
    if(stage==='restart')ledgerBeforeCold=sha(path.join(appRoot,'.reverie/recovery/recovery.sqlite3'));
    const options={root,stage,uiRoot,projectRoot,appRoot,runtimeRoot,base,...inputs,holdCompletedDelivery:stage==='exercise'};save(stage+'-options.json',options);
    const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-recovery-electron-probe.cjs'),path.join(root,stage+'-options.json')],{cwd:uiRoot,windowsHide:true,env:environment,stdio:['ignore','pipe','pipe']});const chunks=[];child.stdout.on('data',b=>chunks.push(b));child.stderr.on('data',b=>chunks.push(b));let expired=false;const timer=setTimeout(()=>{expired=true;child.kill();},90000);let code;try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timer);}fs.writeFileSync(path.join(root,stage+'.log'),Buffer.concat(chunks));processes.push({stage,pid:child.pid,code,expired});save('processes.json',processes);assert.equal(expired,false);assert.equal(code,0);const result=JSON.parse(fs.readFileSync(path.join(root,stage+'.json')));stages.push(result);assert.equal(result.functional_passed,true,JSON.stringify(result));
    if(stage==='restart')assert.equal(sha(path.join(appRoot,'.reverie/recovery/recovery.sqlite3')),ledgerBeforeCold);
  }
  assert.equal(modelRequests(),2);assert.deepEqual(fs.readFileSync(existing),original);assert(!fs.existsSync(newFile));assert.equal(fs.statSync(existing).mode,originalMode);
  save('sdk.json',sdk);const seedSdk=path.join(reuseSeed?sourceRoot:root,'sdk.json');save('readback-input.json',{...inputs,native_seed_sdk:seedSdk,native_seed_sdk_sha256:sha(seedSdk)});
  const readback=spawnSync(process.execPath,[path.resolve('scripts/verification/rust-recovery-readback.mjs'),path.join(root,'readback-input.json'),path.join(root,'readback.json')],{cwd:process.cwd(),windowsHide:true,encoding:'utf8',env:environment});fs.writeFileSync(path.join(root,'readback.stdout.log'),readback.stdout||'');fs.writeFileSync(path.join(root,'readback.stderr.log'),readback.stderr||'');assert.equal(readback.status,0,readback.stderr);const independent=JSON.parse(fs.readFileSync(path.join(root,'readback.json')));assert.equal(independent.passed,true);checks.push('Two owned Electron processes exit naturally; independent file bytes/mode, absent new file, schema7, raw prompt and committed recovery ledger persist through cold read-only GUI inspection.');
  frozen.verifyStaged(release);
  for(const row of compiled)assert.equal(sha(path.join(uiRoot,row.path)),row.sha256);for(const row of verifiers)assert.equal(sha(row.path),row.sha256);const visual=stages.every(s=>s.visual_passed);save('report.json',{passed:visual,functional_passed:true,visual_passed:visual,checks,stages,processes,executable_sha256:identity.executable_sha256,...frozen.evidence,ui_manifest_sha256:sha(path.join(root,'ui-manifest.json')),verification_manifest_sha256:sha(path.join(root,'verification-manifest.json')),model_requests:modelRequests(),current_model_requests:modelHttp.length,reused_seed:reuseSeed?{root:sourceRoot,model_requests:seedHttp.length,audit_sha256:sha(path.join(root,'seed-reuse-audit.json'))}:null,controls,readback_sha256:sha(path.join(root,'readback.json')),scope:'Actual frozen Host→IPC→GUI→files/SQLite/cold flow with a local first-party model. Successful native completion delivery is deliberately held to exercise actual late Stop without fabricating a result. Not before-mutation Stop, all crash boundaries, physical input/system DPI or final union/package acceptance.'});console.log(JSON.stringify({passed:visual,functional_passed:true,visual_passed:visual,root}));if(!visual)process.exitCode=1;
}catch(error){save('failed.json',{passed:false,error:String(error.stack||error),checks,stages,processes});console.error(error);process.exitCode=1;}
finally{save('sdk.json',sdk);save('model-http.json',modelHttp);if(bridge?.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
function shaBuffer(bytes){return createHash('sha256').update(bytes).digest('hex');}
