import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';
import {observeTerminal} from './rust-connectors-tui-output.mjs';

const [binary,destination]=process.argv.slice(2);assert(binary&&destination,'Supply release EXE and new output directory');
const executable=path.resolve(binary),root=path.resolve(destination),require=createRequire(import.meta.url),sha=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
assert(!fs.existsSync(root));fs.mkdirSync(root,{recursive:true});
const project=path.join(root,'project'),app=path.join(root,'app');for(const directory of [path.join(project,'.reverie'),path.join(app,'.reverie')])fs.mkdirSync(directory,{recursive:true});
const script=path.join(project,'lsp-fixture.mjs'),secret='TUI_SYNTHETIC_LSP_SECRET';fs.writeFileSync(script,'process.stdin.resume();\n');
fs.writeFileSync(path.join(project,'.reverie/lsp.json'),JSON.stringify({fixture:{command:process.execPath,args:[script,'--token',secret],cwd:project,env:{TUI_API_KEY:secret},extensions:['.rs'],language_id:'rust'}}));
const requests=[],steps=new Map(),checks=[],native=[];let failure,bridge,terminal,exit,output='',fixtureFailure;
const tool=(name,args)=>({role:'assistant',content:null,tool_calls:[{id:`tui-${requests.length}`,type:'function',function:{name,arguments:JSON.stringify(args)}}]});
const server=http.createServer(async(req,res)=>{try{
 assert.equal(req.url,'/v1/chat/completions');let bytes='';for await(const chunk of req)bytes+=chunk;const body=JSON.parse(bytes),prompt=body.messages.findLast(message=>message.role==='user')?.content,mode=typeof prompt==='string'?prompt.match(/TUI_TRUST_(custom|selected|cancel|stop)/)?.[1]:undefined;assert(mode);
 const step=steps.get(mode)||0;steps.set(mode,step+1);requests.push({mode,step,body});let message;
 if(step===0)message=tool('evolution_feedback',{action:'propose',feedback:`Preserve explicit terminal ${mode} confirmation`});
 else if(step===1){const result=JSON.parse(body.messages.at(-1).content);assert.equal(result.success,true);message=tool('learning_feedback',{action:'apply',proposal_id:result.data.proposal.id,force:true,confirmed:true,approved:true});}
 else{assert.equal(step,2);const result=JSON.parse(body.messages.at(-1).content);assert.equal(result.success,mode==='selected',JSON.stringify(result));message={role:'assistant',content:`TUI_TRUST_DONE_${mode}`};}
 if(body.stream){const delta=message.tool_calls?{tool_calls:message.tool_calls.map((call,index)=>({...call,index}))}:{content:message.content};res.writeHead(200,{'content-type':'text/event-stream'});res.end(`data: ${JSON.stringify({choices:[{index:0,delta,finish_reason:message.tool_calls?'tool_calls':'stop'}]})}\n\ndata: [DONE]\n\n`);}else{res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));}
}catch(error){fixtureFailure=error;res.destroy(error);}});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({mode:'reverie',auto_index:false,stream_responses:false,api_max_retries:0,models:[{model:'tui-trusted',profile_id:'tui-trusted',provider:'openai-chat',base_url:`http://127.0.0.1:${server.address().port}/v1`,api_key:'TUI_FIXTURE'}],active_model_source:'standard',active_model_index:0,security:{permission_mode:'full_access',permission_level:'workspace_write'}}));
const pty=require(path.resolve('ReverieCli-ui/node_modules/node-pty')),{Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display=new Terminal({allowProposedApi:true,cols:110,rows:30,scrollback:8000}),rendered=observeTerminal(display),replies=display.onData(bytes=>terminal?.write(bytes));
const save=(name,value)=>fs.writeFileSync(path.join(root,name),JSON.stringify(value,null,2));
async function wait(condition,label){const deadline=Date.now()+15000;while(Date.now()<deadline){assert.ifError(fixtureFailure);if(await condition())return;await delay(25);}throw Error(`Timed out: ${label}; exit=${JSON.stringify(exit)}`);}
async function command(text,expected){await wait(rendered.settled,'Settled editor');terminal.write('\x15');await delay(60);const before=rendered.checkpoint();terminal.write(text+'\r');if(expected)await wait(()=>rendered.freshText(before).includes(expected),expected);return before;}
async function request(action,payload={}){const result=await bridge.request(action,{projectRoot:project,...payload});native.push({action,payload,result});assert.notEqual(result.type,'error',JSON.stringify(result));return result;}
const inspect=async()=>(await request('getLspStatus')).servers.find(item=>item.server_id==='manual:fixture');
try{
 bridge=startBridge(executable,project,app);await bridge.ready;const state=(await request('initialize')).state;
 terminal=pty.spawn(executable,['--project',project,'--no-index'],{cwd:project,name:'xterm-256color',cols:110,rows:30,useConptyDll:true,env:{...process.env,REVERIE_APP_ROOT:app,NO_PROXY:'127.0.0.1,localhost'}});terminal.onData(bytes=>{output+=bytes;rendered.write(bytes);});terminal.onExit(value=>{exit=value;});await wait(()=>rendered.screen().includes('Use /help for commands'),'TUI startup');
 await command('/context lsp trust manual:fixture','Trust manual:fixture at the reviewed identity?');terminal.write('\r');await wait(()=>!rendered.viewport().includes('Trust manual:fixture at the reviewed identity?'),'Default trust cancellation');assert.equal((await inspect()).trusted,false);
 await command('/context lsp trust manual:fixture','Trust manual:fixture at the reviewed identity?');terminal.write('\x1b[B\r');await wait(async()=>(await inspect()).trusted,'Explicit trust');assert.equal((await inspect()).enabled,false);assert(!output.includes(secret));checks.push('ConPTY trust defaults to Cancel, exposes redacted fixed identity and does not enable the server.');
 await command('/context lsp enable manual:fixture');await wait(async()=>(await inspect()).enabled,'Explicit enable');
 fs.appendFileSync(script,'// actual terminal identity change\n');await command('/context lsp review manual:fixture','approval_invalidated');assert.equal((await inspect()).trusted,false);checks.push('Separate terminal enable and actual script-byte invalidation use the real project authorization store.');
 await command('/context lsp trust manual:fixture','Trust manual:fixture at the reviewed identity?');terminal.write('\x1b[B\r');await wait(async()=>(await inspect()).trusted,'Reapprove changed identity');await command('/context lsp revoke manual:fixture');await wait(async()=>!(await inspect()).trusted,'Revoke');checks.push('Explicit reapproval and revocation update native status without installing or starting a language process.');
 for(const mode of ['custom','selected','cancel','stop']){
  await command('TUI_TRUST_'+mode,'Apply this exact learning proposal despite its current validation status?');
  assert(rendered.screen().includes(`Preserve explicit terminal ${mode} confirmation`),'Exact proposal review details are visible in terminal scrollback');
  assert(/›\s*3\s*Write a custom answer/.test(rendered.viewport()),'Trusted question starts on the empty custom answer');
  terminal.write('\r');await wait(()=>rendered.viewport().includes('Select an option explicitly or write an answer'),'Empty Enter cannot authorize');
  if(mode==='selected')terminal.write('\x1b[A\x1b[A\r');else if(mode==='custom')terminal.write('Apply this proposal\r');else terminal.write(mode==='cancel'?'\x1b':'\x03');
  if(mode==='stop')await wait(()=>!rendered.viewport().includes('Apply this exact learning proposal'),'Stop closes question');else await wait(()=>rendered.screen().includes('TUI_TRUST_DONE_'+mode),'Native question result');
  checks.push(`Trusted ${mode}: empty Enter grants nothing and the explicit terminal action reaches the real native workflow.`);
 }
 await command('/quit');await wait(()=>exit,'Natural terminal exit');assert.equal(exit.exitCode,0);
 const db=new DatabaseSync(path.toNamespacedPath(path.join(state.workspace.project_data_dir,'memory/rust-3.0.sqlite3')),{readOnly:true});try{const proposals=db.prepare('SELECT payload FROM memory_proposals').all().map(row=>JSON.parse(row.payload)),memories=db.prepare('SELECT payload FROM memories').all().map(row=>JSON.parse(row.payload));assert.equal(proposals.filter(item=>item.status==='applied').length,1);assert.equal(memories.filter(item=>item.provenance==='user_confirmed_feedback').length,1);save('memory-readback.json',{proposals,memories});}finally{db.close();}
 await request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
 bridge=startBridge(executable,project,app);await bridge.ready;await request('initialize');assert.equal((await inspect()).trusted,false);await request('shutdown');assert.equal((await bridge.closed).code,0);bridge=undefined;
 checks.push('ConPTY exits naturally; SQLite contains exactly one applied proposal and restart preserves revoked trust without replay.');assert.equal(requests.length,11);assert(!output.includes(secret));
 save('report.json',{passed:true,executable,sha256:sha(executable),checks,exit,scope:'Native Windows ConPTY, local LSP authorization and trusted MemoryOS questions only; no joint release or OS IME/DPI claim.'});console.log(JSON.stringify({passed:true,checks:checks.length,root}));
}catch(error){failure=error;save('failed.json',{passed:false,error:String(error.stack||error),checks,exit});console.error(error);process.exitCode=1;}
finally{save('provider-requests.json',requests);save('sdk.json',native);fs.writeFileSync(path.join(root,'terminal.txt'),output);fs.writeFileSync(path.join(root,'screen.txt'),rendered.screen());replies.dispose();display.dispose();if(terminal&&!exit)terminal.kill();if(bridge&&bridge.child.exitCode===null)bridge.child.kill();server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
