// P01 native token totals: verified provider counters only, pricing and natural SDK restarts.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const exe=path.resolve(process.argv[2]||'ReverieCli-rs/target/release/reverie'+(process.platform==='win32'?'.exe':''));
const base=path.resolve(process.argv[3]||'.runtime/rust-3.0/token-stats');
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'case-'));
const app=path.join(root,'app'), project=path.join(root,'project');
for(const directory of [project,path.join(app,'.reverie')])fs.mkdirSync(directory,{recursive:true});
let calls=0;
const server=http.createServer(async(req,res)=>{
  for await(const _chunk of req) {} // Consume only the fixture prompt.
  calls++;
  res.setHeader('content-type','application/json');
  res.end(JSON.stringify({id:'usage-test',model:'usage-fixture',choices:[{
    index:0,message:{role:'assistant',content:'usage fixture reply'},finish_reason:'stop'
  }],usage:{prompt_tokens:37,completion_tokens:11,total_tokens:48,prompt_tokens_details:{cached_tokens:9},completion_tokens_details:{reasoning_tokens:5}}}));
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie','config.json'),JSON.stringify({
  models:[{model:'usage-fixture',provider:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/v1',api_key_env:'REVERIE_USAGE_TEST_KEY'}],
  active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,mode:'reverie',api_max_retries:0,
  security:{permission_level:'read_only',permission_mode:'default'}
}));
const open=()=>startBridge(exe,project,app,{REVERIE_USAGE_TEST_KEY:'fixture-only',NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
let bridge=open();
const exits=[];
async function close(){
  const active=bridge;
  if(!active)return;
  bridge=undefined;
  let timer;
  try{
    await active.request('shutdown',{},10000);
    active.child.stdin.end();
    const exit=await Promise.race([active.closed,new Promise((_,reject)=>{
      timer=setTimeout(()=>reject(Error('SDK did not exit after shutdown')),10000);
    })]);
    assert.equal(exit.code,0,exit.stderr);
    assert.equal(exit.signal,null);
    exits.push({pid:active.child.pid,code:exit.code,signal:exit.signal});
  }catch(error){
    if(active.child.exitCode===null&&active.child.signalCode===null)active.child.kill();
    await active.closed.catch(()=>{});
    throw error;
  }finally{clearTimeout(timer);}
}
try{
  await bridge.ready;
  await bridge.request('initialize');
  const created=await bridge.request('createSession',{name:'=unsafe csv fixture',projectRoot:project});
  assert.equal(created.type,'session.created',created.error);
  const sessionId=created.session.id;
  const run=await bridge.request('runPrompt',{projectRoot:project,sessionId,prompt:'only synthetic usage',noIndex:true},30000);
  assert.equal(run.result?.state,'completed',run.error??run.result?.error);
  const observed=run.events.filter(e=>e.event?.type==='model.usage'||e.type==='model.usage');
  assert.equal(observed.length,1,'native provider counters were not observed');
  assert.equal(calls,1);
  await close();
  bridge=open();
  await bridge.ready;
  await bridge.request('initialize');
  const filters={session:sessionId};
  const result=await bridge.request('getTokenStatistics',{projectRoot:project,filters});
  assert.equal(result.type,'token.statistics',result.error);
  const {totals,options}=result.statistics;
  assert.equal(totals.calls,1);
  assert.equal(totals.api_calls,1);
  assert.equal(totals.input_tokens,37);
  assert.equal(totals.cached_input_tokens,9);
  assert.equal(totals.uncached_input_tokens,28);
  assert.equal(totals.output_tokens,11);
  assert.equal(totals.total_tokens,48);
  assert.equal(totals.unpriced_calls,1);
  assert(options.sessions.some(s=>s.session_id===sessionId),'record omitted owning session');
  const empty=await bridge.request('getTokenStatistics',{projectRoot:project,filters:{session:'another-session'}});
  assert.equal(empty.statistics?.totals.calls,0,'statistics crossed session scope');
  const before=(await bridge.request('getState')).state.workspace.project_root;
  const other=path.join(root,'no-history');
  fs.mkdirSync(other);
  const projects=path.join(app,'.reverie','projects');
  const storedBefore=fs.readdirSync(projects).sort();
  const foreign=await bridge.request('getTokenStatistics',{projectRoot:other});
  assert.equal(foreign.type,'token.statistics',foreign.error);
  assert.equal(foreign.statistics.totals.calls,0,'Usage leaked into a different project');
  assert.equal((await bridge.request('getState')).state.workspace.project_root,before,'Read-only stats switched the active project');
  assert.deepEqual(fs.readdirSync(projects).sort(),storedBefore,'Read-only stats created storage for an unused project');
  const wrongDate=await bridge.request('getTokenStatistics',{projectRoot:project,filters:{start:'2026-24-01'}});
  assert.equal(wrongDate.type,'error','Invalid date was accepted');
  const csv=await bridge.request('exportTokenStatistics',{projectRoot:project,filters});
  assert.equal(csv.type,'token.csv',csv.error);
  assert.match(csv.content,/'=unsafe csv fixture/,'spreadsheet formula prefix was not protected');
  assert(!csv.content.includes('only synthetic usage'),'export contains raw prompts');
  assert(!csv.content.includes('fixture-only'),'export contains provider credentials');
  assert.equal(csv.content.trimEnd().split(/\r?\n/).length,2);
  const state=(await bridge.request('getState')).state;
  const directory=fs.realpathSync(state.workspace.project_data_dir);
  assert(directory.startsWith(fs.realpathSync(projects)+path.sep),'Expected a scratch project database');
  const db=new DatabaseSync(path.toNamespacedPath(path.join(directory,'conversations.sqlite3')));
  const original=db.prepare('SELECT metadata FROM conversations WHERE id=?').get(sessionId).metadata;
  const owner=JSON.parse(original);
  const update=db.prepare('UPDATE conversations SET metadata=? WHERE id=?');
  try{
    assert.equal(options.projects[0].id,owner.workspace_id,'usage and session project IDs differ');
    assert.equal(options.projects[0].path,owner.workspace_path,'usage and session paths differ');
    const scoped={project:owner.workspace_id,session:owner.workspace_id+'::'+sessionId};
    const scopedStats=await bridge.request('getTokenStatistics',{projectRoot:project,filters:scoped});
    assert.equal(scopedStats.statistics?.totals.total_tokens,48,'standard workspace filter lost usage');
    const scopedCsv=await bridge.request('exportTokenStatistics',{projectRoot:project,filters:scoped});
    assert.equal(scopedCsv.content,csv.content,'scope filter changed export');
    for(const wrongOwner of [{...owner,assistant_id:'aio'},{...owner,workspace_path:other}]){
      update.run(JSON.stringify(wrongOwner),sessionId);
      for(const action of ['getTokenStatistics','exportTokenStatistics']){
        const denied=await bridge.request(action,{projectRoot:project,filters});
        assert.equal(denied.type,'error','mismatched usage owner was accepted');
        assert(!denied.statistics&&!denied.content,'wrong-owner response included usage');
        const hidden=await bridge.request(action,{projectRoot:project,filters:{model:'openai-chat::unselected'}});
        assert.equal(hidden.type,'error','an unrelated filter hid a foreign owner in the option lists');
      }
    }
    update.run('{}',sessionId); // Legacy row: fall back only to the verified project allocation.
    const legacy=await bridge.request('getTokenStatistics',{projectRoot:project,filters});
    assert.equal(legacy.statistics?.totals.total_tokens,48,'ownerless legacy row in verified allocation was dropped');
    update.run(original,sessionId);
    // The ledger exceeds the export bound, but a narrow scope must
    // still work. Seed only the isolated fixture DB, never call the model in a loop.
    const day=result.statistics.daily[0].date;
    const oldDay=day==='2001-02-03'?'2001-02-02':'2001-02-03';
    const narrow={...scoped,start:day,end:day,model:options.models[0].id};
    db.prepare(`
      WITH RECURSIVE counter(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM counter WHERE i<20000)
      INSERT INTO native_chat_usage(run_id,iteration,session_id,occurred_at,model,model_name,
                                    input_tokens,cached_tokens,output_tokens,total_tokens)
      SELECT u.run_id,counter.i,u.session_id,?,CASE WHEN counter.i=1 THEN 'no-cache' ELSE 'old-model' END,'Legacy model',6,NULL,1,7
      FROM native_chat_usage u CROSS JOIN counter WHERE u.session_id=? AND u.iteration=0
    `).run(oldDay+'T23:59:59.999Z',sessionId);
    const bounded=await bridge.request('getTokenStatistics',{projectRoot:project,filters:narrow});
    assert.equal(bounded.type,'token.statistics',bounded.error);
    assert.deepEqual(bounded.statistics.totals,totals,'day and model filters must run before the row limit');
    assert.equal(bounded.statistics.options.models.length,3,'filtering removed other selectable models');
    const byDay=await bridge.request('getTokenStatistics',{projectRoot:project,filters:{start:day,end:day}});
    assert.equal(byDay.statistics?.totals.total_tokens,48,'UTC day filter did not isolate one date');
    const boundary=await bridge.request('getTokenStatistics',{projectRoot:project,filters:{start:oldDay,end:oldDay}});
    assert.equal(boundary.statistics?.totals.calls,20000,'the full inclusive UTC day must remain selectable');
    assert.equal(boundary.statistics?.totals.total_tokens,140000);
    assert.equal(boundary.statistics?.totals.unknown_cache_calls,20000);
    const byModel=await bridge.request('exportTokenStatistics',{projectRoot:project,filters:{model:narrow.model}});
    assert.equal(byModel.content,csv.content,'model-only export included unselected rows');
    const noCache=await bridge.request('exportTokenStatistics',{projectRoot:project,filters:{model:'openai-chat::no-cache'}});
    assert.equal(noCache.type,'token.csv',noCache.error);
    const [fields,row]=noCache.content.trimEnd().split(/\r?\n/).map(line=>line.split(','));
    assert.equal(row[fields.indexOf('cached_input_tokens')],'','unknown cache must not become an API zero');
    assert.equal(row[fields.indexOf('uncached_input_tokens')],'6','uncached input must follow the report convention');
    assert.equal(row[fields.indexOf('reasoning_tokens')],'','legacy entry falsely received reasoning telemetry');
    const tooBroad=await bridge.request('exportTokenStatistics',{projectRoot:project});
    assert.equal(tooBroad.type,'error','export silently truncated an over-limit request');
    assert(!tooBroad.content);
    // Summaries must remain usable when the row-by-row CSV is too large.
    const all=await bridge.request('getTokenStatistics',{projectRoot:project});
    assert.equal(all.type,'token.statistics',all.error);
    assert.equal(all.statistics.totals.calls,20001);
    assert.equal(all.statistics.totals.total_tokens,140048);
    assert.equal(all.statistics.totals.unknown_cache_calls,20000);
    assert.equal(all.statistics.totals.unpriced_calls,20001);
    assert.deepEqual(all.statistics.daily.map(x=>[x.date,x.calls,x.total_tokens]),
      [[day,1,48],[oldDay,20000,140000]].sort());
    assert.deepEqual(all.statistics.models.map(x=>[x.model,x.calls,x.total_tokens]),
      [['old-model',19999,139993],['usage-fixture',1,48],['no-cache',1,7]]);
    const [headers,values]=csv.content.trimEnd().split(/\r?\n/).map(line=>line.split(','));
    assert.equal(values[headers.indexOf('reasoning_tokens')],'5','reasoning subset must survive restart');
    assert.equal(values[headers.indexOf('total_tokens')],'48','reasoning tokens were double counted');
  }finally{update.run(original,sessionId);db.close();}
  assert.equal((await bridge.request('getState')).state.workspace.project_root,before,'failed usage reads switched the workspace');
  assert.equal(calls,1,'reporting made an external request');
  const modelKey='openai-chat::usage-fixture';
  const price={currency:'USD',input:2,cached_input:1,output:5};
  for(const invalid of [{output:-1},{currency:'GBP'},{cached_input:'NaN'}]){
    assert.equal((await bridge.request('setTokenPrice',{modelKey,price:{...price,...invalid}})).type,'error');
  }
  const saved=await bridge.request('setTokenPrice',{modelKey,price});
  assert.equal(saved.type,'token.price',saved.error);
  assert.equal(saved.price.per_tokens,1000000);
  await close();
  bridge=open();await bridge.ready;await bridge.request('initialize');
  const only={model:modelKey,session:sessionId};
  const priced=await bridge.request('getTokenStatistics',{projectRoot:project,filters:only});
  assert.deepEqual(priced.statistics.prices[modelKey],saved.price);
  assert.deepEqual(priced.statistics.models[0].price,saved.price);
  const estimate=(28*2+9+11*5)/1000000;
  const restarted=await bridge.request('getTokenStatistics',{projectRoot:project,filters});
  assert.equal(restarted.type,'token.statistics',restarted.error);
  assert.equal(restarted.statistics.totals.calls,20001);
  assert.equal(restarted.statistics.totals.total_tokens,140048);
  assert.equal(restarted.statistics.totals.unpriced_calls,20000);
  assert.deepEqual(restarted.statistics.totals.costs,{USD:estimate});
  assert.equal(restarted.statistics.models.find(x=>x.model_key===modelKey).total_tokens,48);
  for(const group of [priced.statistics.totals,priced.statistics.models[0],priced.statistics.daily[0]]){
    assert.deepEqual(group.costs,{USD:estimate});
    assert.equal(group.unpriced_calls,0);
  }
  const exported=await bridge.request('exportTokenStatistics',{projectRoot:project,filters:only});
  assert(exported.content.trimEnd().endsWith(',USD,'+estimate));
  assert.equal(calls,1);
  await close();
  assert.equal(exits.length,3);
  console.log(JSON.stringify({passed:true,calls,root,exits,sessionId,modelKey,estimate}));
}finally{
  try{await close();}finally{await new Promise(resolve=>server.close(resolve));}
}
