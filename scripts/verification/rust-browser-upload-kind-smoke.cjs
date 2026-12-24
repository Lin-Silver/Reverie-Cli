// Real Chromium regression using only a loopback page and generated files.
const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const http=require('node:http');
const path=require('node:path');
const [compiled,evidence]=process.argv.slice(2).map(item=>path.resolve(item));
assert(compiled&&evidence,'Usage: electron rust-browser-upload-kind-smoke.cjs <compiled electron modules> <evidence dir>');
const {BrowserPage}=require(path.join(compiled,'browser-page.js'));
fs.mkdirSync(evidence,{recursive:true});
const root=fs.mkdtempSync(path.join(evidence,'case-'));
const workspace=path.join(root,'workspace'),staging=path.join(root,'staging');
const file=path.join(staging,'single.txt'),folder=path.join(staging,'folder');
fs.mkdirSync(path.join(folder,'sub'),{recursive:true});
fs.mkdirSync(workspace);
fs.writeFileSync(file,'single fixture');
fs.writeFileSync(path.join(folder,'first.txt'),'first fixture');
fs.writeFileSync(path.join(folder,'sub','second.txt'),'second fixture');
app.setPath('userData',path.join(root,'temporary-profile'));
// Keep hidden captures independent of the machine's GPU and display driver.
app.disableHardwareAcceleration();
app.on('window-all-closed',()=>{});
const hits=[];
const site=http.createServer((request,response)=>{
 hits.push([request.method,request.url]);
 if(request.method!=='GET'){response.writeHead(405).end();return;}
 if(request.url!=='/'){response.writeHead(404).end();return;}
 response.writeHead(200,{'Content-Type':'text/html; charset=utf-8'});
 response.end('<!doctype html><html><body><p><input type="file" aria-label="Single file"></p><p><input type="file" webkitdirectory aria-label="Folder"></p></body></html>');
});
let window,counter=0,sends=0;
const checks=[];
const timeout=setTimeout(()=>{console.error('Browser file selection timed out');app.exit(1);},45000);
app.whenReady().then(async()=>{
 try{
  await new Promise(resolve=>site.listen(0,'127.0.0.1',resolve));
  const origin='http://127.0.0.1:'+site.address().port;
  window=new BrowserWindow({show:false,width:700,height:480,webPreferences:{sandbox:true,contextIsolation:true,backgroundThrottling:false}});
  const contents=window.webContents;
  // Match BrowserHost: commit a first document before enabling CDP.
  await window.loadURL('about:blank');
  contents.debugger.attach('1.3');
  await contents.debugger.sendCommand('Page.enable');
  await contents.debugger.sendCommand('Runtime.enable');
  const page=new BrowserPage(contents,()=>{});
  await page.init();
  await contents.debugger.sendCommand('Page.setInterceptFileChooserDialog',{enabled:true,cancel:true});
  await window.loadURL(origin);
  async function action(label,selection,address=origin){
   const id='upload-check-'+(++counter);
   const state=await page.observe(id,workspace,false,()=>{});
   const entry=state.elements.find(item=>item.name===label);
   assert(entry,'Missing input '+label);
   return page.act({action:'upload',target:{tab_id:'local-fixture',observation_id:id},element_id:entry.element_id,path:selection,origin:address},()=>{sends++;},new AbortController().signal);
  }
  async function read(label){
   return contents.executeJavaScript(`Promise.all(Array.from(document.querySelector('input[aria-label="'+${JSON.stringify(label)}+'"]').files).map(async file=>[file.name,file.webkitRelativePath,await file.text()]))`);
  }
  await assert.rejects(action('Single file',folder),/Browser element changed/);
  await assert.rejects(action('Folder',file),/Browser element changed/);
  await assert.rejects(action('Folder',folder,'https://wrong-origin.test'),/Browser element changed/);
  assert.equal(sends,0);
  assert.deepEqual(await read('Folder'),[]);
  checks.push('Cross-kind selections and a mismatched origin are refused before selecting any file');
  await action('Single file',file);
  assert.deepEqual(await read('Single file'),[['single.txt','','single fixture']]);
  await action('Folder',folder);
  // Chromium enumerates a directory asynchronously after the CDP command returns.
  const deadline=Date.now()+5000;
  let folderFiles=await read('Folder');
  while(folderFiles.length===0&&Date.now()<deadline){
   await new Promise(resolve=>setTimeout(resolve,30));
   folderFiles=await read('Folder');
  }
  assert.deepEqual(folderFiles.sort((a,b)=>a[0].localeCompare(b[0])),[
   ['first.txt','folder/first.txt','first fixture'],['second.txt','folder/sub/second.txt','second fixture'],
  ]);
  assert.equal(sends,2);
  assert(hits.every(([method])=>method==='GET'));
  checks.push('Actual Chromium selected one plain file and two directory files with intact relative paths and bytes; no upload was submitted');
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,chromium:process.versions.chrome,hits},null,2));
  console.log(JSON.stringify({passed:true,root,checks}));
 }catch(error){
  fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));
  console.error(error);
  process.exitCode=1;
 }finally{
  clearTimeout(timeout);
  if(window&&!window.isDestroyed())window.destroy();
  site.closeAllConnections();await new Promise(resolve=>site.close(()=>resolve()));
  app.quit();
 }
});
