import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const exe=path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie'+(process.platform==='win32'?'.exe':''));
const base=path.resolve(process.argv[3] || '.runtime/rust-3.0/file-changes-smoke');
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'case-'));
const project=path.join(root,'project'), other=path.join(root,'other'), app=path.join(root,'app');
for(const dir of [project,other,path.join(app,'.reverie')])fs.mkdirSync(dir,{recursive:true});
const inputs=new Map();
let traffic=0, serverFailure, bridge;
const server=http.createServer(async(req,res)=>{
  try {
    traffic++;
    const chunks=[]; for await(const part of req)chunks.push(part);
    const body=JSON.parse(Buffer.concat(chunks));
    const tail=body.messages.at(-1);
    const user=body.messages.findLast(message=>message.role==='user');
    const key=typeof user.content==='string'?user.content:user.content.find(item=>item.type==='text').text;
    assert(inputs.has(key),'Unexpected fake provider request');
    const stop=tail.role==='tool';
    const call={id:'call-'+key,type:'function',function:{name:'create_file',arguments:JSON.stringify(inputs.get(key))}};
    res.writeHead(200,{'content-type':'application/json'});
    res.end(JSON.stringify({choices:[{message:stop?{role:'assistant',content:'Fixture complete'}:{role:'assistant',content:null,tool_calls:[call]},finish_reason:stop?'stop':'tool_calls'}],usage:{prompt_tokens:3,completion_tokens:2}}));
  } catch(error) { serverFailure=error; res.writeHead(500); res.end(); }
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
const checks=[];
try {
  const config={models:[{model:'file-changes-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key_env:'REVERIE_FILE_CHANGE_FIXTURE_KEY'}],
    active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,mode:'reverie',
    api_max_retries:0,api_timeout:10,security:{permission_level:'full_control',permission_mode:'default'}};
  fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify(config));
  async function open() {
    bridge=startBridge(exe,project,app,{REVERIE_FILE_CHANGE_FIXTURE_KEY:'loopback',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
    await bridge.ready;
    await call('initialize');
  }
  async function call(action,payload={}) {
    const reply=await bridge.request(action,{projectRoot:project,...payload},30_000);
    if(serverFailure)throw serverFailure;
    assert.notEqual(reply.type,'error',reply.error);
    return reply;
  }
  async function close() {
    await call('shutdown');
    assert.equal((await bridge.closed).code,0);
    bridge=null;
  }
  const create=async name=>(await call('createSession',{name})).session.id;
  const changes=async sessionId=>{
    const reply=await call('getFileChanges',{sessionId});
    assert.equal(reply.type,'file.changes');
    assert.equal(reply.session_id,sessionId);
    return reply.changes;
  };
  async function edit(sessionId,id,file,content) {
    inputs.set(id,{path:file,content,overwrite:true});
    const result=await call('runPrompt',{sessionId,runId:id,prompt:id,noIndex:true});
    assert.equal(result.result.success,true,JSON.stringify(result.result));
    assert.equal(fs.readFileSync(path.join(project,file),'utf8'),content);
  }
  await open();
  const owner=await create('owner');
  assert.deepEqual(await changes(owner),[]);
  assert(!fs.existsSync(path.join(app,'.reverie/recovery')),'Empty inspection wrote a ledger');
  checks.push('Empty session shows no changes and creates no ledger');
  const original='alpha\r\nkeep\r\nbefore';
  const final='omega\r\nkeep\r\n++\u65b0';
  fs.writeFileSync(path.join(project,'tracked.txt'),original);
  fs.writeFileSync(path.join(project,'binary.dat'),Buffer.from([255,0,1]));
  await edit(owner,'change-one','tracked.txt','intermediate');
  await edit(owner,'change-two','tracked.txt',final);
  await edit(owner,'change-new','created.txt','new fixture');
  await edit(owner,'change-binary','binary.dat','now text');
  await edit(owner,'change-sensitive','key-preview.txt','-----BEGIN PRIVATE KEY-----\nSYNTHETIC NOT A REAL SECRET\n');
  const fromOwner=await changes(owner);
  const tracked=fromOwner.find(row=>row.path==='tracked.txt');
  assert(tracked,JSON.stringify(fromOwner.map(row=>({path:row.path,operation:row.operation}))));
  assert.equal(tracked.operation,'modify');
  assert.deepEqual([tracked.additions,tracked.deletions],[2,2]);
  assert(tracked.diff.includes('+++\u65b0'));
  assert(!tracked.diff.includes('intermediate'));
  assert.equal(fromOwner.find(row=>row.path==='created.txt').operation,'create');
  assert(fromOwner.find(row=>row.path==='binary.dat').unavailable);
  assert(fromOwner.find(row=>row.path==='key-preview.txt').unavailable);
  assert(!JSON.stringify(fromOwner).includes('SYNTHETIC NOT A REAL SECRET'));
  checks.push('Tracked file history folds edits and distinguishes new file, binary and suppressed private material');
  // The two changed regions are separated by hundreds of unchanged lines.
  // Both versions are small enough to preview; only the work matrix is large.
  const sparse=await create('sparse history');
  const longBefore=Array.from({length:900},(_,i)=>'fixture row '+(i+1));
  const longAfter=longBefore.slice();
  longAfter.splice(700,1,'末尾编辑');
  longAfter.splice(100,1,'首处修改','新增一行');
  fs.writeFileSync(path.join(project,'sparse.txt'),longBefore.join('\n')+'\n');
  await edit(sparse,'sparse-two-regions','sparse.txt',longAfter.join('\n')+'\n');
  const sparseChanges=await changes(sparse);
  assert.equal(sparseChanges.length,1);
  const sparseChange=sparseChanges[0];
  assert.equal(sparseChange.unavailable,false,'small separated changes lost the entire preview');
  assert.equal(sparseChange.truncated,false);
  assert.deepEqual([sparseChange.additions,sparseChange.deletions],[3,2]);
  assert.match(sparseChange.diff,/^@@ -101,1 \+101,2 @@$/m);
  assert.match(sparseChange.diff,/^@@ -701,1 \+702,1 @@$/m);
  assert.match(sparseChange.diff,/^-fixture row 101\n\+首处修改\n\+新增一行$/m);
  assert.match(sparseChange.diff,/^-fixture row 701\n\+末尾编辑$/m);
  assert(!sparseChange.diff.includes('fixture row 400'),'unchanged middle took up preview budget');
  checks.push('Separated small edits in a long file keep exact UTF-8 previews and shifted hunk coordinates');
  const foreign=await create('another conversation');
  await edit(foreign,'other-change','tracked.txt','another session');
  const current=await changes(foreign);
  assert.equal(current.length,1);
  assert(current[0].diff.includes('another session'));
  fs.writeFileSync(path.join(project,'tracked.txt'),'external live change');
  assert.deepEqual(await changes(owner),fromOwner);
  assert.equal(fs.readFileSync(path.join(project,'tracked.txt'),'utf8'),'external live change');
  const beforeCross=fs.readdirSync(path.join(app,'.reverie/projects')).sort();
  const cross=await bridge.request('getFileChanges',{projectRoot:other,sessionId:owner});
  assert.equal(cross.type,'error');
  assert(!JSON.stringify(cross).includes('omega'));
  assert.deepEqual(fs.readdirSync(path.join(app,'.reverie/projects')).sort(),beforeCross,'failed inspection claimed project storage');
  const observed=await bridge.request('getState');
  assert.equal(path.basename(observed.state.workspace.project_root),'project','failed inspection changed the active workspace');
  const sibling=(await call('createSession',{projectRoot:other,name:'existing sibling'})).session.id;
  await call('initialize');
  const siblingChanges=await bridge.request('getFileChanges',{projectRoot:other,sessionId:sibling});
  assert.equal(siblingChanges.type,'file.changes');
  assert.deepEqual(siblingChanges.changes,[]);
  assert.equal(path.basename((await bridge.request('getState')).state.workspace.project_root),'project','successful inspection changed the active workspace');
  checks.push('Same-path writes in another session and untracked live changes never enter original history');
  const requests=traffic;
  await close();
  await open();
  assert.deepEqual(await changes(owner),fromOwner);
  assert.deepEqual(await changes(sparse),sparseChanges);
  assert.equal(traffic,requests);
  checks.push('Cold restart reads identical previews without invoking the fake provider or rewriting live files');
  await close();
  const report={passed:true,checks,localRequests:traffic};
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2));
  console.log(JSON.stringify({root,...report}));
} finally {
  if(bridge){bridge.child.kill();await bridge.closed.catch(()=>{});}
  server.closeAllConnections();
  await new Promise(resolve=>server.close(resolve));
}

