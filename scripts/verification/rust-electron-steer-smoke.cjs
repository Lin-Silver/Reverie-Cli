const assert=require('node:assert/strict');
const fs=require('node:fs'), path=require('node:path'), os=require('node:os'), http=require('node:http');
const {spawn}=require('node:child_process'), {once}=require('node:events');
const basePrompt='begin ordinary desktop steering';
const guide='desktop guidance only once';
const newer='new draft typed while acknowledgment was pending';
const pausePrompt='begin desktop pause race';
const pauseGuide='recover already acknowledged guidance';
const delay=ms=>new Promise(r=>setTimeout(r,ms));
const frame=(r,text,finish=null)=>r.write('data: '+JSON.stringify({choices:[{index:0,delta:{content:text},finish_reason:finish}]})+'\n\n');
async function renderer(){
 const {app,BrowserWindow,ipcMain}=require('electron');
 const o=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
 const actions=[];
 const register=ipcMain.handle.bind(ipcMain);
 let release,releasePaused;
 let stored=false,pauseStored=false;
 const held=new Promise(resolve=>release=resolve);
 const heldForPause=new Promise(resolve=>releasePaused=resolve);
 ipcMain.handle=(ch,fn)=>register(ch,ch==='core:request'?async(e,a,p)=>{
   if(['steerPrompt','stopPrompt','resumePrompt'].includes(a))actions.push(a);
   const response=await fn(e,a,p);
   if(a==='steerPrompt'&&p.prompt===guide){stored=true;await held;}
   if(a==='steerPrompt'&&p.prompt===pauseGuide){pauseStored=true;await heldForPause;}
   return response;
 }:fn);
 app.setName('Reverie steering verification');
 app.setPath('userData',path.join(o.runtime,'user-data'));
 BrowserWindow.prototype.show=function(){};
 process.env.REVERIE_DESKTOP_RUNTIME_ROOT=o.runtime;
 process.argv=[process.execPath,o.ui,'--gui','--project',o.project];
 require(path.join(o.ui,'dist-electron','main.js'));
 await app.whenReady();
 try{
   let w;
   for(let i=0;!w&&i<220;i++){w=BrowserWindow.getAllWindows().find(x=>x.getTitle()==='Reverie');if(!w)await delay(50);}
   assert(w,'actual desktop window unavailable');
   const js=x=>w.webContents.executeJavaScript(x,true);
   async function until(f,label){
     for(let i=0;i<200;i++){if(await f())return;await delay(40);}
     throw Error(label+': '+await js("document.body.innerText.slice(-1200)"));
   }
   const q=s=>'document.querySelector('+JSON.stringify(s)+')';
   const box=q('.composer textarea'), action=x=>q('.composer-action[data-action="'+x+'"]');
   const status=()=>fetch(o.base+'/status').then(r=>r.json());
   const wait=(expr,label)=>until(()=>js(expr),label);
   const text=async value=>{await js(box+'.focus();'+box+'.select()');await w.webContents.insertText(value);await wait(box+'.value==='+JSON.stringify(value),'input did not update');};
   const send=()=>js(box+".dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true,cancelable:true}))");
   const choose=()=>js("document.querySelector('.send-behavior button[role=radio]:last-child').click()");
   const begin=async value=>{await text(value);await wait(action('send')+'?.disabled===false','send unavailable');await js(action('send')+'.click()');await wait("!!"+action('pause'),'running state unavailable');};
   await wait('!!'+box,'compose box unavailable');
   await begin(basePrompt);
   await wait("document.body.innerText.includes('FLOW_FIRST_OPEN')",'first loopback stream not visible');
   await choose();
   await text(guide);
   await send();
   await until(()=>stored,'initial guide did not reach persistent receipt');
   await send();await delay(190);
   const attempts=actions.filter(a=>a==='steerPrompt').length;
   await text(newer);
   release();
   await delay(220);
   assert.equal((await status()).requests,1,'guidance created a premature request');
   const draft=await js(box+'.value');
   await fetch(o.base+'/finish');
   await wait("document.body.innerText.includes('FLOW_SECOND_DONE') && !!"+action('send'),'guide follow-up did not finish');
   assert.equal(attempts,1,'Repeated Enter before acknowledgment duplicated the guidance request');
   assert.equal(draft,newer,'Delayed acknowledgment erased newer edits');
   assert.equal(await js(box+'.value'),newer,'Finalizing a steered turn erased the draft');

   await begin(pausePrompt);
   await wait("document.body.innerText.includes('PAUSE_GUIDE_OPEN')",'pause fixture stream was not visible');
   await choose();
   await text(pauseGuide);
   await send();
   await until(()=>pauseStored,'pause guide was not durably recorded while its receipt was held');
   await js(action('pause')+'.click()');
   await wait("!!"+action('resume'),'Pause did not finish while steering acknowledgment was pending');
   releasePaused();
   await wait(box+".value===''",'late receipt did not retire the submitted draft');
   await wait("!!"+action('resume')+" && !!document.querySelector('.unsent-steering')",'interrupted guide was not recoverable');
   assert.equal(await js("document.querySelector('.unsent-steering pre').textContent"),pauseGuide);
   assert.equal((await status()).requests,3,'Pause started an automatic request');
   await js(action('resume')+'.click()');
   await wait("document.body.innerText.includes('PAUSE_RESUMED_DONE') && !!"+action('send'),'manual resume did not complete');
   assert.equal(await js("document.querySelector('.unsent-steering pre').textContent"),pauseGuide);
   assert.deepEqual(actions,['steerPrompt','steerPrompt','stopPrompt','resumePrompt']);
   fs.writeFileSync(o.report,JSON.stringify({passed:true,attempts,draft,requests:(await status()).requests,pausedGuidanceRetained:true,pauseFinishedBeforeReceipt:true},null,2));
 }finally{app.quit();}
}
async function runner(){
 const ui=process.env.RV_UI||path.resolve(__dirname,'../../ReverieCli-ui');
 const tmp=process.env.REVERIE_TEST_TEMP||os.tmpdir();
 fs.mkdirSync(tmp,{recursive:true});
 const root=fs.mkdtempSync(path.join(tmp,'rv-steer-electron-'));
 const project=path.join(root,'project'), app=path.join(root,'app'), runtime=path.join(root,'desktop');
 for(const d of [project,path.join(app,'.reverie'),runtime])fs.mkdirSync(d,{recursive:true});
 let requests=0,open,error,duplicateAtProvider=false;
 const server=http.createServer(async(req,res)=>{
   try{
     if(req.url==='/status'){res.end(JSON.stringify({requests}));return;}
     if(req.url==='/finish'){
       assert(open&&!open.writableEnded);frame(open,' FLOW_FIRST_DONE','stop');open.end('data: [DONE]\n\n');res.end('ok');return;
     }
     const data=[];for await(const c of req)data.push(c);
     const users=JSON.parse(Buffer.concat(data)).messages.filter(m=>m.role==='user');
     const count=s=>users.filter(m=>JSON.stringify(m.content).includes(s)).length;
     requests++;
     res.writeHead(200,{'content-type':'text/event-stream'});
     if(requests===1){assert.equal(count(basePrompt),1);frame(res,'FLOW_FIRST_OPEN');open=res;return;}
     if(requests===2){duplicateAtProvider=count(guide)!==1;frame(res,'FLOW_SECOND_DONE','stop');}
     else if(requests===3){assert.equal(count(pausePrompt),1);frame(res,'PAUSE_GUIDE_OPEN');return;}
     else if(requests===4){assert.equal(count(pausePrompt),1);assert.equal(count(pauseGuide),0,'Unsent paused guide was replayed');frame(res,'PAUSE_RESUMED_DONE','stop');}
     else throw Error('unexpected provider request '+requests);
     res.end('data: [DONE]\n\n');
   }catch(e){error=e;res.destroy();}
 });
 await new Promise(r=>server.listen(0,'127.0.0.1',r));
 const base='http://127.0.0.1:'+server.address().port;
 fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({
   models:[{model:'desktop-steering-fixture',provider:'openai-chat',profile_id:'steer-fixture',base_url:base+'/v1',api_key_env:'RV_STEERING_FIXTURE'}],
   active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:true,mode:'reverie',api_max_retries:0,api_timeout:20,
   security:{permission_level:'read_only',permission_mode:'default'}
 }));
 fs.writeFileSync(path.join(runtime,'desktop-settings.json'),JSON.stringify({projectRoot:project,coreAppRoot:app,ui:{language:'en-US',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
 const settings=path.join(root,'probe.json'),report=path.join(root,'report.json');
 fs.writeFileSync(settings,JSON.stringify({ui,project,runtime,base,report}));
 let child,timer,log='';
 try{
   const electron=require(path.join(ui,'node_modules','electron'));
   const env={...process.env,NO_PROXY:'127.0.0.1,localhost',RV_STEERING_FIXTURE:'fixture-only'};
   delete env.ELECTRON_RUN_AS_NODE;
   child=spawn(electron,[__filename,settings],{cwd:ui,env,windowsHide:true,stdio:['ignore','pipe','pipe']});
   child.stderr.on('data',x=>log=(log+x).slice(-12000));child.stdout.on('data',x=>log=(log+x).slice(-12000));
   timer=setTimeout(()=>child.kill(),65000);
   const [code,signal]=await once(child,'close');
   if(error)throw error;
   assert.equal(code,0,'Electron '+signal+' ('+root+') '+log);
   assert(!duplicateAtProvider,'Guidance not submitted exactly once to loopback');
   console.log(JSON.stringify({result:JSON.parse(fs.readFileSync(report,'utf8')),report}));
 }finally{clearTimeout(timer);server.closeAllConnections();await new Promise(r=>server.close(r));}
}
if(process.versions.electron){renderer().catch(e=>{console.error(e);require('electron').app.exit(1);});}
else runner().catch(e=>{console.error(e);process.exitCode=1;});
