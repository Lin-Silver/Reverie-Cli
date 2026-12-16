import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {fixture,digest} from './opencode-frequency-fixture.mjs';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination]=process.argv.slice(2);
assert(binary&&destination,'Supply a frozen EXE and a new evidence directory.');
assert(!fs.existsSync(destination));
const executable=path.resolve(binary),f=await fixture(path.resolve(destination)),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),checks=[],processes=[];
const sha=file=>digest(fs.readFileSync(file)),config=JSON.parse(fs.readFileSync(f.configPath));
config.models=[{profile_id:'headers-standard',model:'fresh-chat',model_display_name:'Headers Standard',provider:'openai-chat',base_url:f.origin+'/native/openai',api_key:'OPENCODE_FIXTURE_SECRET',custom_headers:{'X-Stored':'SYNTHETIC_STORED_STANDARD'}}];
config.active_model_source='standard';config.active_model_index=0;
config.opencode.custom_headers={'X-Stored':'SYNTHETIC_STORED_OPENCODE'};
config.codex={auth_mode:'none',base_url:f.origin+'/synthetic-codex',custom_headers:{'X-Stored':'SYNTHETIC_STORED_CODEX'}};
fs.writeFileSync(f.configPath,JSON.stringify(config,null,2));
const runtimeRoot=path.join(f.root,'desktop'),user=path.join(f.root,'user'),kernel=path.join(f.root,'kernel/release');
for(const directory of [runtimeRoot,user,kernel])fs.mkdirSync(directory,{recursive:true});
fs.copyFileSync(executable,path.join(kernel,'reverie.exe'));
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot:f.project,coreAppRoot:f.app,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
const collect=dir=>fs.readdirSync(dir,{withFileTypes:true}).flatMap(entry=>entry.isDirectory()?collect(path.join(dir,entry.name)):entry.isFile()?[{path:path.relative(uiRoot,path.join(dir,entry.name)),sha256:sha(path.join(dir,entry.name))}]:[]);
const manifest=[...collect(path.join(uiRoot,'dist')),...collect(path.join(uiRoot,'dist-electron'))];
fs.writeFileSync(path.join(f.root,'ui-manifest.json'),JSON.stringify(manifest,null,2));
const environment={...f.environment,HOME:user,USERPROFILE:user,CODEX_HOME:path.join(user,'.codex'),HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:''};
let bridge,customProviderId;
try{
  bridge=startBridge(executable,f.project,f.app,environment);await bridge.ready;
  const custom=await bridge.request('addCustomProvider',{provider:{name:'Headers Custom',base_url:f.origin+'/catalog',api_key:'OPENCODE_FIXTURE_SECRET',format:'openai-chat'}});assert.notEqual(custom.type,'error',JSON.stringify(custom));customProviderId=custom.provider.id;
  const seeded=await bridge.request('updateCustomProvider',{providerId:customProviderId,patch:{custom_headers:{'X-Stored':'SYNTHETIC_STORED_CUSTOM'}}});assert.notEqual(seeded.type,'error',JSON.stringify(seeded));
  await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;
  for(const phase of ['exercise','restart']){
    const options={phase,root:f.root,uiRoot,projectRoot:f.project,appRoot:f.app,runtimeRoot,configFile:f.configPath,customProviderId,kernel_sha256:sha(executable)};
    const optionsFile=path.join(f.root,phase+'-options.json');fs.writeFileSync(optionsFile,JSON.stringify(options));
    const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-provider-headers-electron-probe.cjs'),optionsFile],{cwd:uiRoot,windowsHide:true,env:{...process.env,...environment,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.dirname(kernel),REVERIE_APP_ROOT:f.app,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot},stdio:['ignore','pipe','pipe']});
    const chunks=[];child.stdout.on('data',bytes=>chunks.push(bytes));child.stderr.on('data',bytes=>chunks.push(bytes));let expired=false;
    const timer=setTimeout(()=>{expired=true;child.kill();},160000);
    let code;try{code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('exit',resolve);});}finally{clearTimeout(timer);}
    fs.writeFileSync(path.join(f.root,phase+'.log'),Buffer.concat(chunks));processes.push({phase,pid:child.pid,code,expired});
    const failure=path.join(f.root,phase+'-failed.json');assert(!fs.existsSync(failure),fs.existsSync(failure)?fs.readFileSync(failure,'utf8'):'');assert(!expired);assert.equal(code,0);
    const report=JSON.parse(fs.readFileSync(path.join(f.root,phase+'.json')));assert(report.passed);checks.push(...report.checks);
  }
  const stored=JSON.parse(fs.readFileSync(f.configPath));
  assert.deepEqual(stored.models[0].custom_headers,{'X-Gui-Header':'SYNTHETIC_STANDARD_GUI'});
  assert.deepEqual(stored.opencode.custom_headers,{'X-Gui-Header':'SYNTHETIC_OPENCODE_GUI'});
  assert.deepEqual(stored.codex.custom_headers,{});
  const customReference=stored.custom_providers.providers.find(item=>item.id===customProviderId);assert(customReference?.profile);
  const customProfilePath=path.join(path.dirname(f.configPath),'Providers',customReference.profile),customProfile=JSON.parse(fs.readFileSync(customProfilePath));assert.equal(customProfile.provider_id,customProviderId);assert.deepEqual(customProfile.custom_headers,{'X-Gui-Custom':'SYNTHETIC_CUSTOM_GUI'});
  fs.writeFileSync(path.join(f.root,'independent-custom-profile.json'),JSON.stringify({path:customProfilePath,sha256:sha(customProfilePath),provider_id:customProfile.provider_id,custom_headers:customProfile.custom_headers},null,2));
  bridge=startBridge(executable,f.project,f.app,environment);await bridge.ready;
  const cold=await bridge.request('getModelSources',{});assert.notEqual(cold.type,'error',JSON.stringify(cold));fs.writeFileSync(path.join(f.root,'independent-cold-models.json'),JSON.stringify(cold,null,2));assert(!JSON.stringify(cold).includes('SYNTHETIC_CUSTOM_GUI'),'Public Custom projection must not expose saved header values');
  const selection=await bridge.request('selectModel',{source:'standard',modelId:'fresh-chat',profileId:'headers-standard'});assert.notEqual(selection.type,'error',JSON.stringify(selection));
  const session=(await bridge.request('createSession',{name:'Headers actual wire'})).session;
  const result=await bridge.request('runPrompt',{sessionId:session.id,runId:'headers-wire',prompt:'VERIFY_SAVED_GUI_HEADERS',noIndex:true});assert.notEqual(result.type,'error',JSON.stringify(result));
  await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;
  if(f.state.failure)throw f.state.failure;
  const wire=f.traffic.find(item=>item.method==='POST'&&item.headers['x-gui-header']==='SYNTHETIC_STANDARD_GUI');assert(wire,'Actual provider HTTP request must use the GUI-saved header');assert(!wire.headers['x-stored']);
  checks.push('Independent disk readback and a new SDK process send the GUI-saved Standard header to the real loopback HTTP receiver.');
  for(const input of manifest)assert.equal(sha(path.join(uiRoot,input.path)),input.sha256,input.path);
  assert.notEqual(processes[0].pid,processes[1].pid);
  fs.writeFileSync(path.join(f.root,'report.json'),JSON.stringify({passed:true,checks,processes,executable,executable_sha256:sha(executable),ui:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json'))),scope:'Actual Electron/IPC Standard, named and Custom configuration; independent readback, cold restart and Standard HTTP wire. Final package, OS IME/DPI and named live services are not certified.'},null,2));
  console.log(JSON.stringify({passed:true,checks:checks.length,root:f.root}));
}catch(error){fs.writeFileSync(path.join(f.root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),checks,processes},null,2));console.error(error);process.exitCode=1;}
finally{if(bridge&&bridge.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}f.save();await f.close();}
