const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const {app,BrowserWindow,ipcMain}=require('electron');
const o=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
const trace=[];
const register=ipcMain.handle.bind(ipcMain);
ipcMain.handle=(c,f)=>register(c,c==='core:request'?async(e,a,p)=>{
 const result=await f(e,a,p);
 if(['getView','releaseView'].includes(a))trace.push({a,p,result});
 return result;
}:f);
app.setName('Reverie view modes verification');app.setPath('userData',path.join(o.runtime,'user-data'));
BrowserWindow.prototype.show=function(){};
process.env.REVERIE_DESKTOP_RUNTIME_ROOT=o.runtime;
process.argv=[process.execPath,o.ui,'--gui','--project',o.project];
require(path.join(o.ui,'dist-electron','main.js'));
const delay=()=>new Promise(r=>setTimeout(r,45));
(async()=>{
 await app.whenReady();
 let win;
 for(let i=0;i<230&&!win;i++){win=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie');if(!win)await delay();}
 assert(win);
 const js=x=>win.webContents.executeJavaScript(x,true);
 async function wait(f,label){for(let i=0;i<210;i++){if(typeof f==='string'?await js(f):await f())return;await delay();}throw Error(label+': '+await js('document.body.innerText.slice(-1300)'));}
 const q=x=>'document.querySelector('+JSON.stringify(x)+')';
 const frame=()=>win.webContents.mainFrame.frames.find(f=>f.url.startsWith('reverie-view:'));
 const row=name=>"Array.from(document.querySelectorAll('.session-item')).find(n=>n.innerText.includes("+JSON.stringify(name)+"))";
 const opened=()=>wait(()=>!!frame(),'fixture frame did not open');
 const collapse=q('.interactive-view-actions button[aria-expanded]');
 await opened();
 if(o.phase==='restart'){
   await wait("!!"+q('.view-pip-slot .interactive-view[data-display-mode=pip] iframe'),'PiP preference not restored after full process restart');
   assert.equal(await frame().executeJavaScript("document.getElementById('note').value"),'','ephemeral document input must not be stored as a presentation preference');
   assert(trace.filter(r=>r.a==='getView').every(r=>r.p.sessionId===o.owner));
   fs.writeFileSync(o.report,JSON.stringify({passed:true,restoredMode:'pip',ephemeralStateNotPersisted:true,reads:trace.filter(r=>r.a==='getView').length},null,2));
   app.quit();return;
 }
 await wait("!!"+q('.interactive-view[data-display-mode=inline] iframe'),'inline missing');
 const original=trace.find(r=>r.a==='getView'&&r.p.sessionId===o.owner)?.result?.view?.interactionId;
 assert(original,'view lease not received');
 assert.equal(await frame().executeJavaScript("document.querySelector('h1').textContent"),'Presentation fixture');
 await frame().executeJavaScript("document.getElementById('note').value='state survives presentation changes'");
 const modes=[];
 for(const [mode,parent] of [['fullscreen','.workbench-view-slot'],['pip','.view-pip-slot'],['inline','.interactive-view-anchor']]){
   await js(q('button[data-view-mode='+mode+']')+'.click()');
   await wait("!!"+q(parent+' .interactive-view[data-display-mode='+mode+'] iframe'),'mount did not move to '+mode);
   assert.equal(await frame().executeJavaScript("document.getElementById('note').value"),'state survives presentation changes');
   assert.equal(trace.filter(r=>r.a==='getView').length,1,'same view re-resolved during presentation change');
   modes.push(mode);
 }
 const peek=await js("window.reverie.request('getSession',"+JSON.stringify({projectRoot:o.project,sessionId:o.other,select:false})+")");
 assert.equal(peek.session.id,o.other,'Background transcript did not read the requested session');
 const bound=trace.find(r=>r.a==='getView'&&r.result?.view?.interactionId===original).result.view;
 const state=await js("window.reverie.request('setViewState',"+JSON.stringify({
   projectRoot:o.project,sessionId:o.owner,viewId:bound.viewId,revision:bound.revision,
   interactionId:original,baseRevision:0,state:{sampleSelection:'ordinary fixture'}
 })+")");
 assert.equal(state.revision,1,'Read-only transcript lookup invalidated the selected view');
 await js(q('button[data-view-mode=fullscreen]')+'.click()');
 await wait("!!"+q('.workbench-view-slot iframe'),'full view unavailable before panel close');
 await js(q('.workbench-header > button.icon-button')+'.click()');
 await wait("!!"+q('.interactive-view-anchor .interactive-view[data-display-mode=inline] iframe'),'closing the workbench did not return view inline');
 assert.equal(await frame().executeJavaScript("document.getElementById('note').value"),'state survives presentation changes');
 await js(collapse+'.click()');
 await wait("!"+q('.interactive-view-frame'),'expanded frame remained after collapse');
 await wait(()=>trace.some(r=>r.a==='releaseView'&&r.p.interactionId===original),'collapse did not release the lease');
 await js(collapse+'.click()');await opened();
 const reopened=trace.filter(r=>r.a==='getView').at(-1)?.result?.view?.interactionId;
 assert(reopened&&reopened!==original,'reopening reused a released lease');
 await js(q('button[data-view-mode=pip]')+'.click()');
 await wait('!!'+q('.view-pip-slot iframe'),'PiP missing before switch');
 await js(row('Other session fixture')+'.click()');
 await wait('!'+q('.interactive-view-frame'),'other session shows owner view');
 await wait(()=>trace.some(r=>r.a==='releaseView'&&r.p.interactionId===reopened),'session switch did not release the previous lease');
 await js(row('View owner fixture')+'.click()');await opened();
 assert(trace.filter(r=>r.a==='getView').every(r=>r.p.sessionId===o.owner));
 const third=trace.filter(r=>r.a==='getView').at(-1)?.result?.view?.interactionId;
 assert(third&&third!==reopened,'returning reused the previous lease');
 await js(q('button[data-view-mode=pip]')+'.click()');
 await wait("!!"+q('.view-pip-slot iframe'),'PiP not mounted before shutdown');
 await wait(()=>{
   const preferences=JSON.parse(fs.readFileSync(path.join(o.runtime,'desktop-settings.json'),'utf8')).ui.viewPresentations;
   return Object.values(preferences||{}).some(item=>item.mode==='pip');
 },'PiP preference did not persist in the desktop host');
 fs.writeFileSync(o.report,JSON.stringify({passed:true,modes,retainedDocument:true,closedWorkbenchInline:true,backgroundReadKeptView:true,leaseReleases:trace.filter(r=>r.a==='releaseView').length,independentSession:true},null,2));app.quit();
})().catch(e=>{console.error(e);app.exit(1);});
