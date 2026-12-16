import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {callbackFixture} from './rust-mcp-callback-fixture.mjs';
import {fileSha} from './rust-plugin-update-fixture.mjs';

const [binary,destination,...selected]=process.argv.slice(2);assert(binary&&destination);
const executable=path.resolve(binary),fixture=await callbackFixture(destination,executable),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),checks=[],processes=[];
const cases=selected.length?selected:['sampling-success','sampling-decline','sampling-text','sampling-response-decline','sampling-cancel','sampling-response-cancel','sampling-stop','sampling-parent-finishes','elicitation-success','elicitation-text','elicitation-decline','elicitation-cancel','elicitation-invalid','elicitation-stop'];
const manifest=[],collect=directory=>{for(const entry of fs.readdirSync(directory,{withFileTypes:true})){const file=path.join(directory,entry.name);if(entry.isDirectory())collect(file);else manifest.push({path:path.relative(uiRoot,file),sha256:fileSha(file)});}};
collect(path.join(uiRoot,'dist'));collect(path.join(uiRoot,'dist-electron'));fs.writeFileSync(path.join(fixture.root,'ui-manifest.json'),JSON.stringify(manifest,null,2));
const kernel=path.join(fixture.root,'kernel/release');fs.mkdirSync(kernel,{recursive:true});fs.copyFileSync(executable,path.join(kernel,'reverie.exe'));
async function phase(name,extra={}){
  const options={phase:name,uiRoot,root:fixture.root,projectRoot:fixture.projectRoot,appRoot:fixture.appRoot,runtimeRoot:fixture.runtimeRoot,base:fixture.base,cases,kernel_sha256:fileSha(executable),...extra},optionsFile=path.join(fixture.root,name+'-options.json');fs.writeFileSync(optionsFile,JSON.stringify(options));
  const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-mcp-callback-electron-probe.cjs'),optionsFile],{cwd:uiRoot,windowsHide:true,env:{...process.env,...fixture.environment,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.dirname(kernel),REVERIE_APP_ROOT:fixture.appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:fixture.runtimeRoot},stdio:['ignore','pipe','pipe']});
  const chunks=[];child.stdout.on('data',bytes=>chunks.push(bytes));child.stderr.on('data',bytes=>chunks.push(bytes));let expired=false;const timer=setTimeout(()=>{expired=true;child.kill();},300000);let code;
  try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timer);}
  fs.writeFileSync(path.join(fixture.root,name+'.log'),Buffer.concat(chunks));processes.push({phase:name,pid:child.pid,code,expired});fixture.assertHealthy();const failed=path.join(fixture.root,name+'-failed.json');assert(!fs.existsSync(failed),fs.existsSync(failed)?fs.readFileSync(failed,'utf8'):'');assert(!expired);assert.equal(code,0);const report=JSON.parse(fs.readFileSync(path.join(fixture.root,name+'.json')));checks.push(...report.checks);return report;
}
try{
  await phase('interactive');const pending=await phase('pending'),beforeRestart=fixture.snapshot();await phase('restart',{pending,beforeRestart});
  for(const entry of manifest)assert.equal(fileSha(path.join(uiRoot,entry.path)),entry.sha256,entry.path);
  const report={passed:true,checks,processes,executable,executable_sha256:fileSha(executable),ui:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json'))),ui_manifest_sha256:fileSha(path.join(fixture.root,'ui-manifest.json')),scope:'Actual Electron/preload/IPC and frozen Rust Host with real first-party loopback MCP producer. Native OS input, live third-party service, final union/package and other platforms are separate gates.'};fs.writeFileSync(path.join(fixture.root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify({passed:true,checks:checks.length,root:fixture.root}));
}catch(error){fs.writeFileSync(path.join(fixture.root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),checks,processes},null,2));console.error(error);process.exitCode=1;}
finally{await fixture.close();}
