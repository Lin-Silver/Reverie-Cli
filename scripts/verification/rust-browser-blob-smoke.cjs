// Real Chromium, isolated profile and synthetic same-origin Blob links only.
const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict'), fs=require('node:fs'),path=require('node:path'),http=require('node:http');
assert.equal(process.argv.length,4,'Usage: electron rust-browser-blob-smoke.cjs <compiled Electron modules> <evidence dir>');
const [compiled,out]=process.argv.slice(2).map(v=>path.resolve(v));
const {BrowserPage}=require(path.join(compiled,'browser-page.js'));
const {configureBrowserDownloads}=require(path.join(compiled,'browser-download.js'));
fs.mkdirSync(out,{recursive:true});const root=fs.mkdtempSync(path.join(out,'case-'));
const workspace=path.join(root,'workspace'),stage=path.join(root,'stage');fs.mkdirSync(workspace);fs.mkdirSync(stage);
const data=Buffer.from([0,128,255,13,10,1]);
app.setPath('userData',path.join(root,'profile'));app.disableHardwareAcceleration();app.on('window-all-closed',()=>{});
const html='<!doctype html><title>Blob download</title><a id="reviewed" download="fake-site-name.bin">Reviewed file</a><a id="other" download="unsolicited.bin">Unsolicited file</a><a id="wrong" href="blob:http://localhost:9/unrelated">Wrong origin</a><script>const make=()=>URL.createObjectURL(new Blob([new Uint8Array([0,128,255,13,10,1])]));reviewed.href=make();other.href=make();</script>';
const requests=[];
const server=http.createServer((req,res)=>{requests.push([req.method,req.url]); res.setHeader('Content-Type','text/html');res.end(html);});
const checks=[];let win,serial=0,sent=0;
const watchdog=setTimeout(()=>{console.error('Blob fixture deadline');app.exit(1);},35000);
app.whenReady().then(async()=>{
 try{
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  const origin='http://127.0.0.1:'+server.address().port;
  win=new BrowserWindow({show:false,width:700,height:480,webPreferences:{sandbox:true,contextIsolation:true,backgroundThrottling:false,partition:'blob-fixture'}});
  const contents=win.webContents;
  if(configureBrowserDownloads)configureBrowserDownloads(contents.session);
  else contents.session.on('will-download',event=>event.preventDefault());
  await win.loadURL('about:blank');
  contents.debugger.attach('1.3');
  await contents.debugger.sendCommand('Page.enable');await contents.debugger.sendCommand('Runtime.enable');
  const page=new BrowserPage(contents,()=>{});await page.init();
  await win.loadURL(origin);
  async function target(name,file){
   const id='blob-case-'+(++serial);const seen=await page.observe(id,workspace,false,()=>{});
   const entry=seen.elements.find(item=>item.name===name);assert(entry,'Could not observe '+name);
   return {action:'download',target:{tab_id:'fixture',observation_id:id},element_id:entry.element_id,path:path.join(stage,file)};
  }
  async function act(name,file,signal=new AbortController().signal){const action=await target(name,file);return page.act(action,()=>{sent++;},signal);}
  await assert.rejects(act('Wrong origin','wrong.bin'),/origin|unsupported|HTTP/i);assert.equal(sent,0);
  assert.equal(fs.existsSync(path.join(stage,'wrong.bin')),false);
  checks.push('Foreign-origin Blob link denied before starting');
  const unsolicited=await contents.executeJavaScript("document.querySelector('#other').href");
  const denied=new Promise(resolve=>contents.session.once('will-download',(event,item)=>resolve(item.getURL()===unsolicited&&event.defaultPrevented)));
  contents.downloadURL(unsolicited);assert.equal(await denied,true);
  checks.push('Unsolicited browser download remains blocked');
  await act('Reviewed file','approved.bin');
  assert.deepEqual(fs.readFileSync(path.join(stage,'approved.bin')),data);
  assert.equal(sent,1);
  checks.push('Reviewed same-origin Blob saves exact bytes at the authorized staging destination');
  fs.writeFileSync(path.join(stage,'existing.bin'),'keep');
  await assert.rejects(act('Reviewed file','existing.bin'),/exist/i);
  assert.equal(fs.readFileSync(path.join(stage,'existing.bin'),'utf8'),'keep');
  const abort=new AbortController();abort.abort();
  await assert.rejects(act('Reviewed file','cancelled.bin',abort.signal),/abort/i);
  assert.equal(fs.existsSync(path.join(stage,'cancelled.bin')),false);
  const liveAbort=new AbortController();
  const approvedUrl=await contents.executeJavaScript("document.querySelector('#reviewed').href");
  const cancelOnDispatch=(_event,item)=>{
   if(item.getURL()===approvedUrl)liveAbort.abort();
  };
  contents.session.on('will-download',cancelOnDispatch);
  try {await assert.rejects(act('Reviewed file','cancelled-live.bin',liveAbort.signal),/abort|cancel/i);}
  finally{contents.session.off('will-download',cancelOnDispatch);}
  assert.equal(liveAbort.signal.aborted,true);
  assert.deepEqual(fs.readdirSync(stage).sort(),['approved.bin','existing.bin']);
  assert(requests.every(([method])=>method==='GET'));
  checks.push('No overwrite, no partial files after pre-dispatch or live cancellation, no POST');
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,chromium:process.versions.chrome},null,2));
  console.log(JSON.stringify({passed:true,root,checks}));
 }catch(error){fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));console.error(error);process.exitCode=1;}
 finally{clearTimeout(watchdog);if(win&&!win.isDestroyed())win.destroy();server.closeAllConnections();server.close();app.exit(process.exitCode||0);}
});