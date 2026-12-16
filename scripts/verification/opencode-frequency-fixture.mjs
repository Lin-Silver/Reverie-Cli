import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {execFileSync} from 'node:child_process';

export const digest = value => crypto.createHash('sha256').update(value).digest('hex');
export const summary = 'Summary:\n\n1. **Primary Request and Intent:**\n- Preserve immutable original messages and continue the verified task.\n\n9. **Immediate Next Step and Resume Instructions:**\n- Continue from the preserved tool results without executing tools twice.';
export const sleep = ms => new Promise(resolve => setTimeout(resolve,ms));
export async function until(predicate,label,ms=20000) {
  const end=Date.now()+ms;
  while(Date.now()<end){if(await predicate())return;await sleep(30);}
  throw new Error('Timed out: '+label);
}

export async function fixture(output) {
  fs.mkdirSync(output,{recursive:true});
  const root=fs.mkdtempSync(path.join(output,'case-'));
  const project=path.join(root,'workspace'), app=path.join(root,'application');
  fs.mkdirSync(project);fs.mkdirSync(path.join(app,'.reverie'),{recursive:true});
  execFileSync('git',['init','-q',project],{windowsHide:true});
  fs.writeFileSync(path.join(project,'read-a.txt'),'ORIGINAL_TOOL_RESULT_A');
  fs.writeFileSync(path.join(project,'read-b.txt'),'ORIGINAL_TOOL_RESULT_B');
  const traffic=[],state={catalog:'normal',mode:'answer',round:0,summaryCount:0,
    expectedPreset:null,retryRemaining:0,held:null,failure:null};
  let origin='';
  const models=()=>[
    ...[['fresh-chat','chat-completions','openai'],['fresh-responses','responses','responses'],
       ['fresh-anthropic','messages','anthropic']].map(([id,api,route])=>({
      id,name:id,type:'chat',recommended_api:api,
      api:{[api]:{base_url:origin+'/native/'+route}},
      limit:{context:200000,output:8192},
      modalities:{input:['text','image/png'],output:['text']},
      capabilities:{tools:{supported:true},reasoning:state.reasoning?{supported:true,effort:['low','high']}:{supported:false}}
    })),
    {id:'unrecognized-new',recommended_api:'future-protocol'},
    {id:'embedding-new',type:'embedding',recommended_api:'embeddings'}
  ];
  function send(response,body){
    response.writeHead(200,{'content-type':'application/json'});
    response.end(JSON.stringify(body));
  }
  function answer(response,body,text,calls=[]){
    if(body.model==='fresh-responses'){
      const output=[{type:'message',id:'msg-fixture',role:'assistant',content:[{type:'output_text',text}]}];
      if(calls.length)output.push(...calls.map(call=>({type:'function_call',id:'item-'+call.id,
        call_id:call.id,name:call.function.name,arguments:call.function.arguments,status:'completed'})));
      return send(response,{id:'response-fixture',status:'completed',output,usage:{input_tokens:10,output_tokens:5}});
    }
    if(body.model==='fresh-anthropic'){
      return send(response,{id:'msg-fixture',type:'message',role:'assistant',
        content:[{type:'text',text},...calls.map(call=>({type:'tool_use',id:call.id,
          name:call.function.name,input:JSON.parse(call.function.arguments)}))],
        stop_reason:calls.length?'tool_use':'end_turn',usage:{input_tokens:10,output_tokens:5}});
    }
    if(body.stream){
      response.writeHead(200,{'content-type':'text/event-stream'});
      if(calls.length){
        response.write('data: '+JSON.stringify({choices:[{delta:{tool_calls:calls.map((c,i)=>({...c,index:i}))}}]})+'\n\n');
      }else{
        for(const chunk of [text.slice(0,2),text.slice(2,4),text.slice(4)])
          response.write('data: '+JSON.stringify({choices:[{delta:{content:chunk}}]})+'\n\n');
      }
      response.write('data: '+JSON.stringify({choices:[{delta:{},finish_reason:calls.length?'tool_calls':'stop'}]})+'\n\n');
      return response.end('data: [DONE]\n\n');
    }
    send(response,{choices:[{message:{role:'assistant',content:text, ...(calls.length?{tool_calls:calls}:{})},
      finish_reason:calls.length?'tool_calls':'stop'}],usage:{prompt_tokens:10,completion_tokens:5}});
  }
  const server=http.createServer(async(request,response)=>{
    try{
      let raw='';for await(const bytes of request)raw+=bytes;
      const body=raw?JSON.parse(raw):null;
      const headers={...request.headers};
      for(const key of ['authorization','x-api-key','x-goog-api-key','x-fixture-private'])if(headers[key])headers[key]='[fixture credential]';
      traffic.push({method:request.method,path:request.url,headers,body,sha256:digest(raw),mode:state.mode,catalog:state.catalog});
      if(state.expectedPreset){
        const prefix={opencode:'opencode/',reverie:'Reverie-Cli/',codex:'codex_cli_rs/','claude-code':'claude-cli/'}[state.expectedPreset];
        assert(request.headers['user-agent']?.startsWith(prefix),'Actual User-Agent must match '+state.expectedPreset);
      }
      assert(!raw.includes('OPENCODE_FIXTURE_SECRET'),'Credential must not appear in JSON body');
      if(request.method==='GET'){
        assert.equal(request.url,'/catalog/models');
        if(state.catalog==='timeout'){return;}
        if(state.catalog==='error'){response.writeHead(503);response.end('{}');return;}
        if(state.catalog==='malformed'){response.writeHead(200);response.end('not-json');return;}
        let rows=state.catalog==='empty'?[]:models();
        if(state.catalog==='removed')rows=rows.filter(row=>row.id!=='fresh-chat');
        if(state.catalog==='added')rows.push({...rows[0],id:'brand-new-live-id',name:'Brand new live API model'});
        return send(response,{data:rows});
      }
      const route={ 'fresh-chat':'/native/openai/chat/completions','fresh-responses':'/native/responses/responses',
        'fresh-anthropic':'/native/anthropic/messages','brand-new-live-id':'/native/openai/chat/completions'}[body.model];
      assert.equal(request.url,route,'Use the API supplied base and protocol endpoint without adding /v1');
      if(body.model==='fresh-anthropic'){
        assert.equal(request.headers['x-api-key'],'OPENCODE_FIXTURE_SECRET');
        assert.equal(request.headers['anthropic-version'],'2023-06-01');
      } else assert.equal(request.headers.authorization,'Bearer OPENCODE_FIXTURE_SECRET');
      const isSummary=JSON.stringify(body).includes("You are Reverie's Context Compaction Engine");
      if(isSummary){
        state.summaryCount++;
        if(state.mode==='hold-summary'){state.held=response;state.releaseHeld=()=>answer(response,body,summary);return;}
        if(state.mode==='fail-summary'){response.writeHead(503);response.end('{}');return;}
        return answer(response,body,summary);
      }
      if(state.retryRemaining>0){state.retryRemaining--;response.writeHead(503);response.end('{}');return;}
      if(state.mode==='hold'){state.held=response;return;}
      if(state.mode==='fail'){response.writeHead(400);response.end('{}');return;}
      if(state.mode==='tool'&&state.round++<3){
        const calls=['a','b'].map(id=>({id:'batch-'+state.round+'-'+id,type:'function',
          function:{name:'read_file',arguments:JSON.stringify({path:'read-'+id+'.txt'})}}));
        return answer(response,body,'',calls);
      }
      const text=state.mode==='long'?'Durable fixture evidence. '.repeat(80):'VERIFIED_OK';
      answer(response,body,text);
    } catch(error){state.failure=error;response.writeHead(500);response.end('{}');}
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  origin='http://127.0.0.1:'+server.address().port;
  const configPath=path.join(app,'.reverie','config.json');
  fs.writeFileSync(configPath,JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,
    api_max_retries:0,api_initial_backoff:0,active_model_source:'opencode',
    opencode:{api_url:origin+'/catalog',api_key_env:'REVERIE_OPENCODE_FIXTURE_KEY',
      selected_model_id:'fresh-chat',timeout:2},
    compaction_message_mode:false,compaction_message_threshold:95}));
  const environment={REVERIE_OPENCODE_FIXTURE_KEY:'OPENCODE_FIXTURE_SECRET',OPENCODE_API_KEY:'',
    OPENCODE_TOKEN:'',NVIDIA_API_KEY:'',MODELSCOPE_API_KEY:'',NO_PROXY:'127.0.0.1,localhost'};
  return {root,project,app,configPath,origin,traffic,state,environment,models,
    save(){fs.writeFileSync(path.join(root,'http.json'),JSON.stringify(traffic,null,2));},
    async close(){server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}};
}

