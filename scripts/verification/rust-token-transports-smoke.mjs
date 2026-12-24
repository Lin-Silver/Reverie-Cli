import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exe,base]=process.argv.slice(2).map(x=>path.resolve(x));
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'usage-')),app=path.join(root,'app'),project=path.join(root,'project');
for(const dir of [path.join(app,'.reverie'),project])fs.mkdirSync(dir,{recursive:true});
const transports=['openai-chat','openai-responses','anthropic','gemini'];
const text='done';
const replies=[
 {choices:[{message:{role:'assistant',content:text},finish_reason:'stop'}],usage:{prompt_tokens:10,completion_tokens:4,total_tokens:14,prompt_tokens_details:{cached_tokens:3}}},
 {type:'response',status:'completed',output:[{type:'message',id:'message',role:'assistant',status:'completed',content:[{type:'output_text',text,annotations:[]}]}],usage:{input_tokens:10,output_tokens:4,total_tokens:14,input_tokens_details:{cached_tokens:3},output_tokens_details:{reasoning_tokens:1}}},
 {type:'message',role:'assistant',stop_reason:'end_turn',content:[{type:'text',text}],usage:{input_tokens:5,cache_read_input_tokens:3,cache_creation_input_tokens:2,output_tokens:4}},
 {candidates:[{content:{role:'model',parts:[{text}]},finishReason:'STOP'}],usageMetadata:{promptTokenCount:10,cachedContentTokenCount:3,candidatesTokenCount:3,thoughtsTokenCount:1,totalTokenCount:14}},
];
let active=0,started;
const requests=[],exits=[],runs=[];
const server=http.createServer(async(req,res)=>{
 for await(const chunk of req){}
 requests.push({active,path:req.url.split('?')[0]});
 if(active==='stop'){started();return;}
 res.setHeader('content-type','application/json');
 if(active==='error'){res.writeHead(400);res.end(JSON.stringify({error:{message:'synthetic failure'}}));return;}
 res.end(JSON.stringify(active==='empty'?{...replies[0],usage:null}:replies[active]));
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const url='http://127.0.0.1:'+server.address().port;
const models=transports.map((provider,i)=>({model:'usage-'+i,provider,profile_id:provider,base_url:provider==='gemini'?url:url+'/v1',api_key_env:'REVERIE_USAGE_TEST_KEY',max_tokens:256,max_context_tokens:32000}));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({models,active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,api_max_retries:0}));
let bridge;
async function ask(action,payload={}){
 const result=await bridge.request(action,payload,60000);
 assert.notEqual(result.type,'error',result.error);
 return result;
}
async function open(){
 bridge=startBridge(exe,project,app,{REVERIE_USAGE_TEST_KEY:'fixture-only',NO_PROXY:'127.0.0.1,localhost'});
 await bridge.ready;return (await ask('initialize')).state.workspace.project_data_dir;
}
async function close(){
 await ask('shutdown');bridge.child.stdin.end();
 const exit=await bridge.closed;exits.push({pid:bridge.child.pid,...exit});bridge=null;
 assert.equal(exit.code,0,exit.stderr);assert.equal(exit.signal,null);
}
try{
 const dir=await open();
 for(const test of [0,1,2,3,'empty','error','stop']){
   active=test;
   const model=models[test]??models[0];
   const sessionId=(await ask('createSession',{name:'usage '+test})).session.id;
   await ask('selectModel',{sessionId,source:'standard',modelId:model.model,profileId:model.profile_id});
   const runId='usage-'+test;
   const posted=new Promise(resolve=>{started=resolve;});
   const pending=ask('runPrompt',{sessionId,runId,prompt:'count',noIndex:true});
   if(test==='stop'){
     await Promise.race([posted,pending.then(()=>{throw Error('Stopped before transmission');})]);
     await ask('stopPrompt',{runId});
   }
   const result=await pending;
   runs.push({sessionId,runId,state:result.result.state,usage:result.events.filter(x=>x.event?.type==='model.usage').map(x=>x.event.usage)});
   assert.equal(result.result.state,test==='stop'?'cancelled':test==='error'?'failed':'completed',JSON.stringify(result.result.error));
 }
 await close();
 const db=new DatabaseSync(path.toNamespacedPath(path.join(dir,'conversations.sqlite3')),{readOnly:true});
 const rows=db.prepare('SELECT run_id,session_id,iteration,total_tokens FROM native_chat_usage ORDER BY run_id').all();
 const provenance=db.prepare('SELECT source FROM native_chat_total_source ORDER BY run_id').all();
 assert.deepEqual(provenance.map(row=>row.source),['api','api','derived','api']);
 assert.deepEqual(db.prepare('PRAGMA foreign_key_check').all(),[]);
 db.close();
 await open();
 const stats=(await ask('getTokenStatistics')).statistics;
 assert.equal(stats.totals.calls,4);
 assert.equal(stats.totals.total_tokens,56);
 assert.equal(stats.totals.cached_input_tokens,12);
 assert.deepEqual(stats.totals.total_sources,{api:3,derived:1});
 assert.deepEqual(stats.models.map(m=>m.provider).sort(),[...transports].sort());
 assert.equal(rows.length,4);
 for(const [i,row] of rows.entries()){
   assert.equal(row.session_id,runs[i].sessionId);assert.equal(row.run_id,runs[i].runId);
   assert.equal(row.iteration,0);assert.equal(row.total_tokens,14);
   const model=transports[i]+'::usage-'+i;
   const single=(await ask('getTokenStatistics',{filters:{model}})).statistics;
   assert.equal(single.totals.calls,1);assert.equal(single.totals.input_tokens,10);
   assert.equal(single.models[0].model_key,model);
   const csv=await ask('exportTokenStatistics',{filters:{model}});
   const [head,data]=csv.content.trimEnd().split(/\r?\n/).map(line=>line.split(','));
   assert.equal(data.length,22);
   const totalSource=data[head.indexOf('total_source')];
   assert.equal(totalSource,transports[i]==='anthropic'?'derived':'api',transports[i]+' total provenance');
 }
 // A legacy SDK build kept numeric usage but recorded no total provenance.
 // Seed only this disposable database, then verify the cold native reader.
 await close();
 const legacy=new DatabaseSync(path.toNamespacedPath(path.join(dir,'conversations.sqlite3')));
 try{
   assert.equal(legacy.prepare(`INSERT INTO native_chat_usage
     SELECT run_id,1,session_id,'2000-01-01T00:00:00.000Z',model,model_name,
            input_tokens,cached_tokens,output_tokens,total_tokens
       FROM native_chat_usage WHERE run_id='usage-0' AND iteration=0`).run().changes,1);
 }finally{legacy.close();}
 await open();
 const model='openai-chat::usage-0';
 const legacyStats=(await ask('getTokenStatistics',{filters:{model}})).statistics;
 assert.deepEqual(legacyStats.totals.total_sources,{api:1,unknown:1});
 assert.equal(legacyStats.totals.calls,2);
 assert.equal(legacyStats.totals.total_tokens,28);
 const legacyCsv=await ask('exportTokenStatistics',{filters:{model}});
 const [head,...csvRows]=legacyCsv.content.trimEnd().split(/\r?\n/).map(line=>line.split(','));
 assert.equal(head.length,22);
 assert.deepEqual(csvRows.map(row=>row[head.indexOf('total_source')]),['unknown','api']);
 await close();
 assert.equal(requests.length,7);
 console.log(JSON.stringify({root,runs,requests,rows,exits,stats,legacySources:legacyStats.totals.total_sources}));
}finally{
 fs.writeFileSync(path.join(root,'audit.json'),JSON.stringify({requests,runs,exits},null,2));
 if(bridge){bridge.child.stdin.end();await bridge.closed;}
 await new Promise(resolve=>server.close(resolve));
}
