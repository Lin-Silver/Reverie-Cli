import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import {spawn, execFileSync} from 'node:child_process';
import {setTimeout as delay} from 'node:timers/promises';

const executable = path.resolve(process.argv[2] || '');
assert(fs.statSync(executable).isFile(), 'Supply the actual packaged desktop executable.');
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/packaged-gui-smoke');
fs.mkdirSync(directory, {recursive:true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const projectRoot = path.join(root, 'project-工作区');
const appRoot = path.join(root, 'application');
const portableRoot = path.join(root, 'portable');
const runtimeRoot = path.join(portableRoot, '.reverie/desktop');
for (const item of [projectRoot, path.join(appRoot,'.reverie'), runtimeRoot]) fs.mkdirSync(item, {recursive:true});
// Keep task isolation inside the fixture rather than its surrounding repository.
fs.writeFileSync(path.join(projectRoot,'.gitignore'),'.reverie/\n');
fs.writeFileSync(path.join(projectRoot,'fixture.txt'),'Independent packaged desktop workspace\n');
for (const args of [['init','--initial-branch=main'],['add','.gitignore','fixture.txt'],['-c','user.name=Reverie verification','-c','user.email=verification@localhost','commit','-m','Independent packaged desktop fixture']]) {
  execFileSync('git',args,{cwd:projectRoot,windowsHide:true,stdio:'ignore'});
}
const prompt = '包内 GUI 原文 😀';
const answer = 'PACKAGED_REPLY 中文 😀';
const requests = [];
const held = new Set();
let serverError;
const server = http.createServer(async (request, response) => {
  try {
    const chunks=[]; for await (const chunk of request) chunks.push(chunk);
    const body=JSON.parse(Buffer.concat(chunks).toString('utf8'));
    assert.equal(request.url, '/v1/chat/completions');
    assert.equal(request.headers.authorization, 'Bearer packaged-fixture-only');
    assert.equal(body.model, 'packaged-fixture');
    const input=body.messages.findLast(message=>message.role==='user').content;
    requests.push(input);
    response.writeHead(200, {'content-type':'text/event-stream'});
    const delta={choices:[{index:0,delta:{content:input==='WAIT'?'PACKAGED_PARTIAL':answer},finish_reason:input==='WAIT'?null:'stop'}]};
    response.write(`data: ${JSON.stringify(delta)}\n\n`);
    if (input==='WAIT') { held.add(response); response.once('close',()=>held.delete(response)); }
    else response.end('data: [DONE]\n\n');
  } catch (error) { serverError=error; response.destroy(error); }
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({models:[{model:'packaged-fixture',profile_id:'packaged-profile',provider:'openai-chat',base_url:`http://127.0.0.1:${server.address().port}/v1`,api_key:'packaged-fixture-only'}],active_model_source:'standard',active_model_index:0,mode:'reverie',auto_index:false,stream_responses:true,security:{permission_mode:'strict',permission_level:'full_control'}}));
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
let child;
let socket;
let output='';
const checks=[];
const pending=new Map();
let sequence=0;
async function cdp(method,params={}) {
  const id=++sequence;
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{pending.delete(id);reject(new Error(`CDP timed out: ${method}`));},20_000);
    pending.set(id,{resolve:value=>{clearTimeout(timer);resolve(value);},reject:error=>{clearTimeout(timer);reject(error);}});
    socket.send(JSON.stringify({id,method,params}));
  });
}
async function evaluate(expression) {
  const result=await cdp('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});
  if(result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
async function wait(expression,description) {
  for(let i=0;i<200;i++) { if(serverError)throw serverError; if(await evaluate(expression))return; await delay(100); }
  throw new Error(description+': '+await evaluate('document.body.innerText.slice(-1200)'));
}
async function send(text) {
  await wait("!document.querySelector('.send-behavior') && document.querySelector('.composer textarea')?.value===''",'Composer did not finish the prior delivery');
  await evaluate("document.querySelector('.composer textarea').focus()");
  await cdp('Input.insertText',{text});
  await wait(`document.querySelector('.composer textarea').value===${JSON.stringify(text)}`,'Native input was not preserved');
  await cdp('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  await cdp('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
}
try {
  const listener=net.createServer(); await new Promise(resolve=>listener.listen(0,'127.0.0.1',resolve));
  const port=listener.address().port; await new Promise(resolve=>listener.close(resolve));
  child=spawn(executable,['--gui','--project',projectRoot,`--remote-debugging-port=${port}`],{cwd:projectRoot,windowsHide:true,env:{...process.env,ELECTRON_RUN_AS_NODE:undefined,PORTABLE_EXECUTABLE_DIR:portableRoot},stdio:['ignore','pipe','pipe']});
  child.stdout.on('data',chunk=>output+=chunk); child.stderr.on('data',chunk=>output+=chunk);
  let launchError; child.once('error',error=>{launchError=error;});
  let target;
  for(let i=0;i<200;i++) {
    if(launchError)throw launchError;
    if(child.exitCode!==null)throw new Error(`Packaged desktop exited before CDP (${child.exitCode})`);
    try { target=(await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(item=>item.type==='page'&&item.url.startsWith('file:')); } catch {}
    if(target)break; await delay(100);
  }
  assert(target,'Packaged renderer did not expose its CDP endpoint.');
  socket=new WebSocket(target.webSocketDebuggerUrl);
  socket.addEventListener('message',event=>{
    const message=JSON.parse(event.data); const callback=pending.get(message.id); if(!callback)return;
    pending.delete(message.id); if(message.error)callback.reject(new Error(JSON.stringify(message.error))); else callback.resolve(message.result);
  });
  await new Promise((resolve,reject)=>{socket.addEventListener('open',resolve,{once:true});socket.addEventListener('error',reject,{once:true});});
  await wait("!!window.reverie && !!document.querySelector('.composer textarea')",'Packaged GUI did not become usable');
  const paths=await evaluate('window.reverie.paths()');
  const state=await evaluate("window.reverie.request('getState',{}).then(r=>r.state)");
  assert.equal(state.core.implementation,'rust'); assert.equal(path.resolve(paths.desktopExecutable),executable);
  assert.equal(path.resolve(paths.projectRoot),projectRoot);
  assert.equal(path.resolve(paths.coreAppRoot),appRoot);
  assert.equal(path.resolve(paths.runtimeRoot),runtimeRoot);
  assert.equal(path.resolve(paths.kernelPath),path.join(path.dirname(executable),process.platform==='win32'?'reverie.exe':'reverie'));
  const kernelSha=createHash('sha256').update(fs.readFileSync(paths.kernelPath)).digest('hex');
  checks.push('Actual packaged renderer, preload and sibling Rust kernel identity');
  await evaluate('window.__packagedEvents=[];window.reverie.onEvent(message=>window.__packagedEvents.push(message.event));true');
  await send(prompt);
  await wait(`document.body.innerText.includes(${JSON.stringify(answer)}) && window.__packagedEvents.some(e=>e?.type==='run.finished'&&e.state==='completed')`,'Packaged response did not finish');
  const sessionId=await evaluate("window.reverie.request('getState',{}).then(r=>r.state.sessions.current_session_id)");
  checks.push('Native composer input, authenticated Provider request and visible Unicode reply');
  await send('WAIT');
  await wait("document.body.innerText.includes('PACKAGED_PARTIAL')",'Packaged partial output was not visible');
  await evaluate(`window.reverie.request('stopPrompt',{projectRoot:${JSON.stringify(projectRoot)},sessionId:${JSON.stringify(sessionId)}})`);
  await wait("window.__packagedEvents.some(e=>e?.type==='run.finished'&&e.state==='cancelled')",'Packaged stop did not finish');
  await wait("document.querySelector('.live-status.stopped')?.textContent==='已停止' && !document.querySelector('.send-behavior')",'Packaged cancellation did not settle to a neutral stopped state');
  const cancellationUi=await evaluate("({status:document.querySelector('.live-status.stopped')?.textContent,errorCount:document.querySelectorAll('.inline-error,.live-status.error').length,failedSession:[...document.querySelectorAll('.session-state')].some(element=>element.textContent==='失败'),partialVisible:document.body.innerText.includes('PACKAGED_PARTIAL'),draft:document.querySelector('.composer textarea').value,typingCount:document.querySelectorAll('.typing').length})");
  assert.equal(cancellationUi.errorCount,0); assert.equal(cancellationUi.failedSession,false);
  assert.equal(cancellationUi.partialVisible,true); assert.equal(cancellationUi.draft,'WAIT'); assert.equal(cancellationUi.typingCount,0);
  checks.push('Neutral stopped UI without failure labels, preserved partial output and original draft');
  const saved=await evaluate(`window.reverie.request('getSession',{sessionId:${JSON.stringify(sessionId)},select:false})`);
  fs.writeFileSync(path.join(root,'session.json'),JSON.stringify(saved,null,2));
  assert.deepEqual(saved.session.messages.filter(message=>message.role==='user').map(message=>message.content),[prompt,'WAIT']);
  assert(saved.session.interrupted_streams.some(stream=>stream.content.includes('PACKAGED_PARTIAL')));
  assert.deepEqual(requests,[prompt,'WAIT']);
  checks.push('Targeted stop and persisted original and interrupted text');
  const screenshot=await cdp('Page.captureScreenshot',{format:'png'});
  fs.writeFileSync(path.join(root,'packaged.png'),Buffer.from(screenshot.data,'base64'));
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,scope:'Actual unpacked GUI and loopback Provider; no installer or external model acceptance',checks,paths,kernel_sha256:kernelSha,requests,cancellationUi},null,2)+'\n');
  console.log(JSON.stringify({passed:true,report:path.join(root,'report.json')}));
} catch(error) {
  fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(error),stack:error.stack,checks,requests},null,2));
  throw error;
} finally {
  socket?.close(); for(const callback of pending.values())callback.reject(new Error('Probe closed.')); pending.clear();
  if(child?.pid&&child.exitCode===null) {
    if(process.platform==='win32') {try{execFileSync('taskkill',['/PID',String(child.pid),'/T','/F'],{windowsHide:true,stdio:'ignore'});}catch{}}
    else child.kill();
  }
  fs.writeFileSync(path.join(root,'desktop.log'),output);
  for(const response of held)response.destroy();server.closeAllConnections(); await new Promise(resolve=>server.close(resolve));
}
