import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn,execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
const [binary,destination]=process.argv.slice(2);assert(binary&&destination);
const root=path.resolve(destination),executable=path.resolve(binary),uiRoot=path.resolve('ReverieCli-ui'),sha=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
assert(!fs.existsSync(root));fs.mkdirSync(root,{recursive:true});
const projectRoot=path.join(root,'project'),appRoot=path.join(root,'app'),source=path.join(root,'source'),runtimeRoot=path.join(root,'desktop');
for(const directory of [projectRoot,path.join(appRoot,'.reverie'),path.join(source,'skills/sample'),runtimeRoot,path.join(root,'kernel/release')])fs.mkdirSync(directory,{recursive:true});
execFileSync('git',['init','-q',projectRoot],{windowsHide:true});
fs.copyFileSync(executable,path.join(root,'kernel/release/reverie.exe'));fs.copyFileSync('LICENSE',path.join(source,'LICENSE'));
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({auto_index:false,mode:'reverie'}));
const sdk=[],checks=[],processes=[];let bridge;
const save=(name,value)=>fs.writeFileSync(path.join(root,name),JSON.stringify(value,null,2));
async function request(action,payload={}){const result=await bridge.request(action,{projectRoot,...payload});sdk.push({action,payload,result});assert.notEqual(result.type,'error',JSON.stringify(result));return result;}
try{
 bridge=startBridge(executable,projectRoot,appRoot);await bridge.ready;await request('initialize');
 async function prepare(version,id){fs.writeFileSync(path.join(source,'plugin.json'),JSON.stringify({name:'invalid-candidate-gui',version,license:'MIT',skills:'./skills',permissions:['files.read']}));fs.writeFileSync(path.join(source,'skills/sample/SKILL.md'),`---\nname: gui-candidate-skill\ndescription: Disposable GUI candidate fixture.\n---\nVersion ${version}\n`);return request('preparePlugin',{source:{kind:'directory',location:source},plugin_id:id});}
 const first=await prepare('1.0.0');await request('activatePlugin',{plugin_id:first.plugin_id,candidate_sha256:first.candidate.sha256,approved_sha256:first.candidate.sha256});
 const second=await prepare('2.0.0',first.plugin_id);await request('activatePlugin',{plugin_id:first.plugin_id,candidate_sha256:second.candidate.sha256,approved_sha256:second.candidate.sha256});
 const store=path.join(appRoot,'.reverie/extensions/installations'),descriptor=path.join(store,'versions',first.plugin_id,second.candidate.sha256,'version.json');assert(fs.existsSync(descriptor));fs.writeFileSync(descriptor,'{ retained invalid descriptor for GUI verification');
 const registry=JSON.parse(fs.readFileSync(path.join(store,'active.json'))),rollback=await request('rollbackPlugin',{pluginId:first.plugin_id,expected_revision:registry.revision});
 const candidate=rollback.plugins.records.find(record=>record.id===first.plugin_id).candidates.find(candidate=>candidate.sha256===second.candidate.sha256);
 assert.equal(candidate.verification,'invalid_descriptor');assert.equal(candidate.approval.available,false);assert.equal(typeof candidate.approval.error,'string');
 const beforeDescriptor=sha(descriptor),beforeRegistry=sha(path.join(store,'active.json'));
 await request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
 fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,theme:'dark',ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic'}}));
 const manifest=[];function collect(directory){for(const entry of fs.readdirSync(directory,{withFileTypes:true})){const file=path.join(directory,entry.name);if(entry.isDirectory())collect(file);else manifest.push({path:path.relative(uiRoot,file),sha256:sha(file)});}}collect(path.join(uiRoot,'dist'));collect(path.join(uiRoot,'dist-electron'));save('ui-manifest.json',manifest);
 const require=createRequire(import.meta.url),options={root,uiRoot,projectRoot,appRoot,runtimeRoot,pluginId:first.plugin_id,candidate,kernel_sha256:sha(executable)};
 for(const phase of ['initial','restart']){
  const file=path.join(root,'options.json');save('options.json',{...options,phase});
  const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-invalid-plugin-electron-probe.cjs'),file],{cwd:uiRoot,windowsHide:true,env:{...process.env,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.join(root,'kernel'),REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot},stdio:['ignore','pipe','pipe']});const chunks=[];child.stdout.on('data',data=>chunks.push(data));child.stderr.on('data',data=>chunks.push(data));const timeout=setTimeout(()=>child.kill(),80000);let code;try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timeout);}fs.writeFileSync(path.join(root,`${phase}.log`),Buffer.concat(chunks));processes.push({phase,pid:child.pid,code});const failure=path.join(root,`${phase}-failed.json`);assert(!fs.existsSync(failure),fs.existsSync(failure)?fs.readFileSync(failure,'utf8'):'');assert.equal(code,0);checks.push(...JSON.parse(fs.readFileSync(path.join(root,`${phase}.json`))).checks);
 }
 assert.equal(sha(descriptor),beforeDescriptor);assert.equal(sha(path.join(store,'active.json')),beforeRegistry);for(const file of manifest)assert.equal(sha(path.join(uiRoot,file.path)),file.sha256);
 save('report.json',{passed:true,executable,kernel_sha256:sha(executable),checks,processes,descriptor_sha256:beforeDescriptor,registry_sha256:beforeRegistry,scope:'Real invalid retained descriptor from native backend, GUI denial and cold restart; isolated extension native candidate only, not the combined release.'});console.log(JSON.stringify({passed:true,checks:checks.length,root}));
}catch(error){save('failed.json',{passed:false,error:String(error.stack||error),checks,processes});console.error(error);process.exitCode=1;}
finally{save('sdk.json',sdk);if(bridge&&bridge.child.exitCode===null)bridge.child.kill();}
