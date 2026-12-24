// Real Rust and Electron approved POST download into the run's isolated Git worktree.
// Arguments: built UI directory, CLI at Cargo target/release lookup, and evidence directory.
const {app,BrowserWindow}=require('electron');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
assert.equal(process.argv.length,5,'Usage: electron rust-browser-post-native-smoke.cjs <built UI> <built CLI> <evidence>');
const [ui,binary,out]=process.argv.slice(2).map(v=>path.resolve(v));
fs.mkdirSync(out,{recursive:true}); const root=fs.mkdtempSync(path.join(out,'case-'));
const project=path.join(root,'project'),data=path.join(root,'app'),desktop=path.join(root,'desktop');
const download='generated.bin';const checks=[];const bytes=Buffer.from([0,128,255,13,10,1]);
for(const dir of [project,path.join(data,'.reverie'),desktop])fs.mkdirSync(dir,{recursive:true});
const finalFile=path.join(project,download);
require('node:child_process').execFileSync('git',['init','-q'],{cwd:project,windowsHide:true});
process.env.CARGO_TARGET_DIR=path.dirname(path.dirname(binary));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT=desktop;process.env.NO_PROXY='127.0.0.1,localhost';
process.argv=[process.execPath,ui,'--gui','--project',project];
app.setPath('userData',path.join(desktop,'user-data'));app.disableHardwareAcceleration();
let win,base,phase='startup',snapshot,serverFailure;const actions=[];let post=0,turn=0;
const reply=(res,message)=>{res.setHeader('Content-Type','application/json');res.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));};
const server=http.createServer(async(req,res)=>{
 try{

  if(req.url==='/fixture'&&req.method==='GET'){res.setHeader('Content-Type','text/html; charset=utf-8');res.end('<title>POST fixture</title><form method="post" action="/export"><input type="hidden" name="record" value="synthetic"><button type="submit">Generated file</button></form>');return;}
  if(req.url==='/export'){
   assert.equal(req.method,'POST');post++;let payload='';for await(const chunk of req)payload+=chunk;
   assert.equal(payload,'record=synthetic');res.writeHead(200,{'Content-Type':'application/octet-stream','Content-Disposition':'attachment; filename=server-name.bin'});res.end(bytes);return;
  }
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
  if(turn===0)action={action:'open',url:base+'/fixture'};
  if(turn===1){assert.equal(result.success,true,JSON.stringify(result)); action={action:'observe',tab_id:result.data.result.tab.tab_id};}
  if(turn===2){assert.equal(result.success,true,JSON.stringify(result));const e=result.data.result.observation.elements.find(item=>item.name==='Generated file');assert(e);assert.equal(e.post_download_url,base+'/export');assert.equal(fs.existsSync(finalFile),false);action={action:'download_post',target:result.data.target,element_id:e.element_id,origin:base,url:e.post_download_url,path:download};}
  if(turn===3){assert.equal(result.success,true,JSON.stringify(result));snapshot=result.data.file;assert.deepEqual(snapshot,{path:download,bytes:bytes.length,sha256:require('node:crypto').createHash('sha256').update(bytes).digest('hex')});const worktrees=path.join(project,'.reverie','worktrees');const files=fs.readdirSync(worktrees,{withFileTypes:true}).filter(e=>e.isDirectory()).map(e=>path.join(worktrees,e.name,download)).filter(p=>fs.existsSync(p)); assert.equal(files.length,1);assert.deepEqual(fs.readFileSync(files[0]),bytes);assert.equal(fs.existsSync(finalFile),false);assert.equal(fs.existsSync(path.join(path.dirname(files[0]),'server-name.bin')),false);return reply(res,{role:'assistant',content:'Generated download completed'});}
  turn++;actions.push(action.action);
  reply(res,{role:'assistant',content:null,tool_calls:[{id:'post-'+turn,type:'function',function:{name:'browser',arguments:JSON.stringify(action)}}]});
 }catch(error){serverFailure=error;res.writeHead(500).end();}
});
function pause(ms){return new Promise(resolve=>setTimeout(resolve,ms));}
async function until(f,label){const end=Date.now()+25000;while(Date.now()<end){if(serverFailure)throw serverFailure;const value=await f();if(value)return value;await pause(35);}throw Error('Timed out: '+label);}
(async()=>{
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));base='http://127.0.0.1:'+server.address().port;
 fs.writeFileSync(path.join(data,'.reverie','config.json'),JSON.stringify({models:[{model:'fixture',provider:'openai-chat',base_url:base+'/v1',api_key:'loopback'}],mode:'reverie',active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,api_max_retries:0,security:{permission_level:'full_control',permission_mode:'full_access'}}));
 fs.writeFileSync(path.join(desktop,'desktop-settings.json'),JSON.stringify({projectRoot:project,coreAppRoot:data,ui:{language:'en-US',startupMode:'gui',inspectorOpen:true}}));
 require(path.join(ui,'dist-electron','entry.js'));
 await app.whenReady();
 win=await until(()=>BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Reverie'),'Reverie window');
 const evaluate=source=>win.webContents.executeJavaScript(source,true);
 const rpc=(name,args)=>evaluate('window.reverie.request('+JSON.stringify(name)+','+JSON.stringify(args)+')');
 await until(()=>evaluate("!!document.querySelector('.composer textarea')"),'composer');
 assert.equal(path.resolve((await evaluate('window.reverie.paths()')).kernelPath),binary);
 phase='native download';
 const sessionId=(await rpc('createSession',{projectRoot:project,name:'POST fixture'})).session.id;assert(sessionId);
 await evaluate("window.postApprovals=[];window.reverie.onEvent(m=>{if(m.event?.type==='approval.request')window.postApprovals.push(m.event)});true");
 const running=rpc('runPrompt',{sessionId,projectRoot:project,prompt:'Export the one synthetic record.',noIndex:true});running.catch(()=>{});
 const approval=await until(()=>evaluate("window.postApprovals.find(a=>a.arguments?.action==='download_post')"),'explicit POST approval even with full access');
 assert.equal(post,0);
 assert.equal(approval.arguments.origin,base);assert.equal(approval.arguments.path,download);
 assert.deepEqual(approval.scopes,['once']);
 await assert.rejects(rpc('resolveApproval',{sessionId,approvalId:approval.approval_id,decision:'global'}),/allow once|cannot be saved/i);assert.equal(post,0);
 await rpc('resolveApproval',{sessionId,approvalId:approval.approval_id,decision:'once'});
 const result=await running;
 if(serverFailure)throw serverFailure;
 assert.equal(result.result.output_text,'Generated download completed',JSON.stringify(result));
 assert.equal(post,1);
 checks.push('One explicit approval submits one local form and publishes the exact bytes into the selected workspace');
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,phase,checks,snapshot,actions,post,chromium:process.versions.chrome},null,2));
 console.log(JSON.stringify({passed:true,root,checks}));
})().catch(error=>{const failure={phase,checks,actions,error:String(error.stack||error)};fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify(failure,null,2));console.error(failure);process.exitCode=1;})
.finally(()=>{server.closeAllConnections();server.close();app.exit(process.exitCode||0);});
setTimeout(()=>{fs.writeFileSync(path.join(root,'timeout.json'),JSON.stringify({phase,checks,actions},null,2));app.exit(1);},70000).unref();
