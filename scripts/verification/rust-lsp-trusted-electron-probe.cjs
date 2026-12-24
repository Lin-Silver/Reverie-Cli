const {app,BrowserWindow,ipcMain}=require('electron');
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{createHash}=require('node:crypto'),{DatabaseSync}=require('node:sqlite');
const options=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),checks=[],traffic=[],errors=[];
app.setName('Reverie LSP trusted-option verification');app.setPath('userData',path.join(options.runtimeRoot,'user-data'));
app.commandLine.appendSwitch('disable-renderer-backgrounding');app.commandLine.appendSwitch('disable-background-timer-throttling');
process.env.REVERIE_DESKTOP_RUNTIME_ROOT=options.runtimeRoot;process.argv=[process.execPath,options.uiRoot,'--gui','--project',options.projectRoot];
const handle=ipcMain.handle.bind(ipcMain);ipcMain.handle=(channel,handler)=>handle(channel,channel==='core:request'?async(event,action,payload)=>{const entry={action,payload};traffic.push(entry);try{const result=await handler(event,action,payload);entry.result=result;return result;}catch(error){entry.error=String(error);throw error;}}:handler);
const {CoreBridge}=require(path.join(options.uiRoot,'dist-electron/core-bridge.js')),nativeTraffic=[],nativeRequest=CoreBridge.prototype.request;
CoreBridge.prototype.request=async function(action,payload,...rest){const record={action,payload,started:new Date().toISOString()};nativeTraffic.push(record);fs.writeFileSync(path.join(options.root,'native-requests.json'),JSON.stringify(nativeTraffic,null,2));try{const result=await nativeRequest.call(this,action,payload,...rest);record.result=result;return result;}catch(error){record.error=String(error);throw error;}finally{record.ended=new Date().toISOString();fs.writeFileSync(path.join(options.root,'native-requests.json'),JSON.stringify(nativeTraffic,null,2));}};
require(path.join(options.uiRoot,'dist-electron/main.js'));
let win,paths;const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
async function evaluate(code){let timer;try{return await Promise.race([win.webContents.executeJavaScript(code,true),new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('Renderer deadline: '+code)),15000);})]);}catch(error){throw Error(`Renderer evaluation failed: ${code}`,{cause:error});}finally{clearTimeout(timer);}}
const save=(name,value)=>fs.writeFileSync(path.join(options.root,name),JSON.stringify(value,null,2));
const button=(selector,text)=>`Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(n=>n.textContent.trim()===${JSON.stringify(text)})`;
async function wait(code,label){save('probe-progress.json',{label,code,time:new Date().toISOString()});for(let i=0;i<400;i++){if(await evaluate(code))return;await pause(50);}throw Error(label+': '+await evaluate('document.body.innerText.slice(-2000)'));}
async function settle(){await evaluate('document.fonts.ready.then(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))))');await pause(180);}
async function click(code){await wait(`!!(${code})&&!(${code}).disabled`,'Enabled target');await evaluate(`(${code}).scrollIntoView({block:'center',inline:'nearest'})`);await settle();const point=await evaluate(`(()=>{const n=${code},r=n.getBoundingClientRect(),x=r.x+r.width/2,y=r.y+r.height/2,h=document.elementFromPoint(x,y);return{x:Math.round(x),y:Math.round(y),hit:!!h&&(h===n||n.contains(h)),target:n.outerHTML.slice(0,200),actual:h?.outerHTML.slice(0,200)};})()`);assert(point.hit,code+': '+JSON.stringify(point));for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x:point.x,y:point.y,button:'left',clickCount:1});await settle();}
async function capture(name){await settle();fs.writeFileSync(path.join(options.root,`${options.phase}-${name}.png`),(await win.webContents.capturePage()).toPNG());}
async function expandSidebar(){if(await evaluate("document.querySelector('.app-shell')?.classList.contains('sidebar-collapsed')"))await click("Array.from(document.querySelectorAll('.topbar button')).find(n=>n.getAttribute('aria-label')?.startsWith('展开左侧栏'))");}
async function page(text){let target=button('.main-nav button',text);if(!await evaluate(`!!(${target})`)){await click('document.querySelector(".page-navigation-more>button")');target=button('.page-navigation-menu button',text);}await click(target);}
const request=(action,payload={})=>evaluate(`window.reverie.request(${JSON.stringify(action)},${JSON.stringify({projectRoot:options.projectRoot,...payload})})`);
app.whenReady().then(async()=>{
 try{
  for(let i=0;i<400;i++){win=BrowserWindow.getAllWindows().find(item=>item.getTitle()==='Reverie');if(win)break;await pause(25);}assert(win);win.webContents.on('console-message',(_event,level,message)=>{if(level>=3)errors.push(message);});
  win.webContents.setBackgroundThrottling(false);
  await wait('!!window.reverie&&!!document.querySelector(".composer textarea")','Renderer startup');paths=await evaluate('window.reverie.paths()');assert.equal(createHash('sha256').update(fs.readFileSync(paths.kernelPath)).digest('hex'),options.kernel_sha256);
  const state=(await request('getState')).state;let sessionId=state.sessions.current_session_id;
  await page('上下文引擎');
  const row=`document.querySelector(${JSON.stringify('article[aria-label="manual:fixture"]')})`,rowButton=text=>`Array.from((${row})?.querySelectorAll('button')||[]).find(n=>n.textContent.trim()===${JSON.stringify(text)})`;
  await wait(`!!(${row})`,'Actual native LSP status');
  const reviews=()=>traffic.filter(item=>item.action==='getLspStatus').at(-1).result.servers.find(item=>item.server_id==='manual:fixture');
  if(options.phase==='restart'){
   assert(await evaluate(`${row}.textContent.includes('未信任')`));assert.equal(reviews().trusted,false);assert.equal(reviews().enabled,false);
   const records=await fetch(options.base+'/requests').then(response=>response.json());assert.equal(records.length,11,'Restart must not replay model work');checks.push('Cold Electron restart preserves revocation and does not replay completed or stopped confirmations.');await capture('restart');
  }else{
   await click(`${row}.querySelector('summary')`);assert(!await evaluate('document.body.innerText').then(text=>text.includes(options.secret)));
   const initial=reviews();assert.equal(initial.trusted,false);assert.equal(initial.enabled,false);checks.push('Real native LSP review exposes command, argv, cwd, environment names and fixed identity with synthetic secrets redacted.');
   await click(rowButton('审阅并信任'));await wait('!!document.querySelector(".lsp-review")','Trust dialog');assert(await evaluate('document.querySelector(".lsp-review button[type=submit]").disabled'));
   await click(button('.lsp-review button','取消'));assert(!traffic.some(item=>item.action==='setLspTrust'));
   await click(rowButton('审阅并信任'));await click('document.querySelector(".lsp-review input[type=checkbox]")');await capture('trust-review');
   const geometry=await evaluate('(()=>{const r=document.querySelector(".lsp-review").getBoundingClientRect();return{top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:innerWidth,height:innerHeight};})()');assert(geometry.top>=0&&geometry.bottom<=geometry.height&&geometry.left>=0&&geometry.right<=geometry.width);
   const originalSize=win.getContentSize();win.setContentSize(1080,700);
   for(const [variant,theme] of [['classic','dark'],['classic','light'],['liquid-glass','dark'],['liquid-glass','light']]){
    await click(button('.lsp-review button','取消'));await expandSidebar();await click('document.querySelector(".footer-settings")');await click(button('.settings-nav button','外观'));
    await click(`Array.from(document.querySelectorAll('.ui-variant-option')).find(n=>n.querySelector('strong')?.textContent===${JSON.stringify(variant==='classic'?'经典界面':'Liquid Glass')})`);
    await click(`Array.from(document.querySelectorAll('.theme-card')).find(n=>n.querySelector('strong')?.textContent===${JSON.stringify(theme==='dark'?'深色':'浅色')})`);await click(button('.segmented-control button','大字体'));
    await wait(`document.documentElement.dataset.ui===${JSON.stringify(variant)}&&document.documentElement.dataset.theme===${JSON.stringify(theme)}&&document.documentElement.dataset.fontSize==='large'`,'Actual appearance controls applied');
    await page('上下文引擎');await wait(`!!(${rowButton('审阅并信任')})`,'Review available');await click(rowButton('审阅并信任'));await click('document.querySelector(".lsp-review input[type=checkbox]")');await settle();
    const bounds=await evaluate('(()=>{const n=document.querySelector(".lsp-review"),r=n.getBoundingClientRect();return{top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:innerWidth,height:innerHeight,overflow:n.scrollWidth>n.clientWidth+1};})()');assert(bounds.top>=0&&bounds.bottom<=bounds.height&&bounds.left>=0&&bounds.right<=bounds.width&&!bounds.overflow,JSON.stringify(bounds));await capture(`review-min-large-${variant}-${theme}`);
   }
   checks.push('LSP review stays inside the actual 1080x700 content window with large fonts in both visual variants and light/dark themes.');
   await click(button('.lsp-review button','确认信任'));await wait(`${row}.textContent.includes('已信任，未启用')`,'Trust alone');assert(!traffic.some(item=>item.action==='setLspEnabled'));
   await click(rowButton('在项目中启用'));await wait(`!!(${rowButton('停用')})`,'Enable separately');checks.push('Cancel grants nothing; explicit fixed-identity trust and project enable are separate native CAS writes.');
   fs.appendFileSync(options.script,'// actual identity invalidation\n');await click(button('.lsp-manager button','刷新语言服务'));await wait(`${row}.textContent.includes('身份已变更，授权失效')`,'Changed script invalidates trust');await capture('invalidated');checks.push('Changed argument-file bytes invalidate trust in the actual native status shown by the GUI.');
   await click(rowButton('审阅并信任'));await click('document.querySelector(".lsp-review input[type=checkbox]")');await click(button('.lsp-review button','确认信任'));await wait(`!!(${rowButton('在项目中启用')})`,'Reapproved identity');await click(rowButton('在项目中启用'));await wait(`!!(${rowButton('停用')})`,'Reenabled');await click(rowButton('撤销信任'));await wait(`${row}.textContent.includes('未信任')`,'Revoked');checks.push('Explicit reapproval uses the new identity; revocation disables the service and is read back from native storage.');
   await page('对话');await evaluate('window.__trustedEvents=[];window.reverie.onEvent(message=>window.__trustedEvents.push(message.event));true');
   for(const mode of ['custom','selected','cancel','stop']){
    await wait('!document.querySelector(".send-behavior")&&!document.querySelector(".user-question-panel")','Prior run complete');await evaluate('document.querySelector(".composer textarea").focus()');await win.webContents.insertText('GUI_TRUST_'+mode);win.webContents.sendInputEvent({type:'keyDown',keyCode:'Enter'});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Enter'});
    await wait('!!document.querySelector(".user-question-panel")','Trusted native question');const question=await evaluate('window.__trustedEvents.findLast(event=>event?.type==="user.question")');assert.deepEqual(question.option_ids,['apply_proposal','decline']);
    if(!sessionId)sessionId=traffic.filter(item=>item.action==='runPrompt').at(-1).payload.sessionId;
    assert.equal(question.session_id,sessionId);assert.equal(question.run_id,traffic.filter(item=>item.action==='runPrompt').at(-1).payload.runId);assert.equal(question.project_root,options.projectRoot);assert(await evaluate('document.querySelector(".user-question-panel button[type=submit]").disabled'));
    if(mode==='selected'){assert(await evaluate("document.querySelector('.user-question-details')?.open===true"));assert(await evaluate("(()=>{const n=document.querySelector('.user-question-panel');return n.scrollWidth<=n.clientWidth+1;})()"));}
    await capture('question-'+mode);
    if(mode==='stop'){await click('document.querySelector(".composer-action[data-action=pause]")');await wait('!document.querySelector(".user-question-panel")&&!document.querySelector(".send-behavior")','Stop completion');const stop=traffic.findLast(item=>item.action==='stopPrompt');assert.equal(stop?.payload.runId,question.run_id);assert.equal(stop.payload.sessionId,sessionId);assert(!stop.error,stop.error);}
    else{
     if(mode==='custom'){await click('document.querySelector(".user-question-options label:last-child")');await evaluate('document.querySelector(".user-question-panel textarea").focus()');await win.webContents.insertText(question.options[0]);}
     else if(mode==='selected')await click('document.querySelector(".user-question-options label:first-child")');
     await click(button('.user-question-panel button',mode==='cancel'?'取消询问':'提交回答'));
     await wait(`!document.querySelector('.user-question-panel')&&!document.querySelector('.send-behavior')&&document.body.innerText.includes(${JSON.stringify('GUI_TRUST_DONE_'+mode)})`,'Trusted outcome');
     const sent=traffic.filter(item=>item.action==='resolveUserInput'&&item.payload.questionId===question.question_id).at(-1);assert(sent);
     if(mode==='selected'){assert.equal(sent.payload.selectedOptionId,'apply_proposal');assert.equal(sent.payload.answer,question.options[0]);}else assert(!('selectedOptionId' in sent.payload));
    }
    checks.push(`Trusted ${mode}: actual GUI dispatch preserves option identity, ownership and the real native result.`);
    if(mode==='stop')win.setContentSize(...originalSize);
   }
   const data=state.workspace.project_data_dir,db=new DatabaseSync(path.toNamespacedPath(path.join(data,'memory/rust-3.0.sqlite3')),{readOnly:true});
   try{const proposals=db.prepare('SELECT payload FROM memory_proposals').all().map(row=>JSON.parse(row.payload));assert.equal(proposals.filter(item=>item.status==='applied').length,1);const memories=db.prepare('SELECT payload FROM memories').all().map(row=>JSON.parse(row.payload));assert.equal(memories.filter(item=>item.provenance==='user_confirmed_feedback').length,1);save('memory-readback.json',{proposals,memories});}finally{db.close();}
   checks.push('Actual SQLite readback contains exactly one applied proposal and one confirmed memory after selected/custom/cancel/Stop cases.');
   await capture('finished');
  }
  assert.deepEqual(errors,[]);save(`${options.phase}.json`,{passed:true,checks,kernel_sha256:options.kernel_sha256,paths});
 }catch(error){save(`${options.phase}-failed.json`,{error:String(error.stack||error),checks,paths,errors});if(win&&!win.isDestroyed()){await capture('failed').catch(()=>{});fs.writeFileSync(path.join(options.root,`${options.phase}-dom.txt`),await evaluate('document.body.innerText').catch(()=>''));}console.error(error);process.exitCode=1;}
 finally{save(`${options.phase}-traffic.json`,traffic);if(win&&!win.isDestroyed())save(`${options.phase}-events.json`,await evaluate('window.__trustedEvents||[]').catch(()=>[]));app.quit();}
});
