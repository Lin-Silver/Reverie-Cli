import assert from 'node:assert/strict';import fs from 'node:fs';import path from 'node:path';import http from 'node:http';import {createHash} from 'node:crypto';import {deflateSync} from 'node:zlib';import {once} from 'node:events';import {startBridge} from './rust-bridge-client.mjs';
const [exe,baseOut]=process.argv.slice(2);
assert(exe&&baseOut,'Usage: node rust-media-generation-stop-smoke.mjs <exe> <test output directory>');
fs.mkdirSync(baseOut,{recursive:true});
const root=fs.mkdtempSync(path.join(baseOut,'generated-cancel-'));
const project=path.join(root,'project'),app=path.join(root,'app');
for(const p of [project,path.join(app,'.reverie')])fs.mkdirSync(p,{recursive:true});
const sha=b=>createHash('sha256').update(b).digest('hex');const u32=x=>{const a=Buffer.alloc(4);a.writeUInt32BE(x>>>0);return a;};
const crc=b=>{let x=-1;for(const a of b){x^=a;for(let i=0;i<8;i++)x=(x>>>1)^((x&1)?0xedb88320:0);}return(x^-1)>>>0;};
function chunk(name,bytes){const payload=Buffer.concat([Buffer.from(name),bytes]);return Buffer.concat([u32(bytes.length),payload,u32(crc(payload))]);}
const png=Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),chunk('IHDR',Buffer.concat([u32(1),u32(1),Buffer.from([8,2,0,0,0])])),chunk('IDAT',deflateSync(Buffer.from([0,32,72,192]))),chunk('IEND',Buffer.alloc(0))]);
let stage,bridge,failure;const traffic=[];
const server=http.createServer(async(req,res)=>{
 try{
  const parts=[];for await(const b of req)parts.push(b);const body=JSON.parse(Buffer.concat(parts));
  const row={stage:stage.name,url:req.url};traffic.push(row);
  const send=body=>{res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify(body));};
  if(req.url==='/model/v1/chat/completions'){
   if(body.messages.at(-1).role==='tool'){
    const content=body.messages.at(-1).content;
    const saved=JSON.parse(content);
    assert.equal(saved.success,true);assert(!content.includes('b64_json'));assert(!content.includes(png.toString('base64')));
    assert.equal(saved.data.media.status,'completed');stage.artifact=saved.data.media.artifacts[0];assert(stage.artifact);
    return send({choices:[{message:{role:'assistant',content:'LOCAL_ARTIFACT_COMPLETE'},finish_reason:'stop'}]});
   }
   assert(body.tools.some(x=>x.function.name==='text_to_image'));
   return send({choices:[{message:{role:'assistant',content:null,tool_calls:[{id:'controlled-image',type:'function',function:{name:'text_to_image',arguments:JSON.stringify({prompt:'A single blue dot, test bytes only',output_path:'artifacts',n:1})}}]},finish_reason:'tool_calls'}]});
  }
  assert.equal(req.url,'/image/v1/images/generations');assert.equal(body.model,'local-fixture-image');
  if(stage.name==='cancelled'){
   stage.waiting=true;res.once('close',()=>{stage.closed=true;stage.closedMs=performance.now();});return;
  }
  send({data:[{b64_json:png.toString('base64')}]});
 }catch(e){failure=e;res.destroy();}
});
server.listen(0,'127.0.0.1');await once(server,'listening');const base='http://127.0.0.1:'+server.address().port;
fs.writeFileSync(path.join(app,'.reverie','config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,models:[{model:'controlled-chat',profile_id:'fixture',provider:'openai-chat',base_url:base+'/model/v1',api_key:'SYNTHETIC_ONLY'}],active_model_source:'standard',active_model_index:0,text_to_image:{enabled:true,base_url:base+'/image/v1',api_key:'SYNTHETIC_ONLY',default_model:'local-fixture-image'},security:{permission_level:'workspace_write',permission_mode:'full_access'}}));
const env={HTTP_PROXY:'http://127.0.0.1:1',HTTPS_PROXY:'http://127.0.0.1:1',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'};
const wait=async(test)=>{for(let i=0;i<700;i++){if(failure)throw failure;if(test())return;await new Promise(r=>setTimeout(r,20));}throw Error('Expected fixture event did not occur: '+stage?.name);};
try{
 bridge=startBridge(exe,project,app,env);await bridge.ready;
 const s1=await bridge.request('createSession',{name:'Cancel local image'});assert.equal(s1.type,'session.created');
 stage={name:'cancelled'};const promise=bridge.request('runPrompt',{sessionId:s1.session.id,runId:'media-cancel',prompt:'Request local image fixture.',noIndex:true,stream:false},60000);
 await wait(()=>stage.waiting);const stopAt=performance.now();
 const stop=await bridge.request('stopPrompt',{sessionId:s1.session.id,runId:'media-cancel'});assert.equal(stop.type,'run.control');
 const cancelled=await promise;assert.equal(cancelled.result.state,'cancelled',JSON.stringify(cancelled));await wait(()=>stage.closed);
 assert.equal(fs.existsSync(path.join(project,'artifacts')),false);const cancelledInfo={...stage,stop_to_socket_close_ms:stage.closedMs-stopAt};
 const s2=await bridge.request('createSession',{name:'Complete local image'});assert.equal(s2.type,'session.created');
 stage={name:'completed'};
 const done=await bridge.request('runPrompt',{sessionId:s2.session.id,runId:'media-complete',prompt:'Request local image fixture once.',noIndex:true,stream:false},60000);
 assert.ifError(failure);assert.equal(done.result.success,true,JSON.stringify(done));assert(stage.artifact);assert.equal(sha(fs.readFileSync(stage.artifact.path)),sha(png));
 assert.equal(traffic.filter(x=>x.url.includes('images/generations')).length,2);
 await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
 const report={passed:true,traffic,cancelled:cancelledInfo,completed:{sha256:sha(png),bytes:png.length},note:'Actual native SDK and HTTP with generated synthetic PNG response; no real provider.'};
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify({root,report}));
}catch(e){fs.writeFileSync(path.join(root,'failed.json'),JSON.stringify({stage,traffic,error:String(e.stack||e),provider:failure?.message}));throw e;}
finally{if(bridge?.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}server.closeAllConnections();await new Promise(r=>server.close(r));}
