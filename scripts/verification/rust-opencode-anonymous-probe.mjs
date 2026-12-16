import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';
import {digest} from './opencode-frequency-fixture.mjs';

const exe=path.resolve(process.argv[2]),output=path.resolve(process.argv[3]);
fs.mkdirSync(output,{recursive:true});const root=fs.mkdtempSync(path.join(output,'case-'));
const project=path.join(root,'workspace'),app=path.join(root,'application');
fs.mkdirSync(project);fs.mkdirSync(path.join(app,'.reverie'),{recursive:true});
execFileSync('git',['init','-q',project],{windowsHide:true});
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,
  stream_responses:false,api_max_retries:0,active_model_source:'opencode',
  opencode:{client_preset:'opencode',timeout:30,max_tokens:32}}));
const bridge=startBridge(exe,project,app,{OPENCODE_API_KEY:'',OPENCODE_TOKEN:'',
  HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:''});
const actions=[],request=async(action,payload={})=>{
  const started=new Date().toISOString(),r=await bridge.request(action,{projectRoot:project,...payload},60000);
  actions.push({action,payload,started,finished:new Date().toISOString(),reply:r});return r;
};
try{
  await bridge.ready;await request('initialize');
  const catalog=await request('refreshModelSources',{source:'opencode'});
  assert.equal(catalog.type,'models');const source=catalog.models.sources.find(s=>s.id==='opencode');
  assert.equal(source.catalog_live,true,JSON.stringify(catalog));
  const model=source.models.find(m=>m.id==='big-pickle'&&m.selectable);
  assert(model,'The explicitly requested anonymous test model must be present in the current API; do not silently substitute');
  const selection=await request('selectModel',{source:'opencode',modelId:model.id});assert.equal(selection.type,'model.selected');
  const session=(await request('createSession',{name:'Anonymous OpenCode official probe'})).session.id;
  const inference=await request('runPrompt',{sessionId:session,runId:'anonymous-official',prompt:'Reply only OK.',noIndex:true,stream:false});
  const transcript=await request('getSession',{sessionId:session});
  await request('shutdown');assert.equal((await bridge.closed).code,0);
  const successful=inference.type==='prompt.result'&&inference.result?.success===true&&transcript.session.messages.some(m=>m.role==='assistant');
  const report={catalog_verified:true,inference_successful:successful,credentials:'None supplied; OpenCode credential environment explicitly empty',
    model:model.id,model_count:source.models.length,executable:exe,exe_sha256:digest(fs.readFileSync(exe)),actions,
    scope:'Official live API and actual release-kernel anonymous inference attempt; refusals and free-usage limits remain external outcomes'};
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2));
  console.log(JSON.stringify({root,catalog_verified:true,inference_successful:successful,inference_type:inference.type}));
}catch(error){fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:String(error.stack||error),actions},null,2));throw error;}
finally{if(!bridge.child.stdin.destroyed)bridge.child.stdin.end();await bridge.closed;}
