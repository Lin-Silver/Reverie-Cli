import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,directory]=process.argv.slice(2);
assert(binary&&directory);
const exe=path.resolve(binary), base=path.resolve(directory);
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'case-'));
const project=path.join(root,'project'),app=path.join(root,'app');
for(const dir of [project,path.join(app,'.reverie')])fs.mkdirSync(dir,{recursive:true});
const artifact=path.join(project,'one-approved-fixture.txt'), text='one explicitly approved fixture write';
const guide='apply this after the pending file approval completes',runId='guide-while-approval',toolId='one-approved-write';
let requests=0,seenGuide=0,preApproval=0,failure,approveStarted=false,firstWriteTime,providerMessages=[];
const server=http.createServer(async(req,res)=>{
 try{
   const chunks=[];for await(const c of req)chunks.push(c);
   const body=JSON.parse(Buffer.concat(chunks)),messages=body.messages;
   requests++;
   const guidance=messages.filter(m=>m.role==='user'&&JSON.stringify(m.content).includes(guide));
   const completed=messages.filter(m=>{
     if(m.role!=='tool'||m.tool_call_id!==toolId) return false;
     try{return JSON.parse(m.content).success===true;}catch{return false;}
   });
   let response;
   if(requests===1){
     assert.equal(guidance.length,0);
     response={role:'assistant',content:null,tool_calls:[{id:toolId,type:'function',function:{name:'create_file',arguments:JSON.stringify({path:'one-approved-fixture.txt',content:text})}}]};
   }else if(!completed.length){
     assert.equal(guidance.length,0,'Guidance reached the provider before a pending tool completed');
     assert(!fs.existsSync(artifact),'Tool wrote before approval');
     preApproval++;
     response={role:'assistant',content:'Waiting for the approved operation.'};
   }else{
     assert(approveStarted,'Method ran without explicit approval');
     assert.equal(completed.length,1,'Completed tool result was repeated');
     assert.equal(fs.readFileSync(artifact,'utf8'),text);
     firstWriteTime??=fs.statSync(artifact,{bigint:true}).mtimeNs;
     assert.equal(guidance.length,1,'Accepted guide was not delivered exactly once after tool completion');
     assert(messages.indexOf(completed[0])<messages.indexOf(guidance[0]),'The guide preceded the completed tool result');
     seenGuide++;
     providerMessages=messages.filter(m=>['user','assistant','tool'].includes(m.role)).map(m=>[m.role,m.tool_call_id||null]);
     response={role:'assistant',content:'Both the earlier tool and follow-up are complete.'};
   }
   res.writeHead(200,{'content-type':'application/json'});
   res.end(JSON.stringify({choices:[{message:response,finish_reason:response.tool_calls?'tool_calls':'stop'}]}));
 }catch(error){failure=error;res.destroy(error);}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({
 models:[{model:'approval-steering-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key_env:'RV_APPROVAL_GUIDE_FIXTURE'}],
 active_model_source:'standard',active_model_index:0,mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
 security:{permission_mode:'strict',permission_level:'full_control',strict_allow_read_only:false}
}));
const bridge=startBridge(exe,project,app,{NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',RV_APPROVAL_GUIDE_FIXTURE:'fixture-only'});
async function approval(){
 for(let n=0;n<240;n++){
  if(failure)throw failure;
  const event=bridge.events.map(x=>x.event).find(x=>x?.type==='approval.request'&&x.run_id===runId);
  if(event)return event;
  await sleep(40);
 }
 throw Error('Approval did not arrive for the synthetic tool');
}
try{
 await bridge.ready;await bridge.request('initialize');
 const created=await bridge.request('createSession',{projectRoot:project,name:'approval boundary fixture'});
 assert.equal(created.type,'session.created',created.error);
 const sessionId=created.session.id;
 const pending=bridge.request('runPrompt',{projectRoot:project,sessionId,runId,prompt:'Write the fixture once.',noIndex:true},35000);
 pending.catch(()=>{});
 const request=await approval();
 const state=(await bridge.request('listConversationRuns',{projectRoot:project,sessionId})).runs;
 assert.equal(state.find(run=>run.id===runId)?.state,'waiting_user');

 const received=await bridge.request('steerPrompt',{projectRoot:project,sessionId,runId,prompt:guide});
 assert.equal(received.type,'run.control',received.error);
 assert.equal(received.state,'waiting');
 assert(!fs.existsSync(artifact));
 assert.equal(seenGuide,0);
 approveStarted=true;
 const approved=await bridge.request('resolveApproval',{projectRoot:project,sessionId,runId,approvalId:request.approval_id,decision:'once'});
 assert.equal(approved.type,'approval.resolved',approved.error);
 const result=await pending;if(failure)throw failure;
 assert.equal(result.result?.state,'completed',result.error||result.result?.error);
 assert.equal(seenGuide,1);
 assert.equal(fs.statSync(artifact,{bigint:true}).mtimeNs,firstWriteTime,'Approved fixture file was rewritten');
 const saved=await bridge.request('getSession',{projectRoot:project,sessionId,select:false});
 assert.equal(saved.session.messages.filter(m=>m.role==='user'&&m.content===guide).length,1);
 assert(!saved.session.pending_steering?.length);
 const report={passed:true,requests,guideRequests:seenGuide,preApproval,exactlyOneFixtureWrite:true,providerMessages};
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2));
 console.log(JSON.stringify({...report,root}));
}finally{
 try{await bridge.request('shutdown',{},3000);await bridge.closed;}catch{bridge.child.kill();await bridge.closed.catch(()=>{});}
 server.closeAllConnections();await new Promise(resolve=>server.close(resolve));
}
