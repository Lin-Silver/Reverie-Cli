// Real desktop IPC against two scratch projects; the folder picker is test-injected.
const {app,BrowserWindow,dialog}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),{spawnSync}=require('node:child_process');
const [ui,kernel,out]=process.argv.slice(2).map(x=>path.resolve(x));fs.mkdirSync(out,{recursive:true});
const root=fs.mkdtempSync(path.join(out,'case-')),A=path.join(root,'A'),B=path.join(root,'B'),D=path.join(root,'dump'),data=path.join(root,'app'),desktop=path.join(root,'desktop');
for(const dir of [A,B,D,path.join(data,'.reverie'),desktop])fs.mkdirSync(dir,{recursive:true});
const config=path.join(data,'.reverie','config.json');
fs.writeFileSync(config,JSON.stringify({mode:'reverie',auto_index:false,models:[]}));
fs.writeFileSync(path.join(desktop,'desktop-settings.json'),JSON.stringify({projectRoot:A,workspaceRoots:[A,B],coreAppRoot:data,ui:{language:'en-US',startupMode:'gui',recentProjects:[A,B]}}));
function seed(project,name){
 const r=spawnSync(kernel,['--sdk-bridge'],{cwd:project,input:JSON.stringify({id:1,action:'createSession',payload:{projectRoot:project,name}})+'\n',encoding:'utf8',windowsHide:true,timeout:15000,env:{...process.env,REVERIE_APP_ROOT:data,REVERIE_PROJECT_ROOT:project}});
 assert.equal(r.status,0,r.stderr);
 const reply=r.stdout.trim().split(/\r?\n/).map(x=>JSON.parse(x)).find(r=>r.id===1);
 assert.equal(reply.type,'session.created',JSON.stringify(reply));return reply.session.id;
}
const a=seed(A,'Synthetic A stays selected'),b=seed(B,'Synthetic B export only');
let destinationCalls=0;
dialog.showOpenDialog=async(_window,options)=>{assert.match(options.title,/export destination/i);destinationCalls++;return {canceled:false,filePaths:[D]};};
process.env.CARGO_TARGET_DIR=path.dirname(path.dirname(kernel));process.env.REVERIE_DESKTOP_RUNTIME_ROOT=desktop;
process.argv=[process.execPath,ui,'--gui','--project',A];app.setPath('userData',path.join(desktop,'user-data'));app.disableHardwareAcceleration();
async function until(f){const end=Date.now()+17000;while(Date.now()<end){const value=await f();if(value)return value;await new Promise(r=>setTimeout(r,40));}throw Error('Timed out starting test desktop');}
(async()=>{
 require(path.join(ui,'dist-electron','entry.js'));await app.whenReady();
 const win=await until(()=>BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie'));
 const evalJs=s=>win.webContents.executeJavaScript(s,true);
 const ipc=(name,args)=>evalJs('window.reverie.request('+JSON.stringify(name)+','+JSON.stringify(args)+')');
 const exportUi=(project,id)=>evalJs('window.reverie.exportSession('+JSON.stringify({projectRoot:project,sessionId:id,format:'json'})+')');
 await until(()=>evalJs("!!document.querySelector('.composer textarea')"));
 const getRoot=async()=>path.resolve((await ipc('getState',{})).state.workspace.project_root);
 assert.equal(await getRoot(),A);
 const written=await exportUi(B,b);
 assert.equal(await getRoot(),A);
 assert.equal(written.files.length,1);
 const saved=fs.readFileSync(path.join(written.directory,written.files[0]),'utf8');
 assert(saved.includes(b)&&!saved.includes(a));
 assert(written.directory.startsWith(D+path.sep));
 await assert.rejects(exportUi(B,a),/not found|does not belong/i);
 assert.equal(await getRoot(),A);
 assert.equal(destinationCalls,2);
 assert.equal(fs.readdirSync(D).length,1);
 const result={root,passed:true,checks:['real Electron IPC exported only B, Rust active root stayed A','missing export failed without publishing output','destination picker was stubbed to a test directory']};
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(result,null,2));console.log(JSON.stringify(result));
})().catch(error=>{console.error(root,error);process.exitCode=1;}).finally(()=>app.exit(process.exitCode||0));
setTimeout(()=>app.exit(1),27000).unref();
