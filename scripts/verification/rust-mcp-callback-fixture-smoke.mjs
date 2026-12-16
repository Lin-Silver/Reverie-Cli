import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {callbackFixture,sampledText,formContent,elicitationFormatCases,samplingOptionsCases,samplingStopCases} from './rust-mcp-callback-fixture.mjs';
import {startBridge} from './rust-bridge-client.mjs';
import {fileSha} from './rust-plugin-update-fixture.mjs';
const [binary,destination]=process.argv.slice(2);assert(binary&&destination);const fixture=await callbackFixture(destination,path.resolve(binary)),checks=[];let bridge;
try{
  bridge=startBridge(path.resolve(binary),fixture.projectRoot,fixture.appRoot,fixture.environment);await bridge.ready;await bridge.request('initialize');
  const formatScenarios=Object.entries(elicitationFormatCases).flatMap(([format,values])=>['valid','invalid'].map(outcome=>({name:`elicitation-format-${format}-${outcome}`,format,outcome,value:values[outcome]})));
  for(const name of ['sampling-success','elicitation-success',...Object.keys(samplingOptionsCases),...Object.keys(samplingStopCases),...formatScenarios.map(item=>item.name)]){
    const samplingCase=samplingOptionsCases[name],stopCase=samplingStopCases[name],formatCase=formatScenarios.find(item=>item.name===name),form=formatCase?{...formContent,answer:formatCase.value}:formContent;
    fixture.select(name);const session=(await bridge.request('createSession',{name})).session,run='fixture-'+name;
    if(samplingCase||stopCase){const model=(samplingCase??stopCase).model,selected=await bridge.request('selectModel',{sessionId:session.id,source:'standard',model});assert.equal(selected.type,'model.selected');assert.equal(selected.selected.model,model);}
    const decisionOwner={projectRoot:fixture.projectRoot,sessionId:session.id,runId:run,assistantId:null};
    const events=()=>bridge.events.map(item=>item.event).filter(e=>e?.run_id===run||e?.type==='approval.request');
    const wait=async(predicate,label)=>{const end=Date.now()+12000;while(Date.now()<end){fixture.assertHealthy();const found=events().find(predicate);if(found)return found;await delay(10);}throw Error(label);};
    const running=bridge.request('runPrompt',{sessionId:session.id,runId:run,prompt:'LOCAL_HISTORY_MUST_STAY_LOCAL',noIndex:true});
    running.catch(()=>{});
    const approval=await wait(e=>e.type==='approval.request'&&!checks.some(c=>c.approval===e.approval_id),'Ordinary native parent approval');assert.equal(fixture.snapshot().parentCalls,0);assert.equal(approval.run_id,run);assert.equal(approval.session_id,session.id);await bridge.request('resolveApproval',{...decisionOwner,approvalId:approval.approval_id,decision:'once'});
    const first=await wait(e=>e.type==='user.question','Native first callback question');assert.equal(first.run_id,run);assert.equal(first.session_id,session.id);assert.equal(fixture.snapshot().inference,0);
    const samplingReview=samplingCase?JSON.parse(first.reason):undefined;
    if(samplingCase){assert.equal(samplingReview.reviewed.model.id,samplingCase.model);assert.equal(samplingReview.reviewed.model.transport,'gemini');assert.equal(samplingReview.parent_call_id,'parent-call-'+name);assert.equal(samplingReview.server_request_id,'callback-'+name);}
    const answer=(q,extra)=>bridge.request('resolveUserInput',{...decisionOwner,questionId:q.question_id,...extra});
    await answer(first,name.startsWith('sampling')?{selectedOptionId:'allow_sampling'}:{answer:JSON.stringify(form)});
    if(formatCase?.outcome==='invalid'){
      const outcome=await wait(e=>(e.type==='user.question'&&e.question_id!==first.question_id)||(e.type==='mcp.client_request'&&e.status==='failed'),'Format refusal before output review');
      assert.equal(outcome.type,'mcp.client_request',`${name}: invalid format must be rejected before asking send_form consent`);
      assert.equal(outcome.error,'The form answer does not satisfy the requested schema.');
      const result=await running;assert.equal(result.type,'prompt.result');assert.equal(result.result.success,true);
      const state=fixture.snapshot();assert.equal(state.parentCalls,1);assert.equal(state.inference,0);assert.equal(state.callbackReplies.length,1);
      assert.equal(state.callbackReplies[0].result.action,'decline');assert(!Object.hasOwn(state.callbackReplies[0].result,'content'));
      assert.equal(events().filter(e=>e.type==='user.question').length,1);
      checks.push({name,approval:approval.approval_id,question_ids:[first.question_id],session:session.id,run,format:formatCase.format,refused_before_review:true});continue;
    }
    const second=await wait(e=>e.type==='user.question'&&e.question_id!==first.question_id,'Native second callback question');assert.equal(fixture.snapshot().callbackReplies.length,0);
    let expectedSampling;
    if(name.startsWith('sampling')){
      const model=(samplingCase??stopCase)?.model??'fixture-callback-model';
      expectedSampling={role:'assistant',content:{type:'text',text:sampledText},model};
      if(!stopCase||Object.hasOwn(stopCase,'stopReason'))expectedSampling.stopReason=stopCase?.stopReason??'endTurn';
      const reviewed=JSON.parse(second.reason);assert.equal(second.run_id,run);assert.equal(second.session_id,session.id);assert.equal(reviewed.parent_call_id,'parent-call-'+name);assert.equal(reviewed.server_request_id,'callback-'+name);
      assert.deepEqual(reviewed.reviewed,expectedSampling,name+': response review must preserve the actual known model termination reason and omit an unknown one');
    }
    if(stopCase){
      const state=fixture.snapshot(),sampling=state.model.filter(body=>body.messages?.some(message=>JSON.stringify(message.content).includes('EXACT_SAMPLING_INPUT')));
      assert.equal(state.inference,1);assert.equal(sampling.length,1);assert.equal(sampling[0].model,stopCase.model);assert.equal(sampling[0].max_tokens,64);assert.equal(sampling[0].tools?.length??0,0);
      const review=JSON.parse(first.reason);assert.equal(review.reviewed.model.transport,stopCase.transport);assert.equal(review.reviewed.model.id,stopCase.model);assert.equal(review.reviewed.max_tokens,64);assert.equal(review.reviewed.usage.output_reserve_tokens,64);
    }
    if(samplingCase){
      assert.equal(second.run_id,run);assert.equal(second.session_id,session.id);
      const state=fixture.snapshot(),requests=state.model.filter(body=>body.contents?.some(message=>JSON.stringify(message.parts).includes('EXACT_SAMPLING_INPUT')));assert.equal(state.inference,1);assert.equal(requests.length,1);
      const config=requests[0].generationConfig;
      assert.equal(config.maxOutputTokens,samplingCase.cap,`${name}: actual sampling wire must honor the requested and configured output ceiling`);
      assert.equal(config.temperature,samplingCase.overrideOptions===false?0.75:0.25);assert.deepEqual(config.stopSequences,[samplingCase.overrideOptions===false?'OLD_GEMINI_STOP':'MCP_STOP_中文😀']);
      if(Object.hasOwn(samplingCase,'configuredCap')){assert.equal(config.topK,17);assert.deepEqual(config.thinkingConfig,{thinkingBudget:0});}else{assert(!Object.hasOwn(config,'topK'));assert(!Object.hasOwn(config,'thinkingConfig'));}
      assert.equal(samplingReview.reviewed.max_tokens,samplingCase.cap);assert.equal(samplingReview.reviewed.usage.output_reserve_tokens,samplingCase.cap);
      const usage=events().filter(e=>e.type==='mcp.sampling'&&e.phase==='inference');assert.equal(usage.length,1);assert.deepEqual(usage[0].usage,samplingReview.reviewed.usage);
      assert.deepEqual(JSON.parse(second.reason).reviewed.content,{type:'text',text:sampledText});
    }
    await answer(second,{selectedOptionId:name.startsWith('sampling')?'send_sampling':'send_form'});const result=await running;assert.equal(result.type,'prompt.result');assert.equal(result.result.success,true);
    const state=fixture.snapshot();assert.equal(state.parentCalls,1);if(name.startsWith('sampling'))assert.equal(state.callbackReplies[0].result.content.text,sampledText);else{assert.equal(state.callbackReplies[0].result.action,'accept');assert.deepEqual(state.callbackReplies[0].result.content,form);}
    if(expectedSampling){assert.equal(state.callbackReplies.length,1);assert.deepEqual(state.callbackReplies[0].result,expectedSampling);assert.equal(events().filter(e=>e.type==='user.question').length,2);}
    if(stopCase){const parents=state.model.filter(body=>body.messages&&!body.messages.some(message=>JSON.stringify(message.content).includes('EXACT_SAMPLING_INPUT')));assert.equal(parents.length,2);for(const parent of parents){assert.equal(parent.model,stopCase.model);assert.equal(parent.max_tokens,512);}}
    if(samplingCase){
      assert.equal(events().filter(e=>e.type==='user.question').length,2);assert.equal(state.callbackReplies.length,1);
      const parents=state.model.filter(body=>body.contents&&!body.contents.some(message=>JSON.stringify(message.parts).includes('EXACT_SAMPLING_INPUT')));assert.equal(parents.length,2);
      for(const parent of parents){assert.equal(parent.generationConfig.maxOutputTokens,samplingCase.configuredCap??512);assert.equal(parent.generationConfig.temperature,Object.hasOwn(samplingCase,'configuredCap')?0.75:0.5);assert.deepEqual(parent.generationConfig.stopSequences,[Object.hasOwn(samplingCase,'configuredCap')?'OLD_GEMINI_STOP':'OLD_TOP_STOP']);}
    }
    checks.push({name,approval:approval.approval_id,question_ids:[first.question_id,second.question_id],session:session.id,run});
  }
  await bridge.request('shutdown');bridge.child.stdin.end();const closed=await bridge.closed;assert.equal(closed.code,0);bridge=undefined;fs.writeFileSync(path.join(fixture.root,'report.json'),JSON.stringify({passed:true,checks,executable:path.resolve(binary),sha256:fileSha(binary),closed,scope:'Fixture integrity with actual frozen Host/SDK callbacks; not GUI interaction acceptance.'},null,2));console.log(JSON.stringify({passed:true,checks:checks.length,root:fixture.root}));
}catch(error){fs.writeFileSync(path.join(fixture.root,'failed.json'),JSON.stringify({passed:false,error:String(error.stack||error),checks},null,2));console.error(error);process.exitCode=1;}
finally{if(bridge){bridge.child.stdin.end();await bridge.closed;}await fixture.close();}
