import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn,execFileSync} from 'node:child_process';

const [binary,destination]=process.argv.slice(2);
assert(binary&&destination,'Usage: node rust-lsp-trusted-electron-smoke.mjs <frozen-exe> <new-output>');
const executable=path.resolve(binary),root=path.resolve(destination),uiRoot=path.resolve('ReverieCli-ui');
assert(!fs.existsSync(root));fs.mkdirSync(root,{recursive:true});
const projectRoot=path.join(root,'project'),appRoot=path.join(root,'app'),runtimeRoot=path.join(root,'desktop');
for(const directory of [projectRoot,path.join(appRoot,'.reverie'),runtimeRoot,path.join(projectRoot,'.reverie'),path.join(root,'kernel/release')])fs.mkdirSync(directory,{recursive:true});
execFileSync('git',['init','-q',projectRoot],{windowsHide:true});
fs.writeFileSync(path.join(projectRoot,'.gitignore'),'.reverie/\n');
const sha=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const staged=path.join(root,'kernel/release/reverie.exe');fs.copyFileSync(executable,staged);assert.equal(sha(staged),sha(executable));
const script=path.join(projectRoot,'lsp-fixture.mjs'),secret='GUI_LSP_SYNTHETIC_SECRET';
fs.writeFileSync(script,'process.stdin.resume();\n');
for(const args of [['add','.gitignore','lsp-fixture.mjs'],['-c','user.name=Reverie verification','-c','user.email=verification@localhost','commit','-qm','Disposable LSP and trusted-question fixture']])execFileSync('git',args,{cwd:projectRoot,windowsHide:true,stdio:'ignore'});
fs.writeFileSync(path.join(projectRoot,'.reverie/lsp.json'),JSON.stringify({fixture:{command:process.execPath,args:[script,'--token',secret],cwd:projectRoot,env:{UI_API_KEY:secret},extensions:['.rs'],language_id:'rust'}}));
const requests=[],steps=new Map();let fixtureFailure;
const tool=(name,args)=>({role:'assistant',content:null,tool_calls:[{id:`gui-${requests.length}`,type:'function',function:{name,arguments:JSON.stringify(args)}}]});
const server=http.createServer(async(req,res)=>{
 try{
  if(req.method==='GET'&&req.url==='/requests'){res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify(requests));return;}
  assert.equal(req.url,'/v1/chat/completions');let bytes='';for await(const chunk of req)bytes+=chunk;
  const body=JSON.parse(bytes),prompt=body.messages.findLast(message=>message.role==='user')?.content;
  const mode=typeof prompt==='string'?prompt.match(/GUI_TRUST_(custom|selected|cancel|stop)/)?.[1]:undefined;assert(mode,'Expected fixture prompt');
  const step=steps.get(mode)||0;steps.set(mode,step+1);requests.push({mode,step,body});
  fs.writeFileSync(path.join(root,'provider-requests.json'),JSON.stringify(requests,null,2));
  let message;
  if(step===0)message=tool('evolution_feedback',{action:'propose',feedback:`Preserve explicit GUI ${mode} confirmation`});
  else if(step===1){const result=JSON.parse(body.messages.at(-1).content);assert.equal(result.success,true);message=tool('learning_feedback',{action:'apply',proposal_id:result.data.proposal.id,force:true,confirmed:true,approved:true});}
  else{assert.equal(step,2);const result=JSON.parse(body.messages.at(-1).content);assert.equal(result.success,mode==='selected',JSON.stringify(result));message={role:'assistant',content:`GUI_TRUST_DONE_${mode}`};}
  if(body.stream){const delta=message.tool_calls?{tool_calls:message.tool_calls.map((call,index)=>({...call,index}))}:{content:message.content};res.writeHead(200,{'content-type':'text/event-stream'});res.end(`data: ${JSON.stringify({choices:[{index:0,delta,finish_reason:message.tool_calls?'tool_calls':'stop'}]})}\n\ndata: [DONE]\n\n`);}
  else{res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify({choices:[{index:0,message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));}
 }catch(error){fixtureFailure=error;res.destroy(error);}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const base=`http://127.0.0.1:${server.address().port}`;
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,models:[{model:'gui-trusted',profile_id:'gui-trusted',provider:'openai-chat',base_url:base+'/v1',api_key:'GUI_SYNTHETIC'}],active_model_source:'standard',active_model_index:0,security:{permission_mode:'full_access',permission_level:'workspace_write'}}));
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
const manifest=[];function collect(directory){for(const entry of fs.readdirSync(directory,{withFileTypes:true})){const file=path.join(directory,entry.name);if(entry.isDirectory())collect(file);else manifest.push({path:path.relative(uiRoot,file),sha256:sha(file)});}}
collect(path.join(uiRoot,'dist'));collect(path.join(uiRoot,'dist-electron'));
fs.writeFileSync(path.join(root,'ui-manifest.json'),JSON.stringify(manifest,null,2));
const options={root,uiRoot,projectRoot,appRoot,runtimeRoot,script,secret,base,kernel_sha256:sha(executable)};
const require=createRequire(import.meta.url),processes=[],checks=[];
try{
 for(const phase of ['initial','restart']){
  const file=path.join(root,'options.json');fs.writeFileSync(file,JSON.stringify({...options,phase}));
  const child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.resolve('scripts/verification/rust-lsp-trusted-electron-probe.cjs'),file],{cwd:uiRoot,windowsHide:true,env:{...process.env,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.join(root,'kernel'),REVERIE_APP_ROOT:appRoot,REVERIE_DESKTOP_RUNTIME_ROOT:runtimeRoot},stdio:['ignore','pipe','pipe']});
  const chunks=[];child.stdout.on('data',data=>chunks.push(data));child.stderr.on('data',data=>chunks.push(data));
  const timeout=setTimeout(()=>child.kill(),160000);let code;
  try{code=await new Promise((resolve,reject)=>{child.once('exit',resolve);child.once('error',reject);});}finally{clearTimeout(timeout);}
  fs.writeFileSync(path.join(root,`${phase}.log`),Buffer.concat(chunks));processes.push({phase,pid:child.pid,code});
  assert.ifError(fixtureFailure);const failure=path.join(root,`${phase}-failed.json`);assert(!fs.existsSync(failure),fs.existsSync(failure)?fs.readFileSync(failure,'utf8'):'');assert.equal(code,0,`See ${root}/${phase}-failed.json`);
  const report=JSON.parse(fs.readFileSync(path.join(root,`${phase}.json`)));assert.equal(report.kernel_sha256,options.kernel_sha256);checks.push(...report.checks);
 }
 assert.notEqual(processes[0].pid,processes[1].pid);
 for(const file of manifest)assert.equal(sha(path.join(uiRoot,file.path)),file.sha256);
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,processes,executable,kernel_sha256:options.kernel_sha256,ui_manifest_sha256:sha(path.join(root,'ui-manifest.json')),limitations:['Frozen question01 slice only; no joint backend or package certification.','Electron pointer/key events and captures do not certify OS IME or DPI.','LSP authorization/configuration only; actual language query process already has separate native evidence.']},null,2));
 console.log(JSON.stringify({passed:true,checks:checks.length,root}));
}catch(error){fs.writeFileSync(path.join(root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),checks,processes},null,2));console.error(error);process.exitCode=1;}
finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
