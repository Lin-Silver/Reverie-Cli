import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';
import {fixture,digest,until,summary} from './opencode-frequency-fixture.mjs';

const exe=path.resolve(process.argv[2]), output=path.resolve(process.argv[3]);
const f=await fixture(output), checks=[];
let bridge,dbPath,sequence=0;
const source=reply=>reply.models.sources.find(s=>s.id==='opencode');
async function rpc(action,payload={},expected){
  const reply=await bridge.request(action,{projectRoot:f.project,...payload},40000);
  if(f.state.failure)throw f.state.failure;
  assert(!JSON.stringify(reply).includes('OPENCODE_FIXTURE_SECRET'),'ordinary responses redact credentials');
  if(expected)assert.equal(reply.type,expected,JSON.stringify(reply));
  return reply;
}
async function start(){
  bridge=startBridge(exe,f.project,f.app,f.environment);await bridge.ready;
  const init=await rpc('initialize',{},'state');
  dbPath=path.join(init.state.workspace.project_data_dir,'conversations.sqlite3');
}
async function stop(){if(bridge){await rpc('shutdown',{},'shutdown');assert.equal((await bridge.closed).code,0);bridge=null;}}
function rows(id){
  const db=new DatabaseSync(path.toNamespacedPath(dbPath),{readOnly:true});
  try{return db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(r=>({...r}));}
  finally{db.close();}
}
function meta(id){
  const db=new DatabaseSync(path.toNamespacedPath(dbPath),{readOnly:true});
  try{return JSON.parse(db.prepare('SELECT metadata FROM conversations WHERE id=?').get(id).metadata);}
  finally{db.close();}
}
async function count(id){return (await rpc('getContextUsage',{sessionId:id},'context.usage')).usage.compaction_policy.original_assistant_messages;}
async function create(name){return (await rpc('createSession',{name},'session.created')).session.id;}
async function setting(id,key,value){await rpc('setSetting',{sessionId:id,key,value});}
async function prompt(id,text='fixture',extra={}){
  return rpc('runPrompt',{sessionId:id,runId:'batch-run-'+(++sequence),prompt:text,noIndex:true,stream:false,...extra},'prompt.result');
}
async function refresh(){return rpc('refreshModelSources',{source:'opencode'},'models');}
async function warm(id){
  f.state.mode='long';
  for(let n=0;n<5;n++)await prompt(id,'seed-'+n);
  const r=await rpc('compactContext',{sessionId:id,keep_last_messages:4},'context.compacted');
  assert.equal(r.compaction.changed,true,JSON.stringify(r));
  assert.equal(await count(id),0);
  f.state.mode='answer';
}
try{
  await start();
  const initial=source(await rpc('getModelSources',{},'models'));
  assert.deepEqual(initial.models,[]);assert.equal(initial.selected_model_id,'fresh-chat');
  assert.equal(initial.config.values.client_preset,'opencode');
  assert.equal((await rpc('selectModel',{source:'opencode',modelId:'fresh-chat'})).type,'error');
  checks.push('Existing inline OpenCode config remains explicit and unavailable before its first API inventory; no static fallback');
  let r=await refresh();
  assert.equal(source(r).models.length,5);assert(source(r).models.filter(m=>m.id.endsWith('new')).every(m=>m.selectable===false));
  assert(f.traffic[0].headers['user-agent'].startsWith('opencode/'));
  await rpc('selectModel',{source:'opencode',modelId:'fresh-chat'},'model.selected');
  checks.push('API directory keeps unsupported models visible and uses the default OpenCode identity on its real GET');

  let persisted;
  for(const preset of ['opencode','reverie','codex','claude-code']){
    f.state.expectedPreset=preset;
    await rpc('setProviderConfig',{source:'opencode',patch:{client_preset:preset}},'provider.updated');
    await refresh();
    persisted=await create('preset-'+preset);
    await rpc('selectModel',{sessionId:persisted,source:'opencode',modelId:'fresh-chat'},'model.selected');
    const before=f.traffic.length;
    await prompt(persisted,'preset '+preset,{stream:true});
    assert.equal(await count(persisted),1);
    assert.equal(f.traffic.slice(before).filter(t=>t.method==='POST').length,1);
    const originals=rows(persisted),saved=meta(persisted);
    await stop();await start();
    assert.equal(JSON.parse(fs.readFileSync(f.configPath)).opencode.client_preset,preset);
    assert.deepEqual(rows(persisted),originals);
    assert.deepEqual(meta(persisted).original_assistant_cycle,saved.original_assistant_cycle);
    assert.equal(source(await rpc('getModelSources',{},'models')).catalog_stale,true);
    assert.equal((await rpc('selectModel',{sessionId:persisted,source:'opencode',modelId:'fresh-chat'})).type,'error');
    await prompt(persisted,'existing selection after restart');
    assert.equal(await count(persisted),2);
    await refresh();
  }
  checks.push('All four presets persist across separate kernel processes; actual streaming and restored requests match the chosen preset; stale catalogs cannot authorize selection');

  f.state.expectedPreset=null;
  await rpc('setProviderConfig',{source:'opencode',patch:{client_preset:'opencode',
    client_name:'explicit-client',user_agent:'explicit-agent',
    custom_headers:{'User-Agent':'custom-agent','X-OpenCode-Client':'custom-client','x-fixture-private':'PRIVATE_HEADER_FIXTURE'}}},'provider.updated');
  await refresh();
  const custom=await create('explicit headers');await prompt(custom);
  const customTraffic=f.traffic.slice(-2);
  assert(customTraffic.every(t=>t.headers['user-agent']==='custom-agent'));
  assert(customTraffic.every(t=>t.headers['x-opencode-client']==='custom-client'));
  assert.equal((await rpc('setProviderConfig',{source:'opencode',patch:{custom_headers:{Authorization:'forbidden'}}})).type,'error');
  await rpc('setProviderConfig',{source:'opencode',patch:{client_name:'',user_agent:'',custom_headers:{}}},'provider.updated');
  await refresh();
  checks.push('Case-insensitive custom headers override explicit fields and the preset, while protocol credentials cannot be replaced');

  for(const model of ['fresh-chat','fresh-responses','fresh-anthropic']){
    const id=await create(model);
    await rpc('selectModel',{sessionId:id,source:'opencode',modelId:model},'model.selected');
    await prompt(id,'exact model and protocol');
    assert.equal(f.traffic.at(-1).body.model,model);
  }
  checks.push('Chat, Responses and Anthropic use the same selected model ID and API supplied inference route, with protocol authentication intact');

  f.state.reasoning=true;await refresh();
  for(const model of ['fresh-chat','fresh-responses','fresh-anthropic']){
    const reasoningSession=await create('API-declared effort '+model);
    await rpc('selectModel',{sessionId:reasoningSession,source:'opencode',modelId:model,reasoning:'high'},'model.selected');
    await prompt(reasoningSession,'selected API effort enters the actual protocol request');
    const body=f.traffic.at(-1).body;
    assert.equal(model==='fresh-chat'?body.reasoning_effort:model==='fresh-responses'?body.reasoning?.effort:body.output_config?.effort,'high');
  }
  f.state.reasoning=false;await refresh();
  checks.push('API-declared effort selection reaches the actual Chat, Responses and Anthropic request field');

  for(const mode of ['error','malformed','timeout']){
    f.state.catalog=mode;const reply=await refresh();
    assert(reply.catalog_error);
    assert.equal(source(reply).catalog_stale,true);
    assert.equal(source(reply).models.length,5);
    assert.equal((await rpc('selectModel',{source:'opencode',modelId:'fresh-chat'})).type,'error');
    f.state.catalog='normal';await refresh();
  }
  f.state.catalog='empty';r=await refresh();
  assert.deepEqual(source(r).models,[]);assert.equal(source(r).catalog_live,true);
  assert.equal(source(r).selected_model_id,'fresh-chat');
  assert.equal((await rpc('runPrompt',{sessionId:persisted,prompt:'empty directory',runId:'empty-catalog',noIndex:true})).type,'error');
  f.state.catalog='removed';r=await refresh();
  assert.equal(source(r).selected_model_id,'fresh-chat');
  assert(!source(r).models.some(m=>m.id==='fresh-chat'));
  f.state.catalog='added';r=await refresh();
  assert(source(r).models.some(m=>m.id==='brand-new-live-id'));
  await rpc('selectModel',{source:'opencode',modelId:'brand-new-live-id'},'model.selected');
  const added=await create('new API model');await prompt(added);
  assert.equal(f.traffic.at(-1).body.model,'brand-new-live-id');
  f.state.catalog='normal';await refresh();
  await rpc('selectModel',{source:'opencode',modelId:'fresh-chat'},'model.selected');
  checks.push('API errors, malformed JSON and timeout show explicit stale results; successful empty/deleted inventories remain authoritative; new IDs are actually selectable and sent');

  for(const patch of [{api_url:f.origin+'/different'},{api_key:'CHANGED_SYNTHETIC_KEY'},{client_preset:'codex'}]){
    await rpc('setProviderConfig',{source:'opencode',patch},'provider.updated');
    assert.deepEqual(source(await rpc('getModelSources',{},'models')).models,[]);
    await rpc('setProviderConfig',{source:'opencode',patch:{api_url:f.origin+'/catalog',
      api_key_env:'REVERIE_OPENCODE_FIXTURE_KEY',client_preset:'opencode'}},'provider.updated');
    await refresh();
  }
  checks.push('Changing URL, credential or preset invalidates incompatible inventory rather than reusing it');

  const id=await create('frequency boundaries');await warm(id);
  await setting(id,'compaction_message_mode',true);await setting(id,'compaction_message_threshold',3);
  const other=await create('independent session');
  const startSummaries=f.state.summaryCount;
  for(let n=1;n<=3;n++){
    await prompt(id,'frequency-'+n);
    assert.equal(await count(id),n);assert.equal(f.state.summaryCount,startSummaries);
  }
  const preserved=rows(id);await prompt(id,'threshold reached');
  assert.equal(f.state.summaryCount,startSummaries+1);
  assert.equal(await count(id),1);assert.equal(await count(other),0);
  assert.deepEqual(rows(id).slice(0,preserved.length),preserved);
  const checkpoint=meta(id).original_assistant_cycle,stored=rows(id);
  await stop();await start();
  assert.equal(await count(id),1);assert.deepEqual(meta(id).original_assistant_cycle,checkpoint);
  assert.deepEqual(rows(id),stored);
  checks.push('N−1/N and the next safe request boundary trigger one reduction, start the next cycle, isolate sessions, preserve all original rows and survive restart');

  await refresh();
  const tool=await create('tool frequency');await warm(tool);
  await setting(tool,'compaction_message_mode',true);await setting(tool,'compaction_message_threshold',2);
  f.state.mode='tool';f.state.round=0;
  const toolStart=f.state.summaryCount;await prompt(tool,'three complete batches of read tools');
  const toolRows=rows(tool).map(row=>JSON.parse(row.payload));
  const toolCalls=toolRows.filter(m=>m.role==='Reverie').flatMap(m=>m.tool_calls||[]);
  assert.equal(toolCalls.length,6);
  assert.equal(new Set(toolCalls.map(c=>c.id)).size,6);
  for(const call of toolCalls)assert.equal(toolRows.filter(m=>m.role==='tool'&&m.tool_call_id===call.id).length,1);
  assert(f.state.summaryCount>toolStart);
  assert.equal(await count(tool),2);
  checks.push('Within one user task, multi-tool assistant messages count once and complete tool groups are reduced without repeated tool results');
  f.state.mode='answer';

  for(const model of ['fresh-responses','fresh-anthropic']){
    const protocolSession=await create('original messages '+model);
    await rpc('selectModel',{sessionId:protocolSession,source:'opencode',modelId:model},'model.selected');
    f.state.mode='tool';f.state.round=0;
    await prompt(protocolSession,'multiple protocol items and calls remain one original assistant');
    assert.equal(await count(protocolSession),4);
    assert.equal(rows(protocolSession).filter(r=>JSON.parse(r.payload).role==='Reverie').length,4);
  }
  f.state.mode='answer';
  checks.push('Responses output items and Anthropic content/tool blocks produce four original assistants for three multi-tool rounds plus a final answer');

  const guarded=await create('frequency waits for real approvals');await warm(guarded);
  await setting(guarded,'compaction_message_mode',true);await setting(guarded,'compaction_message_threshold',1);
  await setting(guarded,'permission_mode','strict');
  f.state.mode='tool';f.state.round=0;const guardedSummaries=f.state.summaryCount;
  const guardedRun='guarded-frequency',approved=new Set();
  const events=()=>bridge.events.map(e=>e.event).filter(e=>e?.run_id===guardedRun);
  const pendingApproval=rpc('runPrompt',{sessionId:guarded,runId:guardedRun,prompt:'wait at the raw assistant threshold for each approval',noIndex:true});
  await until(()=>events().some(e=>e.type==='approval.request'),'actual strict approval');
  assert.equal(await count(guarded),1);assert.equal(f.state.summaryCount,guardedSummaries);
  for(let n=0;n<6;n++){
    let approval;
    await until(()=>{approval=events().find(e=>e.type==='approval.request'&&!approved.has(e.approval_id));return approval;},'next strict read approval');
    approved.add(approval.approval_id);
    await rpc('resolveApproval',{sessionId:guarded,runId:guardedRun,approvalId:approval.approval_id,decision:'once'},'approval.resolved');
  }
  assert.equal((await pendingApproval).type,'prompt.result');assert.equal(approved.size,6);
  assert(f.state.summaryCount>guardedSummaries);
  const guardedMessages=rows(guarded).map(r=>JSON.parse(r.payload));
  for(const call of guardedMessages.flatMap(m=>m.tool_calls||[]))assert.equal(guardedMessages.filter(m=>m.tool_call_id===call.id).length,1);
  f.state.mode='answer';checks.push('At N during strict real tool approvals, compression waits for complete tool groups and each approved result is saved once');

  const thin=await create('small N no compressible history');
  await setting(thin,'compaction_message_mode',true);await setting(thin,'compaction_message_threshold',1);
  const thinSummaries=f.state.summaryCount;
  await prompt(thin,'first short answer');await prompt(thin,'second short answer');
  assert.equal(await count(thin),2);assert.equal(f.state.summaryCount,thinSummaries);
  assert.equal(meta(thin).original_assistant_cycle,undefined);
  checks.push('Small N with no compressible history continues model work without auxiliary requests or advancing the successful boundary');

  const transport=await create('retry and cancellation');
  await setting(transport,'api_max_retries',1);
  f.state.retryRemaining=1;const startPosts=f.traffic.length;await prompt(transport,'retry');
  assert.equal(await count(transport),1);
  assert.equal(f.traffic.slice(startPosts).filter(t=>t.method==='POST').length,2);
  await setting(transport,'api_max_retries',0);
  f.state.mode='fail';const beforeFail=await count(transport);
  await rpc('runPrompt',{sessionId:transport,prompt:'failure',runId:'fail-request',noIndex:true});
  assert.equal(await count(transport),beforeFail);
  f.state.mode='hold';f.state.held=null;
  const held=rpc('runPrompt',{sessionId:transport,prompt:'cancel',runId:'cancel-request',noIndex:true});
  await until(()=>f.state.held,'held HTTP generation');await rpc('stopPrompt',{runId:'cancel-request'});
  await held;assert.equal(await count(transport),beforeFail);f.state.held.destroy();f.state.held=null;
  f.state.mode='answer';
  checks.push('HTTP retry, failed generation and cancellation never create extra original assistant messages');

  await setting(id,'compaction_message_threshold',1);
  const beforeCancel=meta(id).original_assistant_cycle;
  f.state.mode='hold-summary';f.state.held=null;
  const cancelled=rpc('runPrompt',{sessionId:id,prompt:'cancel summary',runId:'cancel-summary',noIndex:true});
  await until(()=>f.state.held,'held compaction request');
  await rpc('stopPrompt',{runId:'cancel-summary'});await cancelled;
  assert.deepEqual(meta(id).original_assistant_cycle,beforeCancel);
  f.state.held.destroy();f.state.held=null;f.state.mode='answer';
  checks.push('Cancelling auxiliary compression leaves the successful-cycle boundary unchanged');

  const conflictRows=rows(id),conflictBoundary=meta(id).original_assistant_cycle;
  f.state.mode='hold-summary';f.state.held=null;
  const conflicting=rpc('compactContext',{sessionId:id,runId:'conflict-summary',keep_last_messages:4});
  await until(()=>f.state.held,'held manual summary before revision conflict');
  await rpc('renameSession',{sessionId:id,name:'concurrent revision fixture'});
  f.state.releaseHeld();const rejected=await conflicting;
  assert.equal(rejected.type,'error');assert.match(rejected.message||rejected.error||JSON.stringify(rejected),/changed|revision|conflict/i);
  assert.deepEqual(meta(id).original_assistant_cycle,conflictBoundary);
  assert.deepEqual(rows(id),conflictRows);f.state.held=null;f.state.mode='answer';
  checks.push('A real concurrent revision change rejects the prepared summary atomically and preserves all raw rows and the successful cycle boundary');

  const page=(await rpc('getSession',{sessionId:id},'session')).session;
  const fork=(await rpc('forkSession',{sessionId:id,revision:page.revision},'session.updated')).session;
  assert.equal(await count(fork.id),await count(id));
  const originals=rows(id),event=originals.findLastIndex(row=>JSON.parse(row.payload).original_assistant_cycle);
  const target=event+1;
  const forkPage=(await rpc('getSession',{sessionId:fork.id},'session')).session;
  await rpc('rewindSession',{sessionId:fork.id,revision:forkPage.revision,messageCount:target,confirmed:true},'session.updated');
  assert.equal(await count(fork.id),0);
  assert.deepEqual(rows(id),originals);
  checks.push('Fork inherits the applicable successful boundary; rewind restores its target boundary without changing the source session');

  const audit={};
  for(const session of [id,tool,transport]){
    const original=rows(session);for(const row of original)assert.equal(digest(row.payload),row.digest);
    audit[session]={metadata:meta(session),rows:original};
  }
  fs.writeFileSync(path.join(f.root,'sqlite-independent-readback.json'),JSON.stringify(audit,null,2));
  await stop();f.save();assert(!f.state.failure);
  const report={passed:true,executable:exe,exe_sha256:digest(fs.readFileSync(exe)),root:f.root,checks,http_requests:f.traffic.length};
  fs.writeFileSync(path.join(f.root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report));
}catch(error){
  f.save();fs.writeFileSync(path.join(f.root,'failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));throw error;
}finally{
  if(bridge){bridge.child.stdin.end();await bridge.closed;}await f.close();
}

