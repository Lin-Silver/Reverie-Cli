import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn,spawnSync} from 'node:child_process';

import {recoveryCandidate} from './rust-recovery-candidate.mjs';

const [source,candidateInput,destination,...args]=process.argv.slice(2);
assert(source&&candidateInput&&destination&&!fs.existsSync(destination));
const seed=path.resolve(source),candidate=path.resolve(candidateInput),root=path.resolve(destination),ui=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),sha=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const inputs=JSON.parse(fs.readFileSync(path.join(seed,'inputs.json'))),appRoot=inputs.appRoot,projectRoot=inputs.projectRoot;
const frozen=recoveryCandidate(candidate,'eee63bc37b7eb3ad83a22879bb31b18e31bf88dc46a6143087e5401bd0352b2f',args);
const {resources,identity:{executable_sha256:exeSha}}=frozen;
if (args.length) {
  frozen.verifySeed(inputs);
  assert.equal(JSON.parse(fs.readFileSync(path.join(seed,'report.json'))).passed, true, 'A completed recovery seed is required');
  assert.equal(inputs.projectRoot, path.join(seed, 'project'));
  assert.equal(inputs.appRoot, path.join(seed, 'app'));
}
assert.equal(path.dirname(seed),path.dirname(root));assert.equal(sha(path.join(projectRoot,'existing.bin')),inputs.original_sha256);assert(!fs.existsSync(path.join(projectRoot,'new.txt')));
fs.mkdirSync(root);const save=(name,value)=>fs.writeFileSync(path.join(root,name),JSON.stringify(value,null,2)+'\n'),runtimeRoot=path.join(root,'desktop'),target=path.join(root,'kernel'),release=path.join(target,'release'),temp=path.join(root,'tmp');
fs.cpSync(appRoot,path.join(root,'before-app'),{recursive:true});fs.cpSync(path.join(seed,'desktop'),runtimeRoot,{recursive:true});fs.mkdirSync(release,{recursive:true});fs.mkdirSync(temp);
for(const row of [...resources.records,{path:'reverie.exe',sha256:exeSha,size:fs.statSync(path.join(candidate,'reverie.exe')).size}]){const src=path.join(candidate,row.path),dest=path.join(release,row.path);assert.equal(fs.statSync(src).size,row.size);assert.equal(sha(src),row.sha256);fs.mkdirSync(path.dirname(dest),{recursive:true});fs.copyFileSync(src,dest);assert.equal(sha(dest),row.sha256);}
frozen.verifyStaged(release);
const compiled=[];function collect(dir){for(const entry of fs.readdirSync(path.join(ui,dir),{withFileTypes:true})){const file=path.join(dir,entry.name);if(entry.isDirectory())collect(file);else compiled.push({path:file,sha256:sha(path.join(ui,file))});}}collect('dist');collect('dist-electron');save('ui-manifest.json',compiled);
const verifiers=[process.argv[1],'scripts/verification/rust-recovery-candidate.mjs','scripts/verification/rust-builtin-distribution-smoke.mjs','scripts/verification/rust-recovery-electron-probe.cjs','scripts/verification/rust-recovery-readback.mjs'].map(file=>({path:path.resolve(file),sha256:sha(path.resolve(file))}));save('verification-manifest.json',verifiers);fs.mkdirSync(path.join(root,'verifiers'));for(const row of verifiers)fs.copyFileSync(row.path,path.join(root,'verifiers',path.basename(row.path)));
const unexpected=[];const server=http.createServer((request,response)=>{response.setHeader('content-type','application/json');if(request.url==='/fixture/state'){response.end(JSON.stringify({model_requests:2+unexpected.length,current_model_requests:unexpected.length,reused_seed_model_requests:2,existing_sha256:sha(path.join(projectRoot,'existing.bin')),new_exists:fs.existsSync(path.join(projectRoot,'new.txt'))}));}else{unexpected.push({method:request.method,url:request.url});response.statusCode=409;response.end(JSON.stringify({error:'No model or tool replay is allowed in this refresh-only regression.'}));}});
const port=Number(new URL(JSON.parse(fs.readFileSync(path.join(seed,'exercise-options.json'))).base).port);await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(port,'127.0.0.1',resolve);});
const env={...process.env,HOME:path.join(seed,'home'),USERPROFILE:path.join(seed,'home'),TEMP:temp,TMP:temp,HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:'',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',CARGO_TARGET_DIR:target,REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot,ELECTRON_RUN_AS_NODE:undefined};
const startedAt=new Date().toISOString(),options={root,stage:'reload',uiRoot:ui,projectRoot,appRoot,runtimeRoot,base:'http://127.0.0.1:'+port,...inputs,reloadOnly:true,holdCompletedDelivery:false,source_seed_executable_sha256:inputs.executable_sha256,executable_sha256:exeSha};save('options.json',options);let owned;
try{
  owned=spawn(require(path.join(ui,'node_modules/electron')),[path.resolve('scripts/verification/rust-recovery-electron-probe.cjs'),path.join(root,'options.json')],{cwd:ui,env,windowsHide:true,stdio:['ignore','pipe','pipe']});const log=[];owned.stdout.on('data',chunk=>log.push(chunk));owned.stderr.on('data',chunk=>log.push(chunk));let expired=false;const timer=setTimeout(()=>{expired=true;owned.kill();},90000);let code;try{code=await new Promise((resolve,reject)=>{owned.once('exit',resolve);owned.once('error',reject);});}finally{clearTimeout(timer);}fs.writeFileSync(path.join(root,'electron.log'),Buffer.concat(log));save('process.json',{pid:owned.pid,code,expired});assert.equal(expired,false);assert.equal(code,0);const result=JSON.parse(fs.readFileSync(path.join(root,'reload.json')));assert.equal(result.functional_passed,true,JSON.stringify(result));assert.equal(result.visual_passed,true,JSON.stringify(result));assert.equal(unexpected.length,0);
  const seedSdk=path.join(seed,'sdk.json');save('readback-input.json',{...inputs,native_seed_sdk:seedSdk,native_seed_sdk_sha256:sha(seedSdk)});const readback=spawnSync(process.execPath,[path.resolve('scripts/verification/rust-recovery-readback.mjs'),path.join(root,'readback-input.json'),path.join(root,'readback.json')],{cwd:process.cwd(),env,windowsHide:true,encoding:'utf8'});fs.writeFileSync(path.join(root,'readback.log'),(readback.stdout||'')+(readback.stderr||''));assert.equal(readback.status,0);assert.equal(JSON.parse(fs.readFileSync(path.join(root,'readback.json'))).passed,true);for(const row of compiled)assert.equal(sha(path.join(ui,row.path)),row.sha256);for(const row of verifiers)assert.equal(sha(row.path),row.sha256);
  frozen.verifyStaged(release);
  save('report.json',{passed:true,startedAt,finishedAt:new Date().toISOString(),executable_sha256:exeSha,...frozen.evidence,ui:JSON.parse(fs.readFileSync(path.join(ui,'dist-electron/reverie-build.json'))),ui_manifest_sha256:sha(path.join(root,'ui-manifest.json')),verifiers_sha256:sha(path.join(root,'verification-manifest.json')),process:{pid:owned.pid,code,expired},checks:result.checks,snapshots:result.snapshots,readback_sha256:sha(path.join(root,'readback.json')),current_model_requests:unexpected.length,reused_completed_seed:seed,source_seed_executable_sha256:inputs.executable_sha256,scope:'A refresh-only idempotent GUI regression with a preserved before-app backup. The original seed owns the model, two file tools, conflict, cancellation and cold restart results. Fresh file mutation, native keyboard/DPI, packaging and other platforms remain outside this check.'});console.log(JSON.stringify({passed:true,root}));
}catch(error){save('failed.json',{passed:false,startedAt,finishedAt:new Date().toISOString(),error:String(error.stack||error)});console.error(error);process.exitCode=1;}
finally{save('unexpected-http.json',unexpected);server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
