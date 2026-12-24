import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [binary='ReverieCli-rs/target/release/reverie.exe',where='.runtime/rust-3.0/ordinary-frequency']=process.argv.slice(2);
const exe=path.resolve(binary), directory=path.resolve(where);
fs.mkdirSync(directory,{recursive:true});
const root=fs.mkdtempSync(path.join(directory,'case-'));
const project=path.join(root,'project'),app=path.join(root,'app');
for(const d of [project,path.join(app,'.reverie')])fs.mkdirSync(d,{recursive:true});
const system=fs.readFileSync(new URL('../../ReverieCli-rs/crates/core/src/compaction.rs',import.meta.url),'utf8').replaceAll('\r\n','\n');
const compression=system.match(/pub const COMPRESSION_SYSTEM_PROMPT: &str = r#"([\s\S]*?)"#;/)?.[1];
const handoff=system.match(/pub const HANDOFF_SYSTEM_PROMPT: &str = r#"([\s\S]*?)"#;/)?.[1];
assert(compression&&handoff);
const summary='Summary:\n\n1. **Primary Request and Intent:**\n- Preserve the original messages and continue the fixture.\n\n9. **Immediate Next Step and Resume Instructions:**\n- Continue without repeating previously completed work.';
let summaries=0,normal=0,sequence=0,long=false,failure,bridge,dbPath;
const server=http.createServer(async(req,res)=>{
 try{
  const data=[];for await(const c of req)data.push(c);
  const body=JSON.parse(Buffer.concat(data)), first=body.messages[0]?.content;
  assert(!JSON.stringify(body).includes('RV_FREQ_FIXTURE_SECRET'));
  let content;
  if(first===compression||first===handoff){summaries++;assert(!body.tools?.length);content=summary;}
  else{normal++;content=long?'Durable ordinary fixture evidence. '.repeat(80):'verified ordinary reply';}
  res.writeHead(200,{'content-type':'application/json'});
  res.end(JSON.stringify({choices:[{message:{role:'assistant',content},finish_reason:'stop'}]}));
 }catch(e){failure=e;res.destroy();}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie','config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
 models:[{model:'ordinary-frequency-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key:'RV_FREQ_FIXTURE_SECRET'}],
 active_model_source:'standard',active_model_index:0,security:{permission_mode:'normal',permission_level:'read_only'}}));
async function start(){bridge=startBridge(exe,project,app,{NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});await bridge.ready;dbPath=path.join((await rpc('initialize',{},'state')).state.workspace.project_data_dir,'conversations.sqlite3');}
async function rpc(action,args,expected){
 const result=await bridge.request(action,{projectRoot:project,...args},35000);if(failure)throw failure;
 assert.notEqual(result.type,'error',result.error);if(expected)assert.equal(result.type,expected,JSON.stringify(result));return result;
}
async function stop(){await rpc('shutdown',{},'shutdown');assert.equal((await bridge.closed).code,0);bridge=null;}
async function create(name){return (await rpc('createSession',{name},'session.created')).session.id;}
async function policy(sessionId){return (await rpc('getContextUsage',{sessionId},'context.usage')).usage.compaction_policy;}
async function setting(sessionId,key,value){await rpc('setSetting',{sessionId,key,value});}
async function prompt(sessionId,prompt){const response=await rpc('runPrompt',{sessionId,prompt,runId:'freq-'+(++sequence),noIndex:true},'prompt.result');assert.equal(response.result.success,true,response.result.error);}
function snapshot(id){
 const db=new DatabaseSync(path.toNamespacedPath(dbPath),{readOnly:true});
 try{return { rows:db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id),
   cycle:JSON.parse(db.prepare('SELECT metadata FROM conversations WHERE id=?').get(id).metadata).original_assistant_cycle };}
 finally{db.close();}
}
try{
 await start();
 const id=await create('ordinary frequency owner');
 assert.deepEqual(await policy(id),{mode:'tokens',original_assistant_messages:0,threshold:95,boundary_sequence:0});
 long=true;
 for(let i=0;i<5;i++)await prompt(id,'seed '+i);
 assert.equal((await policy(id)).original_assistant_messages,5);
 const shrink=await rpc('compactContext',{sessionId:id,keep_last_messages:4},'context.compacted');
 assert.equal(shrink.compaction.changed,true,JSON.stringify(shrink));
 assert.equal((await policy(id)).original_assistant_messages,0);
 long=false;
 await setting(id,'compaction_message_mode',true);
 await setting(id,'compaction_message_threshold',3);
 const other=await create('ordinary frequency other');
 const previous=summaries;
 for(let i=1;i<=3;i++){
   await prompt(id,'count '+i);
   assert.equal((await policy(id)).original_assistant_messages,i);
   assert.equal(summaries,previous,'automatic compression fired before the next safe response');
 }
 const before=snapshot(id);
 await prompt(id,'after the threshold');
 assert.equal(summaries,previous+1);
 assert.equal((await policy(id)).original_assistant_messages,1);
 assert.equal((await policy(other)).original_assistant_messages,0);
 const after=snapshot(id);
 assert.deepEqual(after.rows.slice(0,before.rows.length),before.rows,'compaction altered original messages');
 await stop();await start();
 assert.deepEqual(snapshot(id),after);
 assert.equal((await policy(id)).original_assistant_messages,1);
 const thin=await create('small N but no removable history');
 await setting(thin,'compaction_message_mode',true);
 await setting(thin,'compaction_message_threshold',1);
 const noProgress=summaries;
 await prompt(thin,'first short message');await prompt(thin,'second short message');
 assert.equal((await policy(thin)).original_assistant_messages,2);
 assert.equal(summaries,noProgress);
 assert.equal(snapshot(thin).cycle,undefined,'failed or empty reduction advanced the cycle');
 await stop();
 fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,defaultThreshold:95,defaultMode:'tokens',verifiedN:3,normal,summaries,immutableOriginals:true,coldRestart:true,sessionIsolation:true,noAdvanceWithoutProgress:true},null,2));
 console.log(JSON.stringify({passed:true,root,normal,summaries}));
}finally{
 if(bridge){bridge.child.stdin.end();await bridge.closed.catch(()=>{});}
 server.closeAllConnections();await new Promise(resolve=>server.close(resolve));
}
