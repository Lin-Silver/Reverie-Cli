import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [input,destination]=process.argv.slice(2);
assert(input&&destination&&!fs.existsSync(destination),'Package02 and fresh evidence directory required');
const packageRoot=path.resolve(input),root=path.resolve(destination),uiRoot=path.resolve('ReverieCli-ui'),require=createRequire(import.meta.url);
const appRoot=path.join(root,'app'),projectRoot=path.join(root,'project'),runtimeRoot=path.join(root,'desktop'),home=path.join(root,'home'),temp=path.join(root,'tmp'),kernel=path.join(root,'kernel/release');
const hash=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
for(const dir of [path.join(appRoot,'.reverie'),projectRoot,runtimeRoot,home,temp])fs.mkdirSync(dir,{recursive:true});
const identity=JSON.parse(fs.readFileSync(path.join(packageRoot,'identity.json')));
for(const row of identity.records){const file=path.join(packageRoot,row.path);assert.equal(fs.statSync(file).size,row.size);assert.equal(hash(file),row.sha256);}
fs.cpSync(packageRoot,kernel,{recursive:true,errorOnExist:true});
const executable=path.join(kernel,'reverie.exe'),environment={HOME:home,USERPROFILE:home,TEMP:temp,TMP:temp,MEDIA_GUI_ENV:'SYNTHETIC_MEDIA_ENV_KEY',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:''};
const traffic=[],processes=[],checks=[];let fixtureError,bridge,failNext=false;
const server=http.createServer(async(req,res)=>{
  try{
    if(req.url==='/fixture/state'){res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify({traffic}));return;}
    if(req.url==='/fixture/fail-next'){failNext=true;res.writeHead(200);res.end('{}');return;}
    const row={method:req.method,path:req.url,authorization:req.headers.authorization,rawHeaders:req.rawHeaders};traffic.push(row);
    assert.equal(req.method,'GET');assert(['/image/v1/models','/video/v1/models'].includes(req.url));
    const image=req.url.startsWith('/image/');assert.equal(req.headers.authorization,'Bearer '+(image?environment.MEDIA_GUI_ENV:'SYNTHETIC_VIDEO_REPLACEMENT'));
    assert.equal(req.rawHeaders.filter((value,index)=>index%2===0&&value.toLowerCase()==='authorization').length,1);
    if(failNext){failNext=false;res.writeHead(503,{'content-type':'application/json'});res.end('{"error":"catalogue deliberately unavailable"}');return;}
    res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify({data:(image?['image-a','image-b']:['video-a','video-b']).map(id=>({id,output_modalities:[image?'image':'video']}))}));
  }catch(error){fixtureError=error;res.writeHead(500);res.end('{}');}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const base='http://127.0.0.1:'+server.address().port;
const configFile=path.join(appRoot,'.reverie/config.json');
const original=Buffer.from('\ufeff'+JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,models:[{model:'media-ui-fixture',provider:'openai-chat',base_url:base+'/chat/v1',max_context_tokens:32000}],active_model_source:'standard',active_model_index:0,unknown:{preserve:'中文原文\r\n😀'},text_to_image:{active_source:'aihubmix',aihubmix:{base_url:base+'/image/v1',api_key:'SYNTHETIC_ORIGINAL_KEY',default_model:'image-stored'}},text_to_video:{active_source:'local',local:{model:'legacy-video-original'}}},null,2).replaceAll('\n','\r\n')+'\r\n');
fs.writeFileSync(configFile,original);fs.writeFileSync(path.join(root,'original-config.bin'),original);
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
const manifest=[];function collect(dir){for(const entry of fs.readdirSync(dir,{withFileTypes:true})){const file=path.join(dir,entry.name);if(entry.isDirectory())collect(file);else manifest.push({path:path.relative(uiRoot,file),sha256:hash(file)});}}
collect(path.join(uiRoot,'dist'));collect(path.join(uiRoot,'dist-electron'));fs.writeFileSync(path.join(root,'ui-manifest.json'),JSON.stringify(manifest,null,2));
try{
  bridge=startBridge(executable,projectRoot,appRoot,environment);await bridge.ready;
  const initial=await bridge.request('initialize');assert.equal(initial.type,'state',JSON.stringify(initial));
  const created=await bridge.request('createSession',{name:'Preserved media snapshot'});assert.equal(created.type,'session.created');
  const old=await bridge.request('getConversationConfig',{sessionId:created.session.id});assert.equal(old.type,'conversation.config');
  fs.writeFileSync(path.join(root,'old-session.json'),JSON.stringify(old,null,2));
  await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
  assert.equal(traffic.length,0);const backups=fs.readdirSync(path.join(appRoot,'.reverie/backups')).map(name=>path.join(appRoot,'.reverie/backups',name));assert(backups.some(file=>fs.readFileSync(file).equals(original)));
  checks.push('Actual compatible/incompatible startup migration preserves an exact BOM/CRLF backup and makes no directory or generation request.');
  for(const phase of ['exercise','restart']){
    const options={phase,root,uiRoot,appRoot,projectRoot,runtimeRoot,base,configFile,kernel_sha256:identity.executable_sha256,diagnostics:initial.state.settings.media.diagnostics,bridgeClient:path.resolve('scripts/verification/rust-bridge-client.mjs')};
    const optionsFile=path.join(root,phase+'-options.json');fs.writeFileSync(optionsFile,JSON.stringify(options));
    const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-media-electron-probe.cjs'),optionsFile],{cwd:uiRoot,windowsHide:true,env:{...process.env,...environment,CARGO_TARGET_DIR:path.dirname(kernel),ELECTRON_RUN_AS_NODE:undefined,REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot},stdio:['ignore','pipe','pipe']});
    const chunks=[];child.stdout.on('data',b=>chunks.push(b));child.stderr.on('data',b=>chunks.push(b));let expired=false;const timer=setTimeout(()=>{expired=true;child.kill();},120000);let code;
    try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timer);}
    fs.writeFileSync(path.join(root,phase+'.log'),Buffer.concat(chunks));processes.push({phase,pid:child.pid,code,expired});
    const failed=path.join(root,phase+'-failed.json');assert(!fs.existsSync(failed),fs.existsSync(failed)?fs.readFileSync(failed,'utf8'):'');assert.equal(code,0);assert(!expired);
    checks.push(...JSON.parse(fs.readFileSync(path.join(root,phase+'.json'))).checks);if(fixtureError)throw fixtureError;
  }
  bridge=startBridge(executable,projectRoot,appRoot,environment);await bridge.ready;
  const restored=await bridge.request('getConversationConfig',{sessionId:created.session.id});assert.deepEqual(restored.configuration,old.configuration);
  const current=await bridge.request('listSettings');assert.equal(current.settings.media.text_to_image.default_model,'image-b');assert.equal(current.settings.media.text_to_video.default_model,'video-b');assert.equal(current.settings.media.text_to_video.api_format,'agnes');
  assert.equal(traffic.length,4);const database=new DatabaseSync(path.toNamespacedPath(path.join(initial.state.workspace.project_data_dir,'conversations.sqlite3')),{readOnly:true});
  try{const row=database.prepare('SELECT metadata FROM conversations WHERE id=?').get(created.session.id);assert.deepEqual(JSON.parse(row.metadata).runtime_config,old.configuration);fs.writeFileSync(path.join(root,'independent-sqlite.json'),JSON.stringify({integrity:database.prepare('PRAGMA integrity_check').all().map(row=>({...row})),conversation:{...row}},null,2));}finally{database.close();}
  fs.writeFileSync(path.join(root,'cold-sdk-readback.json'),JSON.stringify({settings:current,conversation:restored},null,2));
  await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
  const saved=JSON.parse(fs.readFileSync(configFile));assert.equal(saved.unknown.preserve,'中文原文\r\n😀');assert.equal(saved.text_to_image.api_key_env,'MEDIA_GUI_ENV');assert(!saved.text_to_image.api_key);assert.equal(saved.text_to_video.api_key,'SYNTHETIC_VIDEO_REPLACEMENT');
  for(const row of manifest)assert.equal(hash(path.join(uiRoot,row.path)),row.sha256,row.path);
  checks.push('Independent cold SDK and readonly SQLite retain the old conversation snapshot while new image/video defaults and credential sources persist with no HTTP replay.');
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,processes,traffic,executable_sha256:identity.executable_sha256,package_identity_sha256:hash(path.join(packageRoot,'identity.json')),ui:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json'))),scope:'Actual isolated Electron/IPC/native config/directory/HTTP/file/SQLite/cold process. No real service, physical desktop/DPI/IME or final package certification.'},null,2));console.log(JSON.stringify({passed:true,root,checks:checks.length}));
}catch(error){fs.writeFileSync(path.join(root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),processes,checks},null,2));console.error(error);process.exitCode=1;}
finally{if(bridge?.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}server.closeAllConnections();await new Promise(resolve=>server.close(resolve));fs.writeFileSync(path.join(root,'fixture-audit.json'),JSON.stringify({traffic,error:fixtureError?.stack},null,2));}
