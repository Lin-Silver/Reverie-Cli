// Real Rust-to-Electron folder approval using only synthetic files and a loopback provider.
// Arguments: built UI directory, native CLI under its Cargo target/release directory, evidence directory.
const {app,BrowserWindow,webContents}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
assert.equal(process.argv.length,5,'Usage: electron rust-browser-folder-approval-smoke.cjs <built UI> <release CLI> <evidence>');
const [ui,binary,out]=process.argv.slice(2).map(v=>path.resolve(v));
fs.mkdirSync(out,{recursive:true}); const root=fs.mkdtempSync(path.join(out,'case-'));
const project=path.join(root,'project'),data=path.join(root,'app'),desktop=path.join(root,'desktop');
const upload='payload/', folder=path.join(project,'payload');const checks=[];
for(const dir of [path.join(folder,'sub'),path.join(data,'.reverie'),desktop])fs.mkdirSync(dir,{recursive:true});
const first=path.join(folder,'a.txt'),second=path.join(folder,'sub','b.txt');
require('node:child_process').execFileSync('git',['init','-q'],{cwd:project,windowsHide:true});
fs.writeFileSync(first,'first original');fs.writeFileSync(second,'second original');
process.env.CARGO_TARGET_DIR=path.dirname(path.dirname(binary));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT=desktop;process.env.NO_PROXY='127.0.0.1,localhost';
process.argv=[process.execPath,ui,'--gui','--project',project];
app.setPath('userData',path.join(desktop,'user-data'));app.disableHardwareAcceleration();
let win,base,phase='startup',snapshot,serverFailure;const actions=[];let post=0,turn=0,decision='deny';
const reply=(res,message)=>{res.setHeader('Content-Type','application/json');res.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));};
const server=http.createServer(async(req,res)=>{
 try{
  if(req.url?.startsWith('/fixture?case=')&&req.method==='GET'){res.setHeader('Content-Type','text/html; charset=utf-8');res.end('<title>Folder fixture</title><label>Folder<input id="folder" type="file" webkitdirectory></label>');return;}
  if(req.url!=='/v1/chat/completions'){if(req.method==='POST')post++;res.writeHead(404).end();return;}
  let b='';for await(const chunk of req)b+=chunk;const request=JSON.parse(b);
  if(!request.tools?.length&&request.messages[1]?.content.startsWith('Review the following tool calls.')){
   const env=JSON.parse(request.messages[1].content.split('\n\n').slice(1).join('\n\n'));
   return reply(res,{role:'assistant',content:JSON.stringify({reviews:env.calls.map(call=>({id:call.id,risk:'low',decision:'allow',reason:'Synthetic fixture only',concerns:[]})),batch_risk:'low'})});
  }
  assert(request.tools.some(t=>t.function.name==='browser'));
  const last=request.messages.at(-1), result=last.role==='tool'?JSON.parse(last.content):undefined;
  if(result?.status==='pending_approval')return reply(res,{role:'assistant',content:'Awaiting fixture approval'});
  let action;
  if(turn===0)action={action:'open',url:base+'/fixture?case='+decision};
  if(turn===1){assert.equal(result.success,true,JSON.stringify(result)); action={action:'observe',tab_id:result.data.result.tab.tab_id};}
  if(turn===2){assert.equal(result.success,true,JSON.stringify(result));const e=result.data.result.observation.elements.find(item=>item.name==='Folder');assert(e);action={action:'upload',target:result.data.target,element_id:e.element_id,path:upload,origin:base};}
  if(turn===3){if(decision==='deny'){assert.equal(result.success,false,JSON.stringify(result));assert.match(result.error,/denied|declined/i);return reply(res,{role:'assistant',content:'Folder selection denied'});}assert.equal(result.success,true,JSON.stringify(result));snapshot=result.data.file;assert.deepEqual(snapshot,{path:upload,bytes:29,files:2});return reply(res,{role:'assistant',content:'Folder selection completed'});}
  turn++;actions.push(action.action);
  reply(res,{role:'assistant',content:null,tool_calls:[{id:'folder-'+turn,type:'function',function:{name:'browser',arguments:JSON.stringify(action)}}]});
 }catch(error){serverFailure=error;res.writeHead(500).end();}
});
function pause(ms){return new Promise(resolve=>setTimeout(resolve,ms));}
async function until(f,label){const end=Date.now()+25000;while(Date.now()<end){if(serverFailure)throw serverFailure;const value=await f();if(value)return value;await pause(35);}throw Error('Timed out: '+label);}
(async()=>{
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));base='http://127.0.0.1:'+server.address().port;
 fs.writeFileSync(path.join(data,'.reverie','config.json'),JSON.stringify({models:[{model:'fixture',provider:'openai-chat',base_url:base+'/v1',api_key:'loopback'}],mode:'reverie',browser_profile:'persistent',active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,api_max_retries:0,security:{permission_level:'full_control',permission_mode:'normal'}}));
 fs.writeFileSync(path.join(desktop,'desktop-settings.json'),JSON.stringify({projectRoot:project,coreAppRoot:data,ui:{language:'en-US',startupMode:'gui',inspectorOpen:true}}));
 require(path.join(ui,'dist-electron','entry.js'));
 await app.whenReady();
 win=await until(()=>BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie'),'Reverie window');
 const evaluate=source=>win.webContents.executeJavaScript(source,true);
 const rpc=(name,args)=>evaluate('window.reverie.request('+JSON.stringify(name)+','+JSON.stringify(args)+')');
 await until(()=>evaluate("!!document.querySelector('.composer textarea')"),'composer');
 assert.equal(path.resolve((await evaluate('window.reverie.paths()')).kernelPath),binary);
 phase='observe and request approval';
 const getGuest=()=>webContents.getAllWebContents().find(w=>!w.isDestroyed()&&w.getURL()===base+'/fixture?case='+decision);
 await evaluate("window.fileApprovals=[];window.reverie.onEvent(m=>{if(m.event?.type==='approval.request')window.fileApprovals.push(m.event)});true");
 const sessionId=(await rpc('createSession',{projectRoot:project,name:'Folder fixture'})).session.id;assert(sessionId);
 const fileCount=()=>getGuest().executeJavaScript("document.querySelector('#folder').files.length");
 async function checkDecision(value,expected){
  decision=value;turn=0;
  await evaluate('window.fileApprovals.length=0;true');
  const running=rpc('runPrompt',{sessionId,projectRoot:project,prompt:'Select only the synthetic folder in the fixture ('+decision+').',noIndex:true});running.catch(()=>{});
  const approval=await until(()=>evaluate("window.fileApprovals.find(a=>a.arguments?.action==='upload')"),'folder approval: '+decision);
  assert.equal(approval.arguments.origin,base);assert.equal(approval.arguments.path,upload);
  assert.equal(await fileCount(),0);
  await rpc('resolveApproval',{sessionId,approvalId:approval.approval_id,decision});
  const result=await running;if(serverFailure)throw serverFailure;
  assert.equal(result.result.output_text,expected,JSON.stringify(result));
 }
 await checkDecision('deny','Folder selection denied');
 assert.equal(await fileCount(),0);
 checks.push('Denying exact native folder approval selects nothing');
 phase='allow and read stage';
 await checkDecision('once','Folder selection completed');
 checks.push('Native approval arrives with exact folder and origin; nothing selected yet');
 fs.writeFileSync(first,'workspace changed');
 assert(getGuest());
 await until(async()=>await getGuest().executeJavaScript("document.querySelector('#folder').files.length")===2,'asynchronous folder enumeration');
 const picked=await getGuest().executeJavaScript("Promise.all(Array.from(document.querySelector('#folder').files).map(async f=>[f.webkitRelativePath,await f.text()]))");
 assert.deepEqual(picked.sort((a,b)=>a[0].localeCompare(b[0])),[['payload/a.txt','first original'],['payload/sub/b.txt','second original']]);
 assert.equal(post,0);
 checks.push('Chromium FileList retains staged bytes after workspace change; no POST');
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,phase,checks,snapshot,actions,post,chromium:process.versions.chrome},null,2));
 console.log(JSON.stringify({passed:true,root,checks}));
})().catch(error=>{const failure={phase,checks,actions,error:String(error.stack||error)};fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify(failure,null,2));console.error(failure);process.exitCode=1;})
.finally(()=>{server.closeAllConnections();server.close();app.exit(process.exitCode||0);});
setTimeout(()=>{fs.writeFileSync(path.join(root,'timeout.json'),JSON.stringify({phase,checks,actions},null,2));app.exit(1);},70000).unref();
