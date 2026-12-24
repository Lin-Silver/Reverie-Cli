// Native Host + synthetic loopback MCP and model. Only explicit provider counters are billable.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';
import {callbackFixture,sampledText} from './rust-mcp-callback-fixture.mjs';
import {fileSha} from './rust-plugin-update-fixture.mjs';

const [binary,destination]=process.argv.slice(2);
assert(binary&&destination);
const fixture=await callbackFixture(destination,path.resolve(binary));
const {projectRoot}=fixture;
const modelKey='openai-chat::fixture-callback-model';
const price={currency:'USD',input:2,cached_input:1,output:5};
const checks=[],exits=[];
let bridge;
async function start(){
  bridge=startBridge(path.resolve(binary),projectRoot,fixture.appRoot,fixture.environment);
  await bridge.ready;
  await bridge.request('initialize');
}
async function stop(){
  await bridge.request('shutdown');
  bridge.child.stdin.end();
  const {code}=await bridge.closed;
  assert.equal(code,0);
  exits.push(code);
  bridge=undefined;
}
async function exercise(suffix,answers,attempts,samples){
  const name='sampling-usage-'+suffix;
  fixture.select(name);
  const {session}=await bridge.request('createSession',{name});
  const sessionId=session.id,runId='native-'+name;
  const owner={projectRoot,sessionId,runId,assistantId:null};
  const offset=bridge.events.length;
  const events=()=>bridge.events.slice(offset).map(item=>item.event).filter(e=>e?.run_id===runId);
  const pending=bridge.request('runPrompt',{sessionId,runId,prompt:'LOCAL_HISTORY_MUST_STAY_LOCAL',noIndex:true});
  pending.catch(()=>{});
  async function wait(type,index){
    const until=Date.now()+10000;
    while(Date.now()<until){
      fixture.assertHealthy();
      const event=events().filter(e=>e.type===type)[index];
      if(event){assert.equal(event.session_id,sessionId);return event;}
      await delay(10);
    }
    throw Error(name+': expected '+type+' '+index);
  }
  const prompt=await wait('approval.request',0);
  assert.equal(fixture.snapshot().parentCalls,0);
  await bridge.request('resolveApproval',{...owner,approvalId:prompt.approval_id,decision:'once'});
  for(const [index,selectedOptionId] of answers.entries()){
    const question=await wait('user.question',index);
    const review=JSON.parse(question.reason);
    assert.equal(review.parent_call_id,'parent-call-'+name);
    assert.equal(review.server_request_id,(index>=2?'second-':'')+'callback-'+name);
    assert.equal(fixture.snapshot().inference,Math.ceil(index/2));
    if(index%2===1)assert.equal(review.reviewed.content.text,sampledText);
    await bridge.request('resolveUserInput',{...owner,questionId:question.question_id,selectedOptionId});
  }
  const outcome=await pending;
  assert.equal(outcome.result?.success,true,name);
  fixture.assertHealthy();
  const state=fixture.snapshot();
  assert.equal(state.parentCalls,1);
  assert.equal(state.inference,attempts);
  assert.equal(state.model.length,2+attempts);
  assert.equal(state.callbackReplies.length,suffix==='two'?2:1);
  for(const reply of state.callbackReplies){
    if(answers.includes('decline')||suffix==='failed')assert(!reply.result?.content);
    else assert.equal(reply.result?.content.text,sampledText);
  }
  assert.equal(events().filter(e=>e.type==='user.question').length,answers.length);
  assert.equal(events().filter(e=>e.type==='token.statistics.warning').length,0);
  checks.push({name,sessionId,attempts,samples});
}
async function read(){
  const rows=[];
  for(const {sessionId,name} of checks){
    const request={projectRoot,filters:{session:sessionId,model:modelKey}};
    const {statistics}=await bridge.request('getTokenStatistics',request);
    const csv=await bridge.request('exportTokenStatistics',request);
    assert.equal(csv.type,'token.csv');
    assert(!/EXACT_|LOCAL_HISTORY_|callback-sampling-usage/.test(csv.content));
    const [header,...data]=csv.content.trimEnd().split(/\r?\n/).map(row=>row.split(','));
    assert.equal(header.length,22);
    const sampling=new Set(csv.mcp_sampling_rows??[]);
    const parents=[],samples=[];
    for(const [index,cells] of data.entries()){
      assert.equal(cells.length,header.length);
      assert.equal(cells[header.indexOf('session_id')],JSON.stringify(sessionId));
      for(const field of ['usage_source','input_source','output_source','total_source'])
        assert.equal(cells[header.indexOf(field)],'api');
      const count=Number(cells[header.indexOf('total_tokens')]);
      (sampling.has(index+1)?samples:parents).push(count);
    }
    assert.equal(samples.length,sampling.size);
    const {totals,models,daily}=statistics;
    assert.equal(models.length,1);
    assert.equal(models[0].model_key,modelKey);
    for(const group of [daily,models]){
      assert.equal(group.reduce((n,row)=>n+row.total_tokens,0),totals.total_tokens);
      assert.equal(group.reduce((n,row)=>n+(row.mcp_sampling_calls??0),0),totals.mcp_sampling_calls??0);
    }
    rows.push({name,parents,samples:samples.sort((a,b)=>a-b),totals,content:csv.content});
  }
  return rows;
}
try{
  await start();
  const allow='allow_sampling',send='send_sampling';
  await exercise('two',[allow,send,allow,send],2,[13,22]);
  await exercise('decline',['decline'],0,[]);
  await exercise('withheld',[allow,'decline'],1,[13]);
  await exercise('failed',[allow],1,[]);
  await exercise('missing',[allow,send],1,[]);
  await exercise('invalid',[allow,send],1,[]);
  assert.equal((await bridge.request('setTokenPrice',{modelKey,price})).type,'token.price');
  const before=await read();
  await stop();
  await start();
  const after=await read();
  assert.deepEqual(after,before);
  const combined=(await bridge.request('getTokenStatistics',{projectRoot})).statistics.totals;
  await stop();
  fs.writeFileSync(path.join(fixture.root,'observed.json'),JSON.stringify({before,after,combined},null,2));
  for(const [index,{name,parents,samples,totals}] of after.entries()){
    const expected=checks[index].samples;
    assert.deepEqual(parents,[10,10],name+' parent iterations');
    assert.deepEqual(samples,expected,name+' sampling usage');
    assert.equal(totals.calls,2+expected.length);
    assert.equal(totals.api_calls,totals.calls);
    assert.equal(totals.mcp_sampling_calls??0,expected.length);
    assert.equal(totals.input_tokens,14+(expected.length?11:0)+(expected.length>1?17:0));
    assert.equal(totals.output_tokens,6+(expected.length?2:0)+(expected.length>1?5:0));
    assert.equal(totals.total_tokens,totals.input_tokens+totals.output_tokens);
    assert.equal(totals.unpriced_calls,0);
    assert(Math.abs(totals.costs.USD-(totals.input_tokens*2+totals.output_tokens*5)/1e6)<1e-12);
  }
  assert.equal(combined.calls,15);
  assert.equal(combined.mcp_sampling_calls,3);
  assert.equal(combined.total_tokens,168);
  const report={passed:true,checks,exits,combined,sha256:fileSha(binary)};
  fs.writeFileSync(path.join(fixture.root,'report.json'),JSON.stringify(report,null,2));
  console.log(JSON.stringify(report));
}finally{
  if(bridge){bridge.child.stdin.end();await bridge.closed.catch(()=>{});}
  await fixture.close();
}

