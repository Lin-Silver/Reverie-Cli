import assert from "node:assert/strict";
import { once } from "node:events";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { startBridge } from "./rust-bridge-client.mjs";

const executable=path.resolve(process.argv[2]||"ReverieCli-rs/target/release/reverie"+(process.platform==="win32"?".exe":""));
const root=fs.mkdtempSync(path.join(os.tmpdir(),"reverie-pause-"));
const project=path.join(root,"project"),application=path.join(root,"application");
fs.mkdirSync(project); fs.mkdirSync(path.join(application,".reverie"),{recursive:true});
const prompt="pause-resume-loopback-fixture";
const latch=()=>{let resolve; const promise=new Promise(r=>{resolve=r}); return {promise,resolve}};
const streamed=latch(), disconnected=latch();
const deadline=async(p,label)=>{let timer;try{return await Promise.race([p,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error(label+" timed out")),8000)})])}finally{clearTimeout(timer)}};
let modelRequests=0,requestError;
const server=http.createServer(async(req,res)=>{
  try{
    const chunks=[];for await(const c of req)chunks.push(c);
    const body=JSON.parse(Buffer.concat(chunks));
    assert.equal(req.method,"POST");
    assert.equal(req.url,"/v1/chat/completions");
    assert.equal(body.stream,true);
    assert.ok(body.messages.some(m=>m.role==="user"&&JSON.stringify(m).includes(prompt)));
    modelRequests+=1;
    res.writeHead(200,{"content-type":"text/event-stream"});
    if(modelRequests===1){
      res.on("close",()=>disconnected.resolve({at:performance.now(),complete:res.writableFinished}));
      res.write("data: "+JSON.stringify({choices:[{index:0,delta:{content:"partial before pause"},finish_reason:null}]})+"\n\n");
      streamed.resolve();
      return;
    }
    assert.equal(modelRequests,2,"pause must not trigger an automatic retry");
    res.end("data: "+JSON.stringify({choices:[{index:0,delta:{content:"resumed reply"},finish_reason:"stop"}]})+"\n\ndata: [DONE]\n\n");
  }catch(e){requestError=e;res.destroy()}
});
server.listen(0,"127.0.0.1");await once(server,"listening");
fs.writeFileSync(path.join(application,".reverie","config.json"),JSON.stringify({
  models:[{model:"loopback-pause-fixture",provider:"openai-chat",profile_id:"loopback",base_url:"http://127.0.0.1:"+server.address().port+"/v1",api_key_env:"REVERIE_PAUSE_FIXTURE_KEY"}],
  active_model_source:"standard",active_model_index:0,auto_index:false,stream_responses:true,mode:"reverie",api_max_retries:2,api_timeout:30,
  security:{permission_level:"read_only",permission_mode:"default"}
}));
let bridge;
try{
  bridge=startBridge(executable,project,application,{REVERIE_PAUSE_FIXTURE_KEY:"loopback-test-only",NO_PROXY:"127.0.0.1,localhost"});
  await bridge.ready;
  const request=async(action,payload={})=>{
    const result=await bridge.request(action,{projectRoot:project,...payload});
    if(requestError)throw requestError;
    assert.notEqual(result.type,"error",result.error);
    return result;
  };
  await request("initialize");
  const sessionId=(await request("createSession",{name:"Pause fixture"})).session.id;
  const running=request("runPrompt",{sessionId,runId:"fixture-first",prompt});running.catch(()=>{});
  await deadline(streamed.promise,"first SSE frame");
  const clicked=performance.now();
  const stop=await request("stopPrompt",{sessionId,runId:"fixture-first",retainForResume:true});
  assert.equal(stop.state,"stopping");
  const [closed,ended]=await Promise.all([deadline(disconnected.promise,"provider disconnect"),running]);
  assert.equal(closed.complete,false,"the client must close a still-open response");
  assert.equal(ended.result.state,"interrupted");
  assert.equal(modelRequests,1);
  const resumed=await request("resumePrompt",{sessionId,runId:"fixture-resumed"});
  assert.equal(resumed.result.state,"completed",resumed.result.error);
  assert.match(resumed.result.output_text,/resumed reply/);
  const session=(await request("getSession",{sessionId,select:false})).session;
  assert.equal(session.messages.filter(m=>m.role==="user"&&JSON.stringify(m).includes(prompt)).length,1);
  assert.equal(modelRequests,2);
  if(requestError)throw requestError;
  console.log(JSON.stringify({providerDisconnectedMs:Math.round(closed.at-clicked),interrupted:true,resumed:true,modelRequests,userMessages:1}));
}finally{
  server.closeAllConnections();
  await new Promise(resolve=>server.close(resolve));
  if(bridge?.child.exitCode===null){await bridge.request("shutdown").catch(()=>{});await bridge.closed.catch(()=>{})}
}
