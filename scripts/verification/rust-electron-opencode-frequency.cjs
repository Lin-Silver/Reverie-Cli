const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const options=JSON.parse(fs.readFileSync(process.argv[2]));
const {executable,root,projectRoot,appRoot,runtimeRoot,current,kernelHash,phase}=options;
const uiRoot=path.resolve(__dirname,'../../ReverieCli-ui'),checks=[],errors=[];
const hash=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
app.setName('Reverie OpenCode acceptance');app.setPath('userData',path.join(runtimeRoot,'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT=runtimeRoot;
process.argv=[process.execPath,uiRoot,'--gui','--project',projectRoot];
require(path.join(uiRoot,'dist-electron/main.js'));
let win,timer;
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const evaluate=expression=>win.webContents.executeJavaScript(expression,true);
async function wait(expression,label){
  fs.writeFileSync(path.join(root,'electron-'+phase+'-last-phase.txt'),label);
  for(let n=0;n<650;n++){if(await evaluate(expression))return;await delay(40);}
  throw new Error(label+': '+await evaluate('document.body.innerText.slice(-2500)'));
}
async function click(expression){
  await wait(`!!(${expression}) && !(${expression}).disabled`,'Enabled target '+expression);
  assert(win.isVisible());await evaluate(`(${expression}).scrollIntoView({block:'center',inline:'nearest'})`);await delay(100);
  const b=await evaluate(`(()=>{const r=(${expression}).getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2),w:r.width,h:r.height,vw:innerWidth,vh:innerHeight}})()`);
  assert(b.w>0&&b.h>0&&b.x>=0&&b.x<b.vw&&b.y>=0&&b.y<b.vh);
  for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x:b.x,y:b.y,button:'left',clickCount:1});
}
function key(keyCode,modifiers=[]){for(const type of ['keyDown','keyUp'])win.webContents.sendInputEvent({type,keyCode,modifiers});}
async function input(expression,value){
  await click(expression);await wait(`document.activeElement===(${expression})`,'Native field focus');
  key('A',['control']);await win.webContents.insertText(value);
  await wait(`(${expression}).value===${JSON.stringify(value)}`,'Native input readback');
}
const button=(selector,text)=>`Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(b=>b.textContent.trim()===${JSON.stringify(text)})`;
const setting=name=>`Array.from(document.querySelectorAll('.setting-row')).find(row=>row.querySelector('strong')?.textContent===${JSON.stringify(name)})`;
const preset=`Array.from(document.querySelectorAll('.provider-config label')).find(row=>row.textContent.includes('客户端请求头预设'))?.querySelector('select')`;
const rpc=(action,payload={})=>evaluate(`window.reverie.request(${JSON.stringify(action)},${JSON.stringify({projectRoot,...payload})})`);
const usage=()=>rpc('getContextUsage',{sessionId:current});
async function capture(name){await delay(200);fs.writeFileSync(path.join(root,name+'.png'),(await win.webContents.capturePage()).toPNG());}
async function send(text){
  const before=await usage();
  await wait('!document.querySelector(".send-behavior")','Idle composer');
  await input('document.querySelector(".composer textarea")',text);key('Enter');
  await wait(`window.reverie.request('getSession',{sessionId:${JSON.stringify(current)}}).then(r=>r.session.messages.some(m=>m.role==='user'&&m.content===${JSON.stringify(text)}))`,'Persisted native prompt');
  await wait(`document.body.innerText.includes('VERIFIED_OK') && !document.querySelector('.send-behavior') && document.querySelector('.composer textarea').value===''`,'Completed actual HTTP generation');
  // Saved assistant count is read independently; the next phase asserts the expected cycle.
  await wait(`window.reverie.request('getContextUsage',{sessionId:${JSON.stringify(current)}}).then(r=>r.usage.compaction_policy.original_assistant_messages!==${before.usage.compaction_policy.original_assistant_messages})`,'Updated original assistant cycle');
}
(async()=>{try{
  timer=setTimeout(()=>app.exit(1),180000);await app.whenReady();
  for(let n=0;n<650;n++){win=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie');if(win?.isVisible())break;await delay(40);}
  assert(win?.isVisible());win.focus();win.webContents.focus();
  win.webContents.on('console-message',event=>{if(/TypeError|ReferenceError/.test(event.message||''))errors.push(event.message);});
  await wait('!!window.reverie && !!document.querySelector(".composer textarea")','Production renderer');
  const paths=await evaluate('window.reverie.paths()');assert.equal(hash(fs.readFileSync(paths.kernelPath)),kernelHash);
  await wait('document.querySelector(".conversation-header strong")?.textContent===\'OpenCode GUI frequency\'','Persisted conversation');
  if(phase==='restart'){
    const u=await usage();assert.equal(u.usage.compaction_policy.original_assistant_messages,1);assert.equal(u.usage.compaction_policy.threshold,2);
    await click('document.querySelector(".footer-settings")');
    await wait(`${setting('计次模式')}?.querySelector('[role=switch]')?.getAttribute('aria-checked')==='true'`,'Restarted setting switch');
    assert.equal(await evaluate(`(${setting('计次模式阈值')}).querySelector('input').value`),'2');
    await click(button('.settings-nav button','模型与提供商'));await click(button('.provider-tabs button','OpenCode'));
    await wait(`(${preset})?.value==='claude-code'`,'Restarted saved preset');
    await capture('electron-restarted-settings');checks.push('A second real Electron process restores the chosen preset, message-frequency settings and cycle');
  }else{
    await click('document.querySelector(".footer-settings")');
    await click(button('.settings-nav button','模型与提供商'));await click(button('.provider-tabs button','OpenCode'));
    await wait('document.querySelectorAll(".settings-model-card").length===5','Live API cards after entering management');
    assert.equal(await evaluate(`(${preset}).value`),'opencode');
    await wait('Array.from(document.querySelectorAll(".settings-model-card .model-card-main")).filter(b=>b.disabled).length===2','Initial catalog refresh settled with original two unavailable models');
    assert.equal(await evaluate('Array.from(document.querySelectorAll(".settings-model-card .model-card-main")).filter(b=>b.disabled).length'),2);
    for(const [index,name]of ['reverie','opencode','codex','claude-code'].entries()){
      await click(preset);key('Home');for(let n=0;n<index;n++)key('Down');key('Enter');
      await wait(`(${preset}).value===${JSON.stringify(name)}`,'Native preset select '+name);
      await click('document.querySelector(".provider-config .section-heading button")');
      await wait(`window.reverie.request('getModelSources').then(r=>r.models.sources.find(s=>s.id==='opencode').config.values.client_preset===${JSON.stringify(name)} && r.models.sources.find(s=>s.id==='opencode').catalog_live)`,'Saved preset and refreshed API '+name);
    }
    await click(button('.provider-content > .section-heading button','刷新目录'));
    await wait('Array.from(document.querySelectorAll(".settings-model-card .model-card-main")).filter(b=>!b.disabled).length===3','Manual refresh');
    await capture('electron-opencode-presets');
    await click(`Array.from(document.querySelectorAll('.settings-model-card .model-card-main')).find(b=>b.innerText.includes('fresh-chat'))`);
    await wait(`window.reverie.request('getConversationConfig',{sessionId:${JSON.stringify(current)}}).then(r=>r.configuration.model_ref.model==='fresh-chat')`,'Actual selected live model');
    await click(button('.settings-nav button','通用'));
    await click(`(${setting('计次模式')}).querySelector('[role=switch]')`);
    await input(`(${setting('计次模式阈值')}).querySelector('input')`,'2');
    await wait(`window.reverie.request('getConversationConfig',{sessionId:${JSON.stringify(current)}}).then(r=>r.configuration.settings.compaction_message_mode===true && r.configuration.settings.compaction_message_threshold===2)`,'Persisted current conversation policy');
    await capture('electron-message-frequency-settings');
    await click('document.querySelector(".footer-settings")');
    await send('GUI cycle N minus one');assert.equal((await usage()).usage.compaction_policy.original_assistant_messages,1);
    await send('GUI cycle N');assert.equal((await usage()).usage.compaction_policy.original_assistant_messages,2);
    await send('GUI next request compresses once');assert.equal((await usage()).usage.compaction_policy.original_assistant_messages,1);
    await click('document.querySelector(".context-ring-button")');
    await wait('document.querySelector(".context-ring-popover")?.textContent.includes("计次模式")','Visible live policy');
    await capture('electron-frequency-result');
    checks.push('Native Electron controls save all four presets and refresh the real API; unknown models remain visible and disabled');
    checks.push('Native settings and prompts exercise N−1, N, safe-boundary compression and the live policy display');
  }
  assert.deepEqual(errors,[]);assert.equal(hash(fs.readFileSync(executable)),kernelHash);
  fs.writeFileSync(path.join(root,'electron-'+phase+'-report.json'),JSON.stringify({passed:true,checks,errors,kernelHash,build:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json')))},null,2));
  clearTimeout(timer);app.quit();
}catch(error){clearTimeout(timer);fs.writeFileSync(path.join(root,'electron-'+phase+'-failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));
  if(win&&!win.isDestroyed()){await capture('electron-'+phase+'-failure');fs.writeFileSync(path.join(root,'electron-'+phase+'-dom.txt'),await evaluate('document.body.innerText'));}
  console.error(error);app.exit(1);
}})();
