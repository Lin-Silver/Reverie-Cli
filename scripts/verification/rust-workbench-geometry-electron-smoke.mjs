import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [input,destination,geometryFile]=process.argv.slice(2);
assert(input&&destination&&!fs.existsSync(destination),'Frozen package and fresh evidence directory required');
const packageRoot=path.resolve(input),root=path.resolve(destination),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url),sha=p=>createHash('sha256').update(fs.readFileSync(p)).digest('hex');
const identity=JSON.parse(fs.readFileSync(path.join(packageRoot,'identity.json')));
for(const row of identity.records){const p=path.join(packageRoot,row.path);assert.equal(fs.statSync(p).size,row.size);assert.equal(sha(p),row.sha256);}
const appRoot=path.join(root,'app'),projectRoot=path.join(root,'project'),runtimeRoot=path.join(root,'desktop'),home=path.join(root,'home'),temp=path.join(root,'tmp'),target=path.join(root,'kernel');
for(const p of [path.join(appRoot,'.reverie'),projectRoot,runtimeRoot,home,temp])fs.mkdirSync(p,{recursive:true});
fs.cpSync(packageRoot,path.join(target,'release'),{recursive:true,errorOnExist:true});
const traffic=[],server=http.createServer((req,res)=>{traffic.push({method:req.method,path:req.url});res.writeHead(503);res.end('No model or service request is expected.');});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const env={...process.env,HOME:home,USERPROFILE:home,TEMP:temp,TMP:temp,HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:'',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',CARGO_TARGET_DIR:target,REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot,ELECTRON_RUN_AS_NODE:undefined};
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,models:[{model:'geometry-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',max_context_tokens:32000}],active_model_source:'standard',active_model_index:0}));
fs.writeFileSync(path.join(projectRoot,'preview.txt'),'GUI2 workbench preview 中文😀0~\n');
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark',inspectorOpen:false}}));
const ui=[];function collect(dir){for(const e of fs.readdirSync(path.join(uiRoot,dir),{withFileTypes:true})){const p=path.join(dir,e.name);if(e.isDirectory())collect(p);else ui.push({path:p.replaceAll('\\','/'),sha256:sha(path.join(uiRoot,p))});}}collect('dist');collect('dist-electron');
fs.writeFileSync(path.join(root,'ui-manifest.json'),JSON.stringify(ui,null,2)+'\n');
let geometry;
if(geometryFile){const previous=JSON.parse(fs.readFileSync(geometryFile)),priorUi=JSON.parse(fs.readFileSync(path.join(path.dirname(geometryFile),'ui-manifest.json')));assert.deepEqual(priorUi,ui);assert.equal(previous.measurements.length,4);assert(previous.measurements.every(r=>r.png&&r.css.scrollWidth<=r.css.innerWidth));geometry={path:path.resolve(geometryFile),sha256:sha(geometryFile),original_overall_passed:previous.passed,measurements:previous.measurements};}
const options={root,uiRoot,projectRoot,appRoot,runtimeRoot,skipGeometry:!!geometry,title:'Reverie GUI2_GEOMETRY_WORKBENCH_'+Date.now()};fs.writeFileSync(path.join(root,'options.json'),JSON.stringify(options));
let child,bridge;
try{
  bridge=startBridge(path.join(target,'release/reverie.exe'),projectRoot,appRoot,env);await bridge.ready;const reply=await bridge.request('createSession',{name:'Workbench geometry fixture'});assert.equal(reply.type,'session.created');await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
  child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-workbench-geometry-electron-probe.cjs'),path.join(root,'options.json')],{cwd:uiRoot,windowsHide:true,env,stdio:['ignore','pipe','pipe']});
  const chunks=[];child.stdout.on('data',b=>chunks.push(b));child.stderr.on('data',b=>chunks.push(b));let expired=false;const timer=setTimeout(()=>{expired=true;child.kill();},90000);let code;try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timer);}fs.writeFileSync(path.join(root,'electron.log'),Buffer.concat(chunks));
  fs.writeFileSync(path.join(root,'process.json'),JSON.stringify({pid:child.pid,code,expired},null,2)+'\n');assert.equal(expired,false);assert.equal(code,0);const probe=JSON.parse(fs.readFileSync(path.join(root,'probe.json')));assert.equal(probe.passed,true,JSON.stringify(probe));assert.equal(traffic.length,0);for(const row of ui)assert.equal(sha(path.join(uiRoot,row.path)),row.sha256);
  const report={passed:true,executable_sha256:identity.executable_sha256,package_identity_sha256:sha(path.join(packageRoot,'identity.json')),ui_manifest_sha256:sha(path.join(root,'ui-manifest.json')),process:{pid:child.pid,code,expired},traffic,...probe,previous_completed_geometry:geometry,scope:'Actual Electron/native Git error and measured client/CSS/PNG geometry. A supplied prior geometry phase is reused only after exact compiled-UI verification; its original overall failure is retained. No physical desktop input, foreground proof, system DPI/IME, trust change, service call or final-package acceptance.'};fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2)+'\n');console.log(JSON.stringify({passed:true,root,checks:report.checks.length,pid:child.pid}));
}catch(error){fs.writeFileSync(path.join(root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),traffic},null,2));console.error(error);process.exitCode=1;}
finally{if(bridge?.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
