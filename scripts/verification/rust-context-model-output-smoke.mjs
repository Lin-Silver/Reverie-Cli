import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArgument, outputArgument] = process.argv.slice(2);
if (!exeArgument || !outputArgument) throw Error('Usage: node rust-context-model-output-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(exeArgument), output = path.resolve(outputArgument);
fs.mkdirSync(output, {recursive:true});
const root = fs.mkdtempSync(path.join(output,'case-'));
const project = path.join(root,'project'), app = path.join(root,'app');
for (const directory of [project,path.join(app,'.reverie')]) fs.mkdirSync(directory,{recursive:true});
const body = '/// 持久化😀证据\npub fn persist() {\n    let marker = "actual source";\n}\n';
fs.writeFileSync(path.join(project,'journal.rs'),body);
const sha = bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
const chineseBody = '海棠温室收货手册。\n雨水账本记录实际回执。\n';
fs.writeFileSync(path.join(project,'journal.txt'),chineseBody);
fs.writeFileSync(path.join(project,'distractor.txt'),'海棠温室访客日志。\n');
const fixtures = [
  { label:'exact file', body, query:{query_type:'file',query:'journal.rs'} },
  { label:'unspaced Han', body:chineseBody, query:{query_type:'task',query:'海棠温室收货雨水账本'} },
].map(fixture=>({...fixture,fileSha:sha(Buffer.from(fixture.body))}));
const requests = [], checks = [], raw = [], exits = [];
let bridge, stage, providerFailure, data;
const server = http.createServer(async(request,response)=>{
  try {
    let text='';for await (const bytes of request) text+=bytes;
    const value=JSON.parse(text);requests.push(value);
    let message;
    if(value.messages.at(-1).role==='tool') {
      const actual=value.messages.at(-1).content;
      assert(actual.includes(stage.body.trimEnd()),'Actual Provider tool content does not contain contiguous source lines');
      assert(actual.includes(stage.fileSha),'Actual Provider tool content lacks the file identity');
      assert(actual.includes('[REVERIE CONTEXT ENGINE]'));
      assert(Math.floor(Array.from(actual).length/4)<=512,'Actual complete model text exceeds its tool budget');
      stage.content=actual;
      message={role:'assistant',content:'Verified actual Context model text.'};
    } else {
      assert(value.tools.some(tool=>tool.function.name==='codebase-retrieval'));
      message={role:'assistant',content:null,tool_calls:[{id:'context-raw',type:'function',function:{name:stage.alias,
        arguments:JSON.stringify({...stage.query,max_tokens:512,include_body:true})}}]};
    }
    response.writeHead(200,{'content-type':'application/json'});
    response.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));
  }catch(error){providerFailure=error;response.destroy(error);}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,
  models:[{model:'context-raw-fixture',profile_id:'raw-fixture',provider:'openai-chat',base_url:`http://127.0.0.1:${server.address().port}/v1`,api_key:'LOCAL_CONTEXT_FIXTURE'}],
  active_model_source:'standard',active_model_index:0,security:{permission_level:'workspace_write',permission_mode:'full_access'}}));
try {
  bridge=startBridge(executable,project,app,{NO_PROXY:[process.env.NO_PROXY,'127.0.0.1','localhost'].filter(Boolean).join(',')});
  await bridge.ready;
  const initialized=await bridge.request('initialize',{projectRoot:project});
  assert.equal(initialized.type,'state');data=initialized.state.workspace.project_data_dir;
  assert.equal((await bridge.request('indexWorkspace')).type,'workspace.indexed');
  for(const fixture of fixtures) for(const alias of ['codebase-retrieval','codebase_retrieval']) {
    const session=await bridge.request('createSession',{name:'Actual Context model projection'});
    stage={...fixture,alias};
    const reply=await bridge.request('runPrompt',{sessionId:session.session.id,runId:crypto.randomUUID(),prompt:'Inspect the journal source.',stream:false},60000);
    assert.ifError(providerFailure);assert.equal(reply.type,'prompt.result');assert.equal(reply.result.success,true);
    const db=new DatabaseSync(path.toNamespacedPath(path.join(data,'conversations.sqlite3')),{readOnly:true});
    try {
      const messages=db.prepare('SELECT payload FROM messages WHERE session_id=? ORDER BY sequence').all(session.session.id).map(row=>JSON.parse(row.payload));
      const message=messages.findLast(message=>message.role==='tool');
      assert(message,'Durable original tool result is missing');
      const result=JSON.parse(message.content), legacy=JSON.parse(result.output), projected=result.data.model_context;
      assert.equal(result.success,true);assert(legacy.evidence.some(item=>item.content_hash===stage.fileSha));
      assert.equal(projected.content,stage.content,'Provider must consume the exact product renderer string');
      assert.equal(projected.characters,Array.from(stage.content).length);
      assert.equal(projected.estimated_tokens,Math.floor(projected.characters/4));
      for(const fragment of projected.fragments) {
        const actual=Buffer.from(stage.content).subarray(fragment.context_start_byte,fragment.context_end_byte).toString('utf8');
        assert.equal(actual,fragment.rendered_text);assert.equal(fragment.fragment_sha256,sha(Buffer.from(actual)));
        assert(fragment.end_line-fragment.start_line<72);
      }
      assert(projected.fragments.length);raw.push({session:session.session.id,message,projected});
    } finally {db.close();}
    checks.push(`${alias}: actual Provider raw evidence, complete budget, durable JSON compatibility and fragment byte/digest readback (${stage.label})`);
  }
  await bridge.request('shutdown');exits.push(await bridge.closed);assert.equal(exits[0].code,0);
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({passed:true,checks,executable,executable_sha256:sha(fs.readFileSync(executable)),
    script_sha256:sha(fs.readFileSync(new URL(import.meta.url))),requests:requests.length,exits,
    scope:'Actual Windows Agent/Provider content versus durable JSON ToolResult. Not formal frozen quality or performance.'},null,2));
  console.log(JSON.stringify({passed:true,checks:checks.length,root}));
} catch(error) {
  fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({error:error.stack,provider_error:providerFailure?.stack,checks},null,2));throw error;
} finally {
  fs.writeFileSync(path.join(root,'provider-requests.json'),JSON.stringify(requests,null,2));
  fs.writeFileSync(path.join(root,'independent-readback.json'),JSON.stringify(raw,null,2));
  if(bridge) {fs.writeFileSync(path.join(root,'sdk-events.json'),JSON.stringify(bridge.events,null,2));if(bridge.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}}
  server.closeAllConnections();await new Promise(resolve=>server.close(resolve));
}
