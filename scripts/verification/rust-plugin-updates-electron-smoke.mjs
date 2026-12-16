import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {pluginUpdateFixture,fileSha} from './rust-plugin-update-fixture.mjs';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination,mode]=process.argv.slice(2);assert(binary&&destination&&(!mode||mode==='startup'),'Supply frozen EXE, new output directory and optional startup mode.');
const fixture=await pluginUpdateFixture(destination,binary),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),processes=[],checks=[];
const manifest=[];function collect(directory){for(const entry of fs.readdirSync(directory,{withFileTypes:true})){const file=path.join(directory,entry.name);if(entry.isDirectory())collect(file);else manifest.push({path:path.relative(uiRoot,file),sha256:fileSha(file)});}}
collect(path.join(uiRoot,'dist'));collect(path.join(uiRoot,'dist-electron'));fs.writeFileSync(path.join(fixture.root,'ui-manifest.json'),JSON.stringify(manifest,null,2));
const kernel=path.join(fixture.root,'kernel/release');fs.mkdirSync(kernel,{recursive:true});fs.copyFileSync(fixture.executable,path.join(kernel,'reverie.exe'));
try{
  if(mode==='startup'){
    const bridge=startBridge(fixture.executable,fixture.projectRoot,fixture.appRoot,fixture.environment);await bridge.ready;
    try{const response=await bridge.request('setPluginAutoUpdate',{pluginId:fixture.pluginId,auto_update:true});assert.notEqual(response.type,'error',JSON.stringify(response));}finally{await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);}
  }
  for(const phase of mode==='startup'?['startup-cancel','startup-complete']:['initial','restart']){
    if(mode==='startup'){fixture.commit(phase);fixture.setHold(phase==='startup-cancel');}
    const options={root:fixture.root,uiRoot,projectRoot:fixture.projectRoot,appRoot:fixture.appRoot,runtimeRoot:fixture.runtimeRoot,base:fixture.base,pluginId:fixture.pluginId,beforeSha:fixture.beforeSha,kernel_sha256:fileSha(fixture.executable),phase};
    const optionsFile=path.join(fixture.root,'options.json');fs.writeFileSync(optionsFile,JSON.stringify(options));
    const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-plugin-updates-electron-probe.cjs'),optionsFile],{cwd:uiRoot,windowsHide:true,env:{...process.env,...fixture.environment,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.dirname(kernel),REVERIE_APP_ROOT:fixture.appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:fixture.runtimeRoot},stdio:['ignore','pipe','pipe']});
    const chunks=[];child.stdout.on('data',b=>chunks.push(b));child.stderr.on('data',b=>chunks.push(b));let expired=false;const timer=setTimeout(()=>{expired=true;child.kill();},160000);
    let code;try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timer);}
    fs.writeFileSync(path.join(fixture.root,phase+'.log'),Buffer.concat(chunks));processes.push({phase,pid:child.pid,code,expired});assert(!expired,'Electron verifier exceeded its deadline.');assert.equal(code,0,fs.existsSync(path.join(fixture.root,phase+'-failed.json'))?fs.readFileSync(path.join(fixture.root,phase+'-failed.json'),'utf8'):'See phase log.');
    assert(!fs.existsSync(path.join(fixture.root,phase+'-failed.json')),fs.existsSync(path.join(fixture.root,phase+'-failed.json'))?fs.readFileSync(path.join(fixture.root,phase+'-failed.json'),'utf8'):'');const result=JSON.parse(fs.readFileSync(path.join(fixture.root,phase+'.json')));assert.equal(result.kernel_sha256,options.kernel_sha256);checks.push(...result.checks);
  }
  for(const entry of manifest)assert.equal(fileSha(path.join(uiRoot,entry.path)),entry.sha256,entry.path);
  assert.notEqual(processes[0].pid,processes[1].pid);
  fs.writeFileSync(path.join(fixture.root,'report.json'),JSON.stringify({passed:true,mode:mode||'manual',checks,processes,executable:fixture.executable,kernel_sha256:fileSha(fixture.executable),ui:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json'))),ui_manifest_sha256:fileSha(path.join(fixture.root,'ui-manifest.json')),limitations:['Development candidate, not final release or packaged acceptance.','Actual Electron pointer/key events and screenshots do not establish OS keyboard, IME or system DPI.',mode==='startup'?'Renderer loading was deliberately delayed until real native started/final events; no synthetic native event was injected.':'Explicit refresh only; startup-once remains a separate acceptance row.']},null,2));console.log(JSON.stringify({passed:true,checks:checks.length,root:fixture.root}));
}catch(error){fs.writeFileSync(path.join(fixture.root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),processes,checks},null,2));console.error(error);process.exitCode=1;}
finally{fixture.setHold(false);await fixture.close();}
