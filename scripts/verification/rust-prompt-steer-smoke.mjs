import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';
const exe=path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie'+(process.platform==='win32'?'.exe':''));
const base=path.resolve(process.argv[3] || '.runtime/rust-3.0/steer-smoke');
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'case-'));
const project=path.join(root,'project'), other=path.join(root,'other'), app=path.join(root,'app');
for(const dir of [project,other,path.join(app,'.reverie')])fs.mkdirSync(dir,{recursive:true});
const prompt='steer baseline start';
const update='steer safely at next boundary \u65b0';
let first, calls=0, providerFailure;
let intro;
const initialized=new Promise(resolve=>{intro=resolve});
const frame=(res,text,finish_reason)=>res.write('data: '+JSON.stringify({choices:[{index:0,delta:{content:text},finish_reason}]})+'\n\n');
const server=http.createServer(async(req,res)=>{
  try {
    const chunks=[];for await(const x of req)chunks.push(x);
    const body=JSON.parse(Buffer.concat(chunks)); calls++;
    const user=body.messages.filter(row=>row.role==='user');
    res.writeHead(200,{'content-type':'text/event-stream'});
    if(calls===1) {
      assert.equal(user.length,1);
      frame(res,'initial partial',null);
      first=res;intro();
      return;
    }
    assert.equal(calls,2,'Unexpected duplicate provider request');
    assert.equal(user.length,2,'Steering did not appear exactly once after the original turn');
    assert(JSON.stringify(user[0]).includes(prompt));
    assert(JSON.stringify(user[1]).includes(update));
    const originalIndex=body.messages.indexOf(user[0]);
    const guideIndex=body.messages.indexOf(user[1]);
    assert(body.messages.slice(originalIndex+1,guideIndex).some(
      message=>message.role==='assistant'&&JSON.stringify(message.content).includes('first completed')
    ),'Guidance reached the provider before the preceding assistant reply completed');
    frame(res,'steering delivered','stop');
    res.end('data: [DONE]\n\n');
  } catch(error){providerFailure=error; res.destroy();}
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({
  models:[{model:'steering-loopback',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key_env:'REVERIE_STEERING_KEY'}],
  active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:true,mode:'reverie',api_max_retries:0,api_timeout:15,
  security:{permission_level:'read_only',permission_mode:'default'}
}));
const openBridge=()=>startBridge(exe,project,app,{REVERIE_STEERING_KEY:'loopback',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
let bridge=openBridge();
async function deadline(p,description){
  let timer;try{return await Promise.race([p,new Promise((_,r)=>{timer=setTimeout(()=>r(new Error(description+' timed out')),6000);})]);}finally{clearTimeout(timer);}
}
try {
  await bridge.ready;
  await bridge.request('initialize');
  const {session}=await bridge.request('createSession',{name:'fixture owner'});
  const {session:foreign}=await bridge.request('createSession',{name:'foreign'});
  const runId='ordinary-steer-loopback';
  const running=bridge.request('runPrompt',{sessionId:session.id,runId,prompt,projectRoot:project,noIndex:true},30000);
  running.catch(()=>{});
  await deadline(initialized,'opening fake provider stream');
  for(const payload of [
    {sessionId:foreign.id,runId,projectRoot:project,prompt:update},
    {sessionId:session.id,runId,projectRoot:other,prompt:update},
    {sessionId:session.id,runId,projectRoot:project,assistantId:'aio',prompt:update},
  ]) assert.equal((await bridge.request('steerPrompt',payload)).type,'error');
  const attachment=await bridge.request('steerPrompt',{
    sessionId:session.id,runId,projectRoot:project,prompt:'must preserve composer draft',
    attachments:[{path:'unused.txt',kind:'file'}],
  });
  assert.equal(attachment.type,'error','Unimplemented attachment steering must not clear the draft');
  assert.equal(calls,1,'A rejected steer must not send another provider request');
  const accepted=await bridge.request('steerPrompt',{sessionId:session.id,runId,projectRoot:project,prompt:update});
  assert.equal(accepted.type,'run.control',accepted.error);
  assert.equal(accepted.state,'waiting');
  assert(typeof accepted.message_id==='string'&&accepted.message_id);
  assert.equal(calls,1,'Steering interrupted or duplicated an in-flight response');
  if(process.argv.includes('--discard-recovered')){
    const active=await bridge.request('discardPendingSteering',{
      projectRoot:project,sessionId:session.id,messageId:accepted.message_id,confirmed:true
    });
    assert.equal(active.type,'error','A running prompt still owns its pending guidance');
    assert.match(active.error,/finish the original run/i,active.error);
  }
  if(process.argv.includes('--crash-after-ack')){
    assert(bridge.child.kill('SIGKILL'), 'Could not terminate the fixture bridge');
    await deadline(bridge.closed,'fixture bridge hard exit');
    await running.catch(()=>{});
    bridge=openBridge();
    await bridge.ready;
    await bridge.request('initialize');
    const own=await bridge.request('getSession',{sessionId:session.id,select:false,projectRoot:project});
    assert.equal(own.type,'session',own.error);
    assert.deepEqual(own.session.pending_steering?.map(({id,run_id,text})=>({id,run_id,text})),[
      {id:accepted.message_id,run_id:runId,text:update}
    ],'An acknowledged unsent guide was not recoverable after a hard exit');
    assert(!own.session.messages.some(m=>m.role==='user'&&JSON.stringify(m).includes(update)));
    const wrong=await bridge.request('getSession',{sessionId:foreign.id,select:false,projectRoot:project});
    assert(!wrong.session.pending_steering?.length,'Unsent text leaked into a different conversation');
    assert.equal(calls,1,'Cold read replayed the guide');
    if(process.argv.includes('--discard-recovered')){
      await bridge.request('recoverConversationRuns',{projectRoot:project});
      const request={projectRoot:project,sessionId:session.id,messageId:accepted.message_id};
      const denied=await bridge.request('discardPendingSteering',{...request,confirmed:false});
      assert.equal(denied.type,'error');
      const foreignDiscard=await bridge.request('discardPendingSteering',{...request,sessionId:foreign.id,confirmed:true});
      assert.equal(foreignDiscard.discarded,false,'foreign conversation must not remove the retained text');
      const done=await bridge.request('discardPendingSteering',{...request,confirmed:true});
      assert.equal(done.type,'steering.discarded',done.error);
      assert.equal(done.discarded,true);
      const again=await bridge.request('discardPendingSteering',{...request,confirmed:true});
      assert.equal(again.discarded,false,'a second discard must not alter the conversation');
      const page=(await bridge.request('getSession',{sessionId:session.id,select:false,projectRoot:project})).session;
      assert(!page.pending_steering?.length);
      assert.equal(page.messages.filter(message=>message.role==='user').length,1);
      assert.equal(calls,1,'discarding caused a model request');
    }

    console.log(JSON.stringify({passed:true,calls,root,hardExit:true}));
  } else {
  frame(first,' first completed','stop');
  first.end('data: [DONE]\n\n');
  const ended=await running;
  if(providerFailure)throw providerFailure;
  assert.equal(ended.result.state,'completed',ended.result.error);
  const page=(await bridge.request('getSession',{sessionId:session.id,select:false,projectRoot:project})).session;
  assert.equal(page.messages.filter(m=>m.role==='user'&&JSON.stringify(m).includes(update)).length,1);
  assert.equal(calls,2);
  const late=await bridge.request('steerPrompt',{sessionId:session.id,runId,projectRoot:project,prompt:'late'});
  assert.equal(late.type,'error');
  console.log(JSON.stringify({passed:true,calls,root}));
  }
} finally {
  server.closeAllConnections();
  await new Promise(resolve=>server.close(resolve));
  try{await bridge.request('shutdown',{},3000);await bridge.closed;}catch{bridge.child.kill();}
}

