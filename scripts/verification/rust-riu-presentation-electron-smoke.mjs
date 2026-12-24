import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {startBridge} from './rust-bridge-client.mjs';
import {fileURLToPath} from 'node:url';
const [cliPath='ReverieCli-rs/target/release/reverie.exe']=process.argv.slice(2);
const binary=path.resolve(cliPath);
const repository=fileURLToPath(new URL('../../',import.meta.url));
const ui=path.join(repository,'ReverieCli-ui');
const require=createRequire(import.meta.url);
const temp=process.env.REVERIE_TEST_TEMP||os.tmpdir();
fs.mkdirSync(temp,{recursive:true});
const root=fs.mkdtempSync(path.join(temp,'rv-view-modes-'));
const project=path.join(root,'project'),application=path.join(root,'app'),runtime=path.join(root,'desktop');
for(const x of [project,path.join(application,'.reverie'),runtime,path.join(root,'cli','release')])fs.mkdirSync(x,{recursive:true});
fs.writeFileSync(path.join(project,'panel.html'),'<!doctype html><html><main><h1>Presentation fixture</h1><label>Temporary note<input id="note"></label></main></html>');
fs.copyFileSync(binary,path.join(root,'cli','release','reverie.exe'));
let requests=0;
const server=http.createServer(async(req,res)=>{
 const parts=[];for await(const c of req)parts.push(c);
 const model=JSON.parse(Buffer.concat(parts));
 requests++;
 const seen=model.messages.some(x=>x.role==='tool'&&x.name==='render_view');
 const m=seen?{role:'assistant',content:'Fixture panel ready'}:{role:'assistant',content:null,tool_calls:[{id:'render-modes',type:'function',function:{name:'render_view',arguments:JSON.stringify({artifact_path:'panel.html',title:'Mode fixture',summary:'Test fixture view'})}}]};
 res.writeHead(200,{'content-type':'application/json'});
 res.end(JSON.stringify({choices:[{message:m,finish_reason:seen?'stop':'tool_calls'}]}));
});
await new Promise(r=>server.listen(0,'127.0.0.1',r));
const base='http://127.0.0.1:'+server.address().port;
fs.writeFileSync(path.join(application,'.reverie','config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,
 api_max_retries:0,models:[{model:'view-fixture',provider:'openai-chat',base_url:base+'/v1',api_key:'fixture-only'}],
 active_model_source:'standard',active_model_index:0,security:{permission_mode:'normal',permission_level:'full_control'}}));
const env={...process.env,NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'};
const sdk=startBridge(binary,project,application,env);
try{
 await sdk.ready;await sdk.request('initialize');
 const a=await sdk.request('createSession',{name:'View owner fixture'});
 const b=await sdk.request('createSession',{name:'Other session fixture'});
 const p=await sdk.request('runPrompt',{sessionId:a.session.id,prompt:'Open fixture view',noIndex:true});
 assert.equal(p.result?.success,true,p.error||p.result?.error);
 await sdk.request('getSession',{sessionId:a.session.id});
 await sdk.request('shutdown');await sdk.closed;
 assert.equal(requests,2,'seed has unexpected provider requests');
 fs.writeFileSync(path.join(runtime,'desktop-settings.json'),JSON.stringify({projectRoot:project,coreAppRoot:application,ui:{language:'en-US',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
 const results={};
 const electronProbe=fileURLToPath(new URL('./rust-riu-presentation-electron-probe.cjs',import.meta.url));
 for(const phase of ['exercise','restart']){
   const settings=path.join(root,phase+'-probe.json'),report=path.join(root,phase+'-report.json');
   fs.writeFileSync(settings,JSON.stringify({ui,runtime,project,report,phase,owner:a.session.id,other:b.session.id}));
   delete env.ELECTRON_RUN_AS_NODE;
   const child=spawn(require(path.join(ui,'node_modules','electron')),[electronProbe,settings],{cwd:ui,env:{...env,CARGO_TARGET_DIR:path.join(root,'cli')},windowsHide:true,stdio:['ignore','pipe','pipe']});
   let log='';child.stderr.on('data',b=>log=(log+b).slice(-10000));child.stdout.on('data',b=>log=(log+b).slice(-10000));
   const timer=setTimeout(()=>child.kill(),50000);
   try{const [code]=await once(child,'close');assert.equal(code,0,phase+' '+root+'\n'+log);}finally{clearTimeout(timer);}
   results[phase]=JSON.parse(fs.readFileSync(report,'utf8'));
   assert(results[phase].passed);
 }
 assert.equal(requests,2,'view switches or restart triggered an extra provider request');
 const report=path.join(root,'report.json');
 fs.writeFileSync(report,JSON.stringify({requests,results},null,2));
 console.log(JSON.stringify({report,requests,results}));
}finally{
 if(sdk.child.exitCode===null){sdk.child.stdin.end();await sdk.closed.catch(()=>{});}
 server.closeAllConnections();await new Promise(r=>server.close(r));
}
