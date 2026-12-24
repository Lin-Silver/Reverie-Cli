import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {startBridge} from './rust-bridge-client.mjs';

export const sampledText='EXACT_SAMPLED_RESPONSE  中文😀\r\n  ';
export const formContent={answer:'  public answer\r\n中文😀  ',count:7};
export const elicitationFormatCases={
  email:{valid:'approved@example.test',invalid:'not-an-email'},
  uri:{valid:'https://example.test/path?q=1',invalid:'not a uri'},
  date:{valid:'2024-02-29',invalid:'2023-02-29'},
  'date-time':{valid:'2024-02-29T12:34:56Z',invalid:'2024-02-30T12:34:56Z'},
};
export const samplingOptionsCases={
  'sampling-gemini-request-cap':{model:'fixture-callback-gemini-request',configuredCap:4096,cap:64},
  'sampling-gemini-lower-cap':{model:'fixture-callback-gemini-lower',configuredCap:7,cap:7,overrideOptions:false},
  'sampling-gemini-default-options':{model:'fixture-callback-gemini-default',cap:64},
};
export const samplingStopCases={
  'sampling-anthropic-stop-sequence':{model:'fixture-callback-anthropic-stop',transport:'anthropic',finishReason:'stop_sequence',stopReason:'stopSequence'},
  'sampling-native-custom-stop':{model:'fixture-callback-model',transport:'openai-chat',finishReason:'fixture-native-stop',stopReason:'fixture-native-stop'},
  'sampling-native-missing-stop':{model:'fixture-callback-model',transport:'openai-chat'},
};
const scenarios=new Set(['sampling-success','sampling-decline','sampling-text','sampling-response-decline','sampling-stop','sampling-parent-finishes','sampling-cancel','sampling-response-cancel','elicitation-success','elicitation-text','elicitation-decline','elicitation-cancel','elicitation-stop','elicitation-invalid','sampling-timeout','elicitation-timeout','sampling-response-stop','elicitation-response-stop','sampling-question-cancel','elicitation-question-cancel']);
for(const format of Object.keys(elicitationFormatCases))for(const outcome of ['valid','invalid'])scenarios.add(`elicitation-format-${format}-${outcome}`);
for(const name of Object.keys(samplingOptionsCases))scenarios.add(name);
for(const name of Object.keys(samplingStopCases))scenarios.add(name);
for(const suffix of ['two','decline','withheld','failed','missing','invalid'])scenarios.add('sampling-usage-'+suffix);
const event=value=>`event: message\ndata: ${JSON.stringify(value)}\n\n`;

// First-party loopback producer, preserving the c04 mcp-host-callbacks-process.mjs wire contract.
// These controls operate the fixture server only; every product action still crosses the actual Host.
export async function callbackFixture(destination,executable){
  const root=path.resolve(destination);assert(!fs.existsSync(root));fs.mkdirSync(root,{recursive:true});
  const appRoot=path.join(root,'app'),projectRoot=path.join(root,'project'),user=path.join(root,'user'),runtimeRoot=path.join(root,'desktop');
  for(const directory of [path.join(appRoot,'.reverie'),projectRoot,user,runtimeRoot,path.join(root,'tmp')])fs.mkdirSync(directory,{recursive:true});
  const environment={HOME:user,USERPROFILE:user,TEMP:path.join(root,'tmp'),TMP:path.join(root,'tmp'),NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:''};
  let state,failure;const cases=[],setup=[];
  const select=name=>{assert(scenarios.has(name));assert(!state?.parent||state.parent.writableEnded||state.parent.destroyed,'The previous native parent request must end or its connection must close before the next case.');state={name,wire:[],model:[],callbackReplies:[],parentCalls:0,inference:0};cases.push(state);};
  select('sampling-success');
  const snapshot=()=>JSON.parse(JSON.stringify(state,(key,value)=>['parent','finishParent'].includes(key)?undefined:value));
  const server=http.createServer(async(request,response)=>{
    try{
      const url=new URL(request.url,'http://127.0.0.1');
      if(request.method==='GET'&&url.pathname.startsWith('/fixture/')){
        if(url.pathname==='/fixture/case')select(url.searchParams.get('name'));
        else if(url.pathname==='/fixture/finish-parent'){assert(state.finishParent);state.finishParent();}
        else assert.equal(url.pathname,'/fixture/state');
        response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify(snapshot()));return;
      }
      if(request.method==='DELETE'){response.writeHead(200);response.end();return;}
      let bytes='';for await(const chunk of request)bytes+=chunk;const body=JSON.parse(bytes);state.wire.push({url:request.url,body});
      if(request.url==='/v1/chat/completions'){
        state.model.push(body);const sampling=body.messages.some(message=>JSON.stringify(message.content).includes('EXACT_SAMPLING_INPUT'));let message;
        if(sampling){assert.equal(body.tools?.length??0,0);assert.equal(body.max_tokens,64);assert(!JSON.stringify(body.messages).includes('LOCAL_HISTORY_MUST_STAY_LOCAL'));message={role:'assistant',content:sampledText};state.inference++;}
        else if(body.messages.at(-1)?.role==='tool')message={role:'assistant',content:'Parent tool completed.'};
        else{const tool=body.tools.find(tool=>tool.function.name.endsWith('_request_callback'));assert(tool);message={role:'assistant',content:'',tool_calls:[{id:'parent-call-'+state.name,type:'function',function:{name:tool.function.name,arguments:'{}'}}]};}
        const reason=message.tool_calls?'tool_calls':sampling&&samplingStopCases[state.name]?samplingStopCases[state.name].finishReason:'stop';
        const choice={message,...(reason===undefined?{}:{finish_reason:reason})};
        let usage;
        if(state.name.startsWith('sampling-usage-')){
          if(sampling&&state.name==='sampling-usage-failed'){
            response.writeHead(400,{'content-type':'application/json'});
            response.end(JSON.stringify({error:{message:'Deliberate fixture failure.'}}));return;
          }
          if(!sampling)usage={prompt_tokens:7,completion_tokens:3};
          else if(state.name==='sampling-usage-invalid')usage={prompt_tokens:11,completion_tokens:2,total_tokens:1};
          else if(state.name!=='sampling-usage-missing')usage=state.inference===1
            ?{prompt_tokens:11,completion_tokens:2}:{prompt_tokens:17,completion_tokens:5};
        }
        response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify({choices:[choice],usage}));return;
      }
      if(request.url==='/v1/messages'){
        const stopCase=samplingStopCases[state.name];assert.equal(stopCase?.transport,'anthropic');assert.equal(body.model,stopCase.model);assert.equal(body.stream,false);state.model.push(body);
        const sampling=body.messages.some(message=>JSON.stringify(message.content).includes('EXACT_SAMPLING_INPUT'));let content,reason;
        if(sampling){assert.equal(body.tools?.length??0,0);assert.equal(body.max_tokens,64);assert.deepEqual(body.stop_sequences,['MCP_STOP_中文😀']);assert(!JSON.stringify(body.messages).includes('LOCAL_HISTORY_MUST_STAY_LOCAL'));content=[{type:'text',text:sampledText}];reason=stopCase.finishReason;state.inference++;}
        else if(body.messages.at(-1)?.content.some(part=>part.type==='tool_result')){content=[{type:'text',text:'Parent tool completed.'}];reason='end_turn';}
        else{const tool=body.tools.find(tool=>tool.name.endsWith('_request_callback'));assert(tool);content=[{type:'tool_use',id:'parent-call-'+state.name,name:tool.name,input:{}}];reason='tool_use';}
        const reply={id:'fixture-message-'+state.model.length,type:'message',role:'assistant',model:body.model,content,stop_reason:reason,usage:{input_tokens:10,output_tokens:8}};
        if(reason==='stop_sequence')reply.stop_sequence='MCP_STOP_中文😀';
        response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify(reply));return;
      }
      if(url.pathname.startsWith('/v1beta/models/')&&url.pathname.endsWith(':generateContent')){
        assert(samplingOptionsCases[state.name]);state.model.push(body);
        const sampling=body.contents.some(message=>JSON.stringify(message.parts).includes('EXACT_SAMPLING_INPUT'));let parts;
        if(sampling){assert.equal(body.tools?.length??0,0);assert(!JSON.stringify(body.contents).includes('LOCAL_HISTORY_MUST_STAY_LOCAL'));parts=[{text:sampledText}];state.inference++;}
        else if(body.contents.at(-1)?.parts.some(part=>part.functionResponse))parts=[{text:'Parent tool completed.'}];
        else{const tool=body.tools.flatMap(group=>group.functionDeclarations??[]).find(tool=>tool.name.endsWith('_request_callback'));assert(tool);parts=[{functionCall:{id:'parent-call-'+state.name,name:tool.name,args:{}}}];}
        response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify({candidates:[{content:{role:'model',parts},finishReason:'STOP'}]}));return;
      }
      assert.equal(request.url,'/mcp');
      if(!body.method){state.callbackReplies.push(body);response.writeHead(202);response.end();assert.equal(body.id,state.callbackId);
        if(state.name==='sampling-usage-two'&&state.callbackReplies.length===1){
          state.callbackId='second-'+state.callbackId;
          state.parent.write(event({jsonrpc:'2.0',id:state.callbackId,method:'sampling/createMessage',params:state.secondParams}));
        }else if(state.parent&&!state.parent.writableEnded){
          state.parent.end(event({jsonrpc:'2.0',id:state.parentId,result:{content:[{type:'text',text:'Parent callback settled.'}]}}));
        }
        return;
      }
      if(body.method.startsWith('notifications/')){response.writeHead(202);response.end();return;}
      let result;
      if(body.method==='initialize'){state.capabilities=body.params.capabilities;result={protocolVersion:body.params.protocolVersion,serverInfo:{name:'Synthetic first-party Host callbacks',version:'1'},capabilities:{tools:{}}};}
      else if(body.method==='tools/list')result={tools:[{name:'request_callback',description:'Synthetic bounded callback fixture',inputSchema:{type:'object',additionalProperties:false}}]};
      else if(body.method==='tools/call'){
        state.parentCalls++;state.parent=response;state.parentId=body.id;state.callbackId='callback-'+state.name;const active=state;response.once('finish',()=>{active.parent_finished_at=new Date().toISOString();});response.once('close',()=>{active.parent_closed_at=new Date().toISOString();active.parent_writable_ended=response.writableEnded;active.parent_destroyed=response.destroyed;});response.writeHead(200,{'content-type':'text/event-stream'});
        const sampling=state.name.startsWith('sampling'),params=sampling?{messages:[{role:'user',content:{type:'text',text:'  EXACT_SAMPLING_INPUT\r\n中文😀  '}}],maxTokens:64,includeContext:'none'}:{message:'Review a synthetic public answer.',requestedSchema:{type:'object',properties:{answer:{type:'string'},count:{type:'integer'}},required:['answer','count']}};
        const format=Object.keys(elicitationFormatCases).find(format=>state.name===`elicitation-format-${format}-valid`||state.name===`elicitation-format-${format}-invalid`);
        if(format)params.requestedSchema.properties.answer.format=format;
        if(samplingOptionsCases[state.name]&&samplingOptionsCases[state.name].overrideOptions!==false){params.temperature=0.25;params.stopSequences=['MCP_STOP_中文😀'];}
        if(samplingStopCases[state.name]?.transport==='anthropic')params.stopSequences=['MCP_STOP_中文😀'];
        if(state.name==='sampling-usage-two')state.secondParams=params;
        response.write(event({jsonrpc:'2.0',id:state.callbackId,method:sampling?'sampling/createMessage':'elicitation/create',params}));
        if(state.name==='sampling-parent-finishes')state.finishParent=()=>response.end(event({jsonrpc:'2.0',id:body.id,result:{content:[{type:'text',text:'Parent finished before review.'}]}}));return;
      }else throw Error('Unexpected fixture method '+body.method);
      response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify({jsonrpc:'2.0',id:body.id,result}));
    }catch(error){failure=error;response.destroy(error);}
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const base=`http://127.0.0.1:${server.address().port}`;
  const geminiModels=Object.values(samplingOptionsCases).map(item=>({model:item.model,provider:'gemini',base_url:base+'/v1beta',max_tokens:512,max_context_tokens:32000,temperature:0.5,stop:['OLD_TOP_STOP'],...(Object.hasOwn(item,'configuredCap')?{extra_body:{generationConfig:{maxOutputTokens:item.configuredCap,temperature:0.75,stopSequences:['OLD_GEMINI_STOP'],topK:17,thinkingConfig:{thinkingBudget:0}}}}:{})}));
  fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({auto_index:false,stream_responses:false,api_max_retries:0,models:[{model:'fixture-callback-model',provider:'openai-chat',base_url:base+'/v1',max_tokens:512,max_context_tokens:32000},...geminiModels,{model:'fixture-callback-anthropic-stop',provider:'anthropic',base_url:base+'/v1',max_tokens:512,max_context_tokens:32000}],active_model_source:'standard',active_model_index:0,security:{permission_level:'full_control',permission_mode:'strict',strict_allow_read_only:false}}));
  fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
  let bridge;
  try{
    bridge=startBridge(executable,projectRoot,appRoot,environment);await bridge.ready;
    const request=async(action,payload={})=>{const reply=await bridge.request(action,payload);setup.push({action,payload,reply});assert.notEqual(reply.type,'error',JSON.stringify(reply));return reply;};
    await request('initialize');const configured=await request('configureMcp',{name:'host-callbacks',configuration:{type:'http',url:base+'/mcp',enabled:true,trust:false,timeout:15000}}),entry=configured.servers.find(item=>item.name==='host-callbacks');assert(entry);
    await request('setMcpTrust',{name:entry.name,trusted:true,fingerprint:entry.fingerprint});await request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;
    return {root,appRoot,projectRoot,runtimeRoot,environment,base,select,snapshot,assertHealthy(){if(failure)throw failure;},close:async()=>{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));fs.writeFileSync(path.join(root,'fixture-audit.json'),JSON.stringify({setup,cases:JSON.parse(JSON.stringify(cases,(key,value)=>['parent','finishParent'].includes(key)?undefined:value)),failure:failure?.stack},null,2)+'\n');}};
  }catch(error){if(bridge){bridge.child.stdin.end();await bridge.closed;}server.closeAllConnections();await new Promise(resolve=>server.close(resolve));throw error;}
}
