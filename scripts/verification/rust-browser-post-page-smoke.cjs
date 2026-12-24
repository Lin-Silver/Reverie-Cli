const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
assert.equal(process.argv.length,4,'Usage: electron rust-browser-post-page-smoke.cjs <compiled Electron modules> <evidence dir>');
const [compiled,out]=process.argv.slice(2).map(v=>path.resolve(v));fs.mkdirSync(out,{recursive:true});const root=fs.mkdtempSync(path.join(out,"case-"));
const {BrowserPage}=require(path.join(compiled,'browser-page.js'));
const {configureBrowserDownloads}=require(path.join(compiled,'browser-download.js'));
const expected=Buffer.from([1,0,255,10,17]), posts=[], requests=[], checks=[], waiting=[];
let window, serial=0, starts=0;
app.setPath('userData',path.join(root,'profile'));app.disableHardwareAcceleration();app.on('window-all-closed',()=>{});
const server=http.createServer(async(req,res)=>{
 requests.push([req.method,req.url]);
 if(req.method==='POST'){
   let body='';for await(const chunk of req)body+=chunk;posts.push([req.url,body]);
   if (req.url === "/slow") {
    const entry = {closed:false};
    waiting.push(entry);
    res.once("close", () => { entry.closed = !res.writableEnded; entry.closedAt = Date.now(); });
    return; // Only the browser can terminate this response.
   }
   if(req.url==='/redirect'){res.writeHead(307,{Location:'/never'});res.end();return;}
   res.writeHead(200,{'Content-Disposition':'attachment; filename="ignored.bin"','Content-Type':'application/octet-stream'});res.end(expected);return;
 }
 res.setHeader('Content-Type','text/html');res.end('<title>Synthetic export</title><form method="post" action="/export"><input name="fixture" type="hidden" value="synthetic"><button>Export</button></form><form method="post" action="/slow"><input name="fixture" type="hidden" value="synthetic"><button>Slow</button></form><form method="post" action="/redirect"><button>Redirect</button></form>');
});
const watchdog=setTimeout(()=>{console.error(JSON.stringify({root,posts,requests,checks}));app.exit(1);},65000);
app.whenReady().then(async()=>{
 try{
  await new Promise(r=>server.listen(0,'127.0.0.1',r));const origin='http://127.0.0.1:'+server.address().port;
  window=new BrowserWindow({show:false,width:700,height:480,webPreferences:{sandbox:true,contextIsolation:true,backgroundThrottling:false,partition:'post-fixture'}});
  const contents=window.webContents; configureBrowserDownloads(contents.session);
  await window.loadURL('about:blank');
  contents.debugger.attach('1.3');await contents.debugger.sendCommand('Page.enable');await contents.debugger.sendCommand('Runtime.enable');
  const page=new BrowserPage(contents,()=>{});await page.init();await window.loadURL(origin);
  const make=async(name,endpoint,file)=>{
   const id='post-fixture-'+(++serial);const o=await page.observe(id,root,false,()=>{});const el=o.elements.find(e=>e.name===name);assert(el);
   return {action:'download_post',target:{tab_id:'fixture',observation_id:id,revision:1},element_id:el.element_id,origin,url:origin+endpoint,path:path.join(root,file)};
  };
  const run=(action,signal=new AbortController().signal)=>page.act(action,()=>{starts++;},signal);
  await assert.rejects(run(await make('Export','/wrong','wrong.bin')),/changed/);assert.equal(posts.length,0);assert.equal(starts,0);
  const cancel=new AbortController();cancel.abort();await assert.rejects(run(await make('Export','/export','cancel.bin'),cancel.signal));
  fs.writeFileSync(path.join(root,'keep.bin'),'keep');await assert.rejects(run(await make('Export','/export','keep.bin')),/already exists/);
  assert.equal(posts.length,0);assert.equal(starts,0);assert.equal(fs.readFileSync(path.join(root,'keep.bin'),'utf8'),'keep');
  checks.push('wrong endpoint, cancellation and pre-existing destination give zero posts');
  await run(await make('Export','/export','approved.bin'));
  assert.deepEqual(posts,[['/export','fixture=synthetic']]);assert.deepEqual(fs.readFileSync(path.join(root,'approved.bin')),expected);
  assert.equal(starts,1);checks.push('exactly one POST, exact response staged');
  // A POST can be waiting for headers without having created an Electron
  // DownloadItem yet. An adapter rejection alone is not a network cancellation.
  async function until(test, label, timeout = 5000) {
   const end = Date.now() + timeout;
   while (!test()) {
    assert(Date.now() < end, label);
    await new Promise(resolve => setTimeout(resolve, 20));
   }
  }
  for (const mode of ["cancel", "deadline"]) {
   const operation = new AbortController();
   const action = await make("Slow", "/slow", mode + "-slow.bin");
   const count = posts.length;
   const rejection = assert.rejects(run(action, operation.signal), mode === "deadline" ? /timed out/ : /aborted/i);
   await until(() => posts.length > count, "POST never reached the synthetic endpoint");
   const pending = waiting.at(-1);
   assert.equal(pending.closed, false);
   assert.equal(contents.isLoadingMainFrame(), true);
   const start = Date.now();
   if (mode === "cancel") {
    operation.abort();
    operation.abort();
   }
   let rejected = false;
   rejection.then(() => { rejected = true; }, () => { rejected = true; });
   await until(() => pending.closed && !contents.isLoadingMainFrame(), mode + ": pending POST stayed connected",
    mode === "deadline" ? 35000 : 5000);
   await until(() => rejected, mode + ": transfer promise stayed pending");
   await rejection;
   pending.disconnectMs = pending.closedAt - start;
   if (mode === "deadline") assert(pending.disconnectMs >= 29000, "Premature deadline");
   assert.equal(posts.length, count + 1);
   assert.deepEqual(posts.at(-1), ["/slow", "fixture=synthetic"]);
   assert.equal(contents.getURL(), origin + "/");
   assert(!fs.existsSync(action.path));
   assert(!fs.readdirSync(root).some(p => p.endsWith(".part")));
   checks.push(mode + ": unfinished HTTP POST closed before response headers, no replay or partial output");
  }
  await run(await make("Export", "/export", "recovered.bin"));
  assert.deepEqual(fs.readFileSync(path.join(root, "recovered.bin")), expected);
  assert.equal(starts, 4);
  checks.push("Fresh explicit POST works after cancellation and deadline");
  await assert.rejects(run(await make('Redirect','/redirect','redirect.bin')),/redirect/);
  assert.deepEqual(posts,[['/export','fixture=synthetic'],['/slow','fixture=synthetic'],['/slow','fixture=synthetic'],['/export','fixture=synthetic'],['/redirect','']]);assert(!requests.some(r=>r[1]==='/never'));
  assert(!fs.existsSync(path.join(root,'redirect.bin')));assert(!fs.readdirSync(root).some(p=>p.endsWith('.part')));
  checks.push('307 did not send a second request; neither output nor partial file remains');
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({checks,posts,starts,requests,waiting},null,2));console.log(JSON.stringify({root,checks}));
 }catch(e){console.error(JSON.stringify({root,posts,starts,requests,checks,waiting}));console.error(e);process.exitCode=1;}
 finally{clearTimeout(watchdog);if(window&&!window.isDestroyed())window.destroy();server.closeAllConnections();server.close();app.exit(process.exitCode||0);}
});