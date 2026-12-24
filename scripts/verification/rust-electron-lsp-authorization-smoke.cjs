// Actual Electron renderer and native IPC; a local synthetic project and no model requests.
const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const [ui,kernel,out,nodeExe]=process.argv.slice(2).map(x=>path.resolve(x));
fs.mkdirSync(out,{recursive:true});const root=fs.mkdtempSync(path.join(out,'case-')),project=path.join(root,'project'),appRoot=path.join(root,'app'),desk=path.join(root,'desktop');
for(const dir of [path.join(project,'.reverie'),path.join(appRoot,'.reverie'),desk])fs.mkdirSync(dir,{recursive:true});
const fixture=path.join(project,'synthetic-lsp.mjs'),privateMarker='LOCAL_LSP_TEST_MARKER';fs.writeFileSync(fixture,'process.stdin.resume();\n');
fs.writeFileSync(path.join(project,'.reverie','lsp.json'),JSON.stringify({fixture:{command:nodeExe,args:[fixture,'--token',privateMarker],cwd:project,env:{LSP_TOKEN:privateMarker},extensions:['.rs'],language_id:'rust'}}));
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,models:[]}));
fs.writeFileSync(path.join(desk,'desktop-settings.json'),JSON.stringify({projectRoot:project,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui'}}));
process.env.CARGO_TARGET_DIR=path.dirname(path.dirname(kernel));process.env.REVERIE_DESKTOP_RUNTIME_ROOT=desk;
process.argv=[process.execPath,ui,'--gui','--project',project];app.setPath('userData',path.join(desk,'user-data'));app.disableHardwareAcceleration();
let win;const checks=[];const lookup=(parent,title)=>'Array.from(document.querySelectorAll('+JSON.stringify(parent)+')).find(x=>x.textContent.trim()==='+JSON.stringify(title)+')';
async function wait(fn,label,ms=24000){const end=Date.now()+ms;while(Date.now()<end){if(await fn())return;await new Promise(r=>setTimeout(r,60));}throw Error('Timed out: '+label);}
async function ev(code){return win.webContents.executeJavaScript(code,true);}
async function click(code,label){await wait(()=>ev('!!('+code+')&&!('+code+').disabled'),label);await ev('('+code+').click();true');}
(async()=>{
  require(path.join(ui,'dist-electron','entry.js'));await app.whenReady();
  await wait(()=>{win=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie');return !!win;},'startup');
  win.webContents.setBackgroundThrottling(false);
  await wait(()=>ev('!!window.reverie && !!document.querySelector(".composer textarea")'),'renderer');
  assert.equal(path.resolve((await ev('window.reverie.paths()')).kernelPath),kernel);
  let page=lookup('.main-nav button','上下文引擎');
  if(!await ev('!!('+page+')')){await click('document.querySelector(".page-navigation-more>button")','more');page=lookup('.page-navigation-menu button','上下文引擎');}
  await click(page,'Context Engine');
  const row='article[aria-label="manual:fixture"]';
  const item=text=>lookup(row+' button',text);
  const dialog=text=>lookup('.lsp-review button',text);
  const status=()=>ev('window.reverie.request("getLspStatus",'+JSON.stringify({projectRoot:project})+').then(r=>({grant:r.servers.find(x=>x.server_id==="manual:fixture"),runtime:r.runtime.servers.find(x=>x.id==="manual:fixture")}))');
  await click(item('审阅并信任'),'open trust');assert(await ev('document.querySelector(".lsp-review button[type=submit]").disabled'));
  assert(!await ev('document.body.innerText').then(s=>s.includes(privateMarker)));
  await click(dialog('取消'),'cancel');assert.equal((await status()).grant.trusted,false);checks.push('Opening and cancelling review grants nothing, synthetic secret is redacted.');
  await click(item('审阅并信任'),'review again');await click('document.querySelector(".lsp-review input[type=checkbox]")','ack');await click(dialog('确认信任'),'trust');
  await wait(()=>ev('!!('+item('在项目中启用')+')'),'separate enable button');
  let s=await status();assert.equal(s.grant.trusted,true);assert.equal(s.grant.enabled,false);assert(!s.runtime?.pid);
  await click(item('在项目中启用'),'enable');await wait(()=>ev('!!('+item('停用')+')'),'enabled');
  s=await status();assert.equal(s.grant.enabled,true);assert(!s.runtime?.pid);checks.push('Trust and activation are separate; activation alone launches no server.');
  await click(item('撤销信任'),'revoke');await wait(()=>ev('!!('+item('审阅并信任')+')'),'revoked');
  s=await status();assert.equal(s.grant.trusted,false);assert.equal(s.grant.enabled,false);assert(!s.runtime?.pid);checks.push('Revocation becomes visible and native readback confirms both fields false.');
  const report={root,passed:true,checks,scope:'Real Electron renderer and native IPC, programmatic DOM clicks; no physical keyboard, IME or DPI certification.'};fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report));
})().catch(e=>{fs.writeFileSync(path.join(root,'failed.json'),JSON.stringify({root,checks,error:String(e.stack||e)},null,2));console.error(root,e);process.exitCode=1;}).finally(()=>app.exit(process.exitCode||0));
setTimeout(()=>app.exit(1),150000).unref();
