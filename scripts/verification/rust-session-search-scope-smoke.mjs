import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {createHash} from 'node:crypto';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination]=process.argv.slice(2);
assert(binary&&destination);
const exe=path.resolve(binary), output=path.resolve(destination);
fs.mkdirSync(output,{recursive:true});
const root=fs.mkdtempSync(path.join(output,'case-'));
const alpha=path.join(root,'alpha'),beta=path.join(root,'beta'),empty=path.join(root,'empty'),app=path.join(root,'app');
for(const dir of [alpha,beta,empty,path.join(app,'.reverie')])fs.mkdirSync(dir,{recursive:true});
const word='\u68c0\u7d22';let calls=0;
const visible=word+' alpha-only content anchor: "quoted"\npath=C:\\demo; Unicode ÄÖZ, ǅ, ẞ';
const server=http.createServer(async(req,res)=>{
 for await(const chunk of req) { if(chunk.length>1_000_000) throw Error('Unexpected large fixture request'); }
 calls++;
 res.writeHead(200,{'content-type':'application/json'});
 res.end(JSON.stringify({choices:[{message:{role:'assistant',content:'ordinary fixture response'},finish_reason:'stop'}]}));
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
 models:[{model:'search-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key:'fixture-only'}],
 active_model_source:'standard',active_model_index:0,security:{permission_level:'read_only',permission_mode:'normal'}}));
const open=project=>startBridge(exe,project,app,{NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
async function close(bridge){try{await bridge.request('shutdown',{},3000);await bridge.closed;}catch{bridge.child.kill();await bridge.closed.catch(()=>{});}}
async function seed(project,name,text){
 const bridge=open(project);
 try{
  await bridge.ready;await bridge.request('initialize');
  const created=await bridge.request('createSession',{name,projectRoot:project});
  assert.equal(created.type,'session.created',created.error);
  const run=await bridge.request('runPrompt',{sessionId:created.session.id,projectRoot:project,prompt:text,noIndex:true});
  assert.equal(run.result?.success,true,run.error||run.result?.error);
  return created.session.id;
 }finally{await close(bridge);}
}
let foreground;
try{
 const x=await seed(alpha,'alpha same phrase',visible);
 const y=await seed(beta,'beta same phrase',word+' beta-only');
 foreground=open(alpha);await foreground.ready;await foreground.request('initialize');
 await foreground.request('getSession',{sessionId:x,projectRoot:alpha});
 const before=(await foreground.request('getState')).state;
 const storage=path.join(app,'.reverie','projects'),dirs=fs.readdirSync(storage).sort();
 const found=await foreground.request('searchSessions',{projectRoot:beta,query:word,limit:20});
 assert.equal(found.type,'session.search',found.error);
 assert.deepEqual(found.results.map(r=>r.session_id),[y]);
 assert.match(found.results[0].preview,/beta-only/);
 const after=(await foreground.request('getState')).state;
 assert.equal(after.workspace.project_root,before.workspace.project_root,'A delayed read switched the selected project');
 assert.equal(after.sessions.current_session_id,x,'A delayed read switched the selected conversation');
 const zero=await foreground.request('searchSessions',{projectRoot:empty,query:word});
 assert.equal(zero.type,'session.search',zero.error);assert.deepEqual(zero.results,[]);
 assert.deepEqual(fs.readdirSync(storage).sort(),dirs,'A read-only search allocated storage for an unused project');
 assert.equal((await foreground.request('getState')).state.workspace.project_root,before.workspace.project_root);
 const alphaRead=await foreground.request('searchSessions',{query:'alpha-only',limit:20});
 assert.deepEqual(alphaRead.results.map(r=>r.session_id),[x]);
 const literalChecks={};
 for(const [label,query,limit,offset] of [
  ['longMetadata','role',20,0],
  ['shortMetadata','ro',20,0],
  ['visibleLimit','content',1,0],
  ['visibleOffset','content',1,1],
  ['escapedLiteral','"quoted"\npath=C:\\demo',10,0],
  ['asciiCase','CONTENT ANCHOR',10,0],
  ['unicodeShortCase','äö',10,0],
  ['unicodeMixedCase','äÖ',10,0],
  ['unicodeTitleCase','ǆ',10,0],
  ['unicodeCapitalSharpS','ß',10,0],
 ]){
  const result=await foreground.request('searchSessions',{projectRoot:alpha,query,limit,offset});
  assert.equal(result.type,'session.search',result.error);
  literalChecks[label]=result.results.map(row=>({sameOwner:row.session_id===x,preview:row.preview}));
 }
 console.log(JSON.stringify({root,literalChecks}));
 assert.deepEqual(literalChecks,{
  longMetadata:[],
  shortMetadata:[],
  visibleLimit:[{sameOwner:true,preview:visible}],
  visibleOffset:[],
  escapedLiteral:[{sameOwner:true,preview:visible}],
  asciiCase:[{sameOwner:true,preview:visible}],
  unicodeShortCase:[{sameOwner:true,preview:visible}],
  unicodeMixedCase:[{sameOwner:true,preview:visible}],
  unicodeTitleCase:[{sameOwner:true,preview:visible}],
  unicodeCapitalSharpS:[{sameOwner:true,preview:visible}],
 },'Session search must filter visible text before pagination');

 // Fixture-only bulk ledger. Exercise the real SDK cap without model calls.
 const projectData=fs.realpathSync(before.workspace.project_data_dir);
 assert(projectData.startsWith(fs.realpathSync(storage)+path.sep),'Expected only synthetic project storage');
 const db=new DatabaseSync(path.toNamespacedPath(path.join(projectData,'conversations.sqlite3')));
 let seeded;
 try{
  const bulk='budgetcheck visible sample';
  const payload=JSON.stringify({role:'user',content:bulk});
  const digest=createHash('sha256').update(payload).digest('hex');
  const inserted=db.prepare(
   'WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i<50001) '+
   'INSERT INTO messages(session_id,sequence,id,payload,digest) '+
   "SELECT ?,1000+i,printf('budget-row-%05d',i),?,? FROM ids"
  ).run(x,payload,digest);
  seeded=inserted.changes;
  assert.equal(seeded,50001);
  const lastAllowed=await foreground.request('searchSessions',{query:'budgetcheck',offset:49999,limit:1},90000);
  assert.equal(lastAllowed.type,'session.search',lastAllowed.error);
  assert.deepEqual(lastAllowed.results.map(row=>row.preview),[bulk]);
  const overLimit=await foreground.request('searchSessions',{query:'budgetcheck',offset:49999,limit:2},90000);
  assert.equal(overLimit.type,'error','Oversized candidate window must not masquerade as a partial page');
  assert.match(overLimit.error,/too broad/i);
  assert(!overLimit.results);
 }finally{db.close();}
 assert.equal((await foreground.request('getState')).state.sessions.current_session_id,x);
 assert.equal(calls,2,'search made a model call');
 console.log(JSON.stringify({passed:true,root,calls,seeded,sameSelectedProject:true,scopedSearch:true}));
}finally{
 if(foreground)await close(foreground);
 server.closeAllConnections();await new Promise(resolve=>server.close(resolve));
}
