import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {DatabaseSync} from 'node:sqlite';
import {stripVTControlCharacters} from 'node:util';
import {startBridge} from './rust-bridge-client.mjs';
import {fixture,digest,until,sleep} from './opencode-frequency-fixture.mjs';

const exe=path.resolve(process.argv[2]),f=await fixture(path.resolve(process.argv[3]));
const require=createRequire(import.meta.url);
const pty=require(path.resolve('ReverieCli-ui/node_modules/node-pty'));
const {Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display=new Terminal({allowProposedApi:true,cols:120,rows:36,scrollback:2000});
let bridge,terminal,exit,output='',id,dbPath;
const checks=[],refreshRequests=[],protectedHeaders=[],replies=display.onData(data=>terminal?.write(data));
function viewport(){
  const b=display.buffer.active;
  return Array.from({length:display.rows},(_,i)=>b.getLine(b.viewportY+i)?.translateToString(true)||'').join('\n');
}
function scrollback(){
  const b=display.buffer.active;
  return Array.from({length:b.length},(_,i)=>b.getLine(i)?.translateToString(true)||'').join('\n');
}
function saved(){
  const db=new DatabaseSync(path.toNamespacedPath(dbPath),{readOnly:true});
  try{return {metadata:JSON.parse(db.prepare('SELECT metadata FROM conversations WHERE id=?').get(id).metadata),
    rows:db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(r=>({...r}))};}
  finally{db.close();}
}
const assistants=()=>saved().rows.filter(r=>JSON.parse(r.payload).role==='Reverie').length;
async function sdk(action,payload={}){
  const r=await bridge.request(action,{projectRoot:f.project,...payload},30000);
  assert.notEqual(r.type,'error',JSON.stringify(r));return r;
}
async function command(text,check){
  terminal.write(text+'\r');await until(check,text);
  if(f.state.failure)throw f.state.failure;await sleep(100);
}
async function send(text){
  const before=assistants();await command(text,()=>assistants()>before);
  await until(()=>{
    const db=new DatabaseSync(path.toNamespacedPath(dbPath),{readOnly:true});
    try{return db.prepare("SELECT count(*) AS n FROM task_runs WHERE session_id=? AND state='running'").get(id).n===0;}
    finally{db.close();}
  },'terminal task committed');
  await until(()=>stripVTControlCharacters(output).includes('VERIFIED_OK'),'rendered model answer');
}
try{
  bridge=startBridge(exe,f.project,f.app,f.environment);await bridge.ready;
  const init=await sdk('initialize');dbPath=path.join(init.state.workspace.project_data_dir,'conversations.sqlite3');
  const headerConfig=fs.readFileSync(f.configPath);
  for(const name of ['X-OpenCode-Session-Id','X-OpenCode-Session','X-OpenCode-Request',
    'X-OpenCode-Project','X-OpenCode-Parent-Session-Id','X-Parent-Session-Id']){
    const rejection=await bridge.request('setProviderConfig',{projectRoot:f.project,source:'opencode',
      patch:{custom_headers:{[name]:'fixed'}}},30000);
    assert.equal(rejection.type,'error',JSON.stringify(rejection));
    assert.match(JSON.stringify(rejection),/Invalid OpenCode setting: custom_headers/);
    assert.deepEqual(fs.readFileSync(f.configPath),headerConfig);
    protectedHeaders.push({name,rejection});
  }
  assert.equal(f.traffic.length,0,'Reject dynamic metadata overrides before issuing HTTP');
  fs.writeFileSync(path.join(f.root,'protected-headers.json'),JSON.stringify(protectedHeaders,null,2));
  checks.push('Actual SDK rejects all six dynamic metadata overrides without changing configuration or issuing HTTP');
  await sdk('refreshModelSources',{source:'opencode'});
  await sdk('selectModel',{source:'opencode',modelId:'fresh-chat'});
  id=(await sdk('createSession',{name:'OpenCode PTY frequency'})).session.id;
  f.state.mode='long';
  for(let n=0;n<5;n++)await sdk('runPrompt',{sessionId:id,runId:'pty-seed-'+n,prompt:'seed-'+n,noIndex:true});
  await sdk('compactContext',{sessionId:id,keep_last_messages:4});
  f.state.mode='answer';
  await sdk('shutdown');await bridge.closed;bridge=null;
  const environment=Object.fromEntries(Object.entries({...process.env,...f.environment,
    REVERIE_APP_ROOT:f.app,REVERIE_PROJECT_ROOT:f.project}).filter(([,v])=>typeof v==='string'));
  terminal=pty.spawn(exe,['--project',f.project,'--session',id,'--no-index'],
    {name:'xterm-256color',cwd:f.project,cols:display.cols,rows:display.rows,env:environment});
  terminal.onData(data=>{output+=data;display.write(data);});
  terminal.onExit(value=>{exit=value;});
  await until(()=>stripVTControlCharacters(output).includes('Use /help for commands'),'native ConPTY startup');
  await command('/help',()=>{
    const compact=scrollback().replace(/\s+/g,'');
    return compact.includes('/opencodepresetreverie|opencode|codex|claude-code')
      &&compact.includes('/compactionmodeon|off')&&compact.includes('/compactionthreshold<N>');
  });
  fs.writeFileSync(path.join(f.root,'help-screen.txt'),scrollback());
  checks.push('Actual terminal help documents the OpenCode preset and both message-frequency commands');
  await command('/opencode status',()=>viewport().includes('Client preset: opencode'));
  const privateConfig=fs.readFileSync(f.configPath),privateRows=saved().rows;
  await command('/opencode key',()=>viewport().includes('OpenCode API key or env:VARIABLE_NAME'));
  const panelSecret='TUI_PRIVATE_PANEL_FIXTURE';
  terminal.write(panelSecret);
  await until(()=>viewport().includes('*'.repeat(panelSecret.length)),'masked provider credential panel');
  assert(!stripVTControlCharacters(output).includes(panelSecret));
  terminal.write('\x1b');
  await until(()=>!viewport().includes('OpenCode API key or env:VARIABLE_NAME'),'cancel credential panel');
  terminal.write('\x1b[A');
  await until(()=>viewport().includes('/opencode status'),'history skips the credential panel command');
  terminal.write('\x1b[B');
  await until(()=>!viewport().includes('/opencode status'),'restore empty input after history check');
  const argumentSecret='TUI_PRIVATE_ARGUMENT_FIXTURE';
  const privateArgument='/opencode key '+argumentSecret;
  terminal.write(privateArgument);
  await until(()=>viewport().includes('*'.repeat(privateArgument.length)),'masked credential slash arguments before submission');
  assert(!stripVTControlCharacters(output).includes(argumentSecret));
  fs.writeFileSync(path.join(f.root,'private-argument-screen.txt'),viewport());
  terminal.write('\r');
  await until(()=>viewport().includes('Use /opencode ['),'reject credential slash arguments');
  terminal.write('\x1b[A');
  await until(()=>viewport().includes('/opencode status'),'history skips invalid credential arguments');
  assert(!stripVTControlCharacters(output).includes(argumentSecret));
  assert(!scrollback().includes(panelSecret));assert(!scrollback().includes(argumentSecret));
  fs.writeFileSync(path.join(f.root,'private-history-screen.txt'),viewport());
  terminal.write('\x1b[B');
  await until(()=>!viewport().includes('/opencode status'),'restore empty input after invalid credential check');
  assert.deepEqual(fs.readFileSync(f.configPath),privateConfig);
  assert.deepEqual(saved().rows,privateRows);
  checks.push('Real masked OpenCode key entry and rejected secret arguments never echo or enter recalled history; cancelling preserves config and raw messages');
  for(const preset of ['reverie','opencode','codex','claude-code']){
    await command('/opencode preset '+preset,()=>JSON.parse(fs.readFileSync(f.configPath)).opencode.client_preset===preset);
    f.state.expectedPreset=preset;
    const gets=f.traffic.filter(r=>r.method==='GET').length;
    await command('/opencode refresh',()=>f.traffic.filter(r=>r.method==='GET').length>gets&&viewport().includes('Choose model'));
    assert.equal(f.traffic.filter(r=>r.method==='GET').length,gets+1,'One explicit OpenCode refresh issues exactly one catalog GET');
    refreshRequests.push({preset,before:gets,after:f.traffic.filter(r=>r.method==='GET').length});
    terminal.write('\x1b');await until(()=>!viewport().includes('Choose model'),'close refreshed picker');
    await command('/opencode model fresh-chat',()=>saved().metadata.runtime_config.model_ref.model==='fresh-chat');
    await send('PTY preset '+preset);
  }
  checks.push('Actual ConPTY config, exactly one GET per explicit refresh, selection and generation use each saved preset on real HTTP');
  await command('/compaction mode on',()=>saved().metadata.runtime_config.settings.compaction_message_mode===true);
  await command('/compaction threshold 2',()=>saved().metadata.runtime_config.settings.compaction_message_threshold===2);
  const before=f.state.summaryCount;
  await send('PTY frequency cycle one');
  assert.equal(f.state.summaryCount,before+1);
  await send('PTY frequency cycle two');
  assert.equal(f.state.summaryCount,before+1);
  await send('PTY frequency cycle three');
  assert.equal(f.state.summaryCount,before+2);
  await command('/context usage',()=>{
    const compact=viewport().replace(/\s+/g,'');
    return compact.includes('localcontextestimate')&&compact.includes('计次模式1/2originalassistantmessages');
  });
  const audit=saved();for(const row of audit.rows)assert.equal(digest(row.payload),row.digest);
  assert.equal(audit.metadata.runtime_config.settings.compaction_message_mode,true);
  fs.writeFileSync(path.join(f.root,'sqlite-independent-readback.json'),JSON.stringify(audit,null,2));
  fs.writeFileSync(path.join(f.root,'screen.txt'),viewport());
  await command('/quit',()=>exit);assert.equal(exit.exitCode,0);
  checks.push('Actual terminal changes message-frequency settings and triggers two successful cycles at safe request boundaries');
  bridge=startBridge(exe,f.project,f.app,f.environment);await bridge.ready;
  const restarted=await sdk('getContextUsage',{sessionId:id});
  assert.equal(restarted.usage.compaction_policy.original_assistant_messages,1);
  assert.equal(restarted.usage.compaction_policy.threshold,2);
  await sdk('shutdown');await bridge.closed;bridge=null;
  f.save();
  const report={schema:'reverie.rust-opencode-frequency-pty.v2',passed:true,verified_at:new Date().toISOString(),
    executable:exe,exe_sha256:digest(fs.readFileSync(exe)),root:f.root,database:dbPath,session_id:id,
    terminal_exit:exit,restarted_policy:restarted.usage.compaction_policy,checks,refreshRequests};
  fs.writeFileSync(path.join(f.root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report));
}catch(error){
  f.save();fs.writeFileSync(path.join(f.root,'failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));throw error;
}finally{
  fs.writeFileSync(path.join(f.root,'terminal.txt'),output);
  fs.writeFileSync(path.join(f.root,'last-screen.txt'),viewport());
  replies.dispose();display.dispose();if(terminal&&!exit)terminal.kill();
  if(bridge){bridge.child.stdin.end();await bridge.closed;}await f.close();
}
if(process.platform==='win32')process.exit(0);

