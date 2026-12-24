// Real site-isolated Chromium, generated pages, private profile and local receiver only.
const {app,BrowserWindow,session}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const {randomUUID}=require('node:crypto');
const [compiled,destination]=process.argv.slice(2).map(p=>path.resolve(p));
const {BrowserHost}=require(path.join(compiled,'browser-host.js'));
fs.mkdirSync(destination,{recursive:true});const root=fs.mkdtempSync(path.join(destination,'cross-frame-'));
app.setPath('userData',path.join(root,'user'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('site-per-process');
app.on('window-all-closed',()=>{});
const servers=[],checks=[],received=[];let parent,host;
async function site(html){const server=http.createServer((req,res)=>{if(req.url==='/receive'){const chunks=[];req.on('data',c=>chunks.push(c));req.on('end',()=>{received.push(JSON.parse(Buffer.concat(chunks)));res.end('ok');});return;}res.setHeader('Content-Type','text/html');res.end(html());});servers.push(server);await new Promise(r=>server.listen(0,'0.0.0.0',r));return server.address().port;}
async function until(fn){for(let i=0;i<150;i++){if(await fn())return;await new Promise(r=>setTimeout(r,30));}throw Error('Fixture condition timed out');}
app.whenReady().then(async()=>{try{
 const childPort=await site(()=>`<input aria-label="Child text"><button onclick="document.title='clicked'">Child click</button><input type="file" aria-label="Child file"><input type="file" webkitdirectory aria-label="Child folder"><button onclick="Promise.all(Array.from(document.querySelectorAll('input[type=file]')).flatMap(n=>Array.from(n.files)).map(async f=>({name:f.name,path:f.webkitRelativePath,bytes:Array.from(new Uint8Array(await f.arrayBuffer()))}))).then(files=>fetch('/receive',{method:'POST',body:JSON.stringify(files)}))">Send files</button>`);
 const child='http://localhost:'+childPort;
 const mainPort=await site(()=>'<title>Parent</title><div role="button" aria-label="Covered parent" style="width:600px;height:250px"><iframe title="Child frame" src="'+child+'/" style="border:3px solid;margin:10px;width:550px;height:210px"></iframe></div><button>Main click</button>');
 const main='http://127.0.0.1:'+mainPort;
 const identity={host_id:'host-cross-frame',generation:'gen-cross-frame'};
 parent=new BrowserWindow({show:false,width:850,height:650,webPreferences:{sandbox:true,contextIsolation:true}});
 host=new BrowserHost({parent,host:identity,resolveSession:()=>session.fromPartition('web-'+randomUUID()),onInvalidated:()=>{},onChanged:()=>{}});
 const send=action=>host.receive({protocol:'reverie.browser.v1',request_id:'req-'+randomUUID(),host:identity,scope:{project_root:root,session_id:'fixture-session',run_id:'fixture-run'},profile:{mode:'ephemeral',profile_id:'fixture'},action});
 const open=await send({action:'open',url:main});assert.equal(open.outcome.result?.type,'opened',JSON.stringify(open));const tab=open.outcome.result.tab.tab_id;
 const wc=parent.contentView.children[0].webContents;
 async function observe(){const r=await send({action:'observe',tab_id:tab});assert.equal(r.outcome.result?.type,'observed',JSON.stringify(r));return {...r.outcome.result.observation,observation_id:r.request_id};}
 async function act(name,action,extra={}){const o=await observe();const e=o.elements.find(e=>e.name===name);assert(e,'Missing '+name);const r=await send({action,element_id:e.element_id,target:{tab_id:tab,observation_id:o.observation_id,revision:o.tab.revision},...extra});return r;}
 const first=await observe();assert(first.elements.some(e=>e.name==='Child text'),'Cross-site iframe internal controls must be observed');
 assert(!first.elements.some(e=>e.name==='Covered parent'));assert(first.elements.find(e=>e.name==='Child file').origin===child);checks.push('Cross-site iframe exposed with source-bound controls; covered parent omitted');
 const frame=()=>wc.mainFrame.framesInSubtree.find(f=>f.url.startsWith(child));
 const read=code=>frame().executeJavaScript(code);
 assert.equal((await act('Child text','type',{text:'child input verified',replace:true})).outcome.status,'completed');
 assert.equal(await read('document.querySelector("input").value'),'child input verified');
 assert.equal((await act('Child click','click')).outcome.status,'completed');
 assert.equal(await read('document.title'),'clicked');
 checks.push('Real cross-site pointer and text dispatch changed only the child document');
 const file=path.join(root,'one.bin'),folder=path.join(root,'folder');fs.writeFileSync(file,Buffer.from([0,255,1,200,13,10]));fs.mkdirSync(path.join(folder,'sub'),{recursive:true});fs.writeFileSync(path.join(folder,'first.txt'),'root bytes');fs.writeFileSync(path.join(folder,'sub','nested.txt'),'nested 字节');
 for(const [name,selection,origin] of [['Child file',folder,child],['Child folder',file,child],['Child file',file,main]]){
  assert.deepEqual((await act(name,'upload',{path:selection,origin})).outcome,{status:'failed',delivery:'not_started'});
 }
 assert.equal(await read('Array.from(document.querySelectorAll("input[type=file]")).reduce((n,e)=>n+e.files.length,0)'),0);
 assert.equal((await act('Child file','upload',{path:file,origin:child})).outcome.status,'completed');
 assert.equal((await act('Child folder','upload',{path:folder,origin:child})).outcome.status,'completed');
 await until(async()=>await read('document.querySelector("input[webkitdirectory]").files.length')===2);
 assert.equal((await act('Send files','click')).outcome.status,'completed');await until(()=>received.length===1);
 assert.deepEqual(received[0].sort((a,b)=>a.name.localeCompare(b.name)),[
  {name:'first.txt',path:'folder/first.txt',bytes:Array.from(Buffer.from('root bytes'))},
  {name:'nested.txt',path:'folder/sub/nested.txt',bytes:Array.from(Buffer.from('nested 字节'))},
  {name:'one.bin',path:'',bytes:[0,255,1,200,13,10]},
 ]);
 checks.push('Receiver independently verified actual file/directory uploads, nested relative paths and exact binary/UTF-8 bytes; wrong source/kind refused');
 const stale=await observe(),entry=stale.elements.find(e=>e.name==='Child click');
 await read('location.assign("/next")');await until(()=>frame()?.url===child+'/next');
 const old=await send({action:'click',element_id:entry.element_id,target:{tab_id:tab,observation_id:stale.observation_id,revision:stale.tab.revision}});
 assert.equal(old.outcome.status,'failed');assert.equal((await act('Child click','click')).outcome.status,'completed');
 checks.push('Child navigation invalidated old references; fresh observation recovered');
 console.log(JSON.stringify({passed:true,root,checks}));fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks},null,2));
 }catch(e){console.error(e);fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(e.stack||e),checks},null,2));process.exitCode=1;}finally{await host?.dispose();parent?.destroy();for(const s of servers){s.closeAllConnections();await new Promise(r=>s.close(r));}app.exit(process.exitCode||0);}});
