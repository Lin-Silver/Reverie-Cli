import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';
import {fixture,digest} from './opencode-frequency-fixture.mjs';

const exe=path.resolve(process.argv[2]),f=await fixture(path.resolve(process.argv[3]));
const require=createRequire(import.meta.url),uiRoot=path.resolve('ReverieCli-ui');
let bridge;
const checks=[];
async function rpc(action,payload={}){
  const r=await bridge.request(action,{projectRoot:f.project,...payload},40000);
  assert.notEqual(r.type,'error',JSON.stringify(r));return r;
}
try{
  bridge=startBridge(exe,f.project,f.app,f.environment);await bridge.ready;
  const init=await rpc('initialize'),databasePath=path.join(init.state.workspace.project_data_dir,'conversations.sqlite3');
  await rpc('refreshModelSources',{source:'opencode'});
  await rpc('selectModel',{source:'opencode',modelId:'fresh-chat'});
  const current=(await rpc('createSession',{name:'OpenCode GUI frequency'})).session.id;
  f.state.mode='long';
  for(let n=0;n<5;n++)await rpc('runPrompt',{sessionId:current,runId:'gui-seed-'+n,prompt:'seed-'+n,noIndex:true});
  const compact=await rpc('compactContext',{sessionId:current,keep_last_messages:4});
  assert.equal(compact.compaction.changed,true);
  await rpc('shutdown');await bridge.closed;bridge=null;f.state.mode='answer';
  const runtimeRoot=path.join(f.root,'desktop');fs.mkdirSync(runtimeRoot);
  fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot:f.project,coreAppRoot:f.app,
    ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
  const options={executable:exe,root:f.root,projectRoot:f.project,appRoot:f.app,runtimeRoot,databasePath,
    configFile:f.configPath,current,kernelHash:digest(fs.readFileSync(exe))};
  for(const phase of ['exercise','restart']){
    const optionsFile=path.join(f.root,phase+'-options.json');fs.writeFileSync(optionsFile,JSON.stringify({...options,phase}));
    const child=spawn(require(path.join(uiRoot,'node_modules/electron')),
      [path.resolve('scripts/verification/rust-electron-opencode-frequency.cjs'),optionsFile],{
      cwd:uiRoot,windowsHide:false,env:{...process.env,...f.environment,ELECTRON_RUN_AS_NODE:undefined,
        CARGO_TARGET_DIR:path.dirname(path.dirname(exe))},stdio:['ignore','pipe','pipe']});
    const output=[];child.stdout.on('data',b=>output.push(b));child.stderr.on('data',b=>output.push(b));
    const timer=setTimeout(()=>child.kill(),200000);
    const code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('exit',resolve);});clearTimeout(timer);
    fs.writeFileSync(path.join(f.root,'electron-'+phase+'.log'),Buffer.concat(output));f.save();
    if(f.state.failure)throw f.state.failure;
    assert.equal(code,0,Buffer.concat(output).toString().slice(-3000));
    const report=JSON.parse(fs.readFileSync(path.join(f.root,'electron-'+phase+'-report.json')));
    assert.equal(report.passed,true);checks.push(...report.checks);
  }
  const db=new DatabaseSync(path.toNamespacedPath(databasePath),{readOnly:true});
  let audit;
  try{
    const rows=db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(current).map(r=>({...r}));
    for(const row of rows)assert.equal(digest(row.payload),row.digest);
    audit={metadata:JSON.parse(db.prepare('SELECT metadata FROM conversations WHERE id=?').get(current).metadata),rows};
  }finally{db.close();}
  fs.writeFileSync(path.join(f.root,'sqlite-independent-readback.json'),JSON.stringify(audit,null,2));
  assert.equal(audit.metadata.runtime_config.settings.compaction_message_mode,true);
  assert.equal(audit.metadata.runtime_config.settings.compaction_message_threshold,2);
  bridge=startBridge(exe,f.project,f.app,f.environment);await bridge.ready;
  const usage=await rpc('getContextUsage',{sessionId:current});
  assert.equal(usage.usage.compaction_policy.original_assistant_messages,1);
  await rpc('shutdown');await bridge.closed;bridge=null;
  checks.push('Independent SQLite readback and a new SDK process preserve settings, cycle boundary and all original payload digests');
  f.save();const report={passed:true,executable:exe,exe_sha256:options.kernelHash,root:f.root,checks,requests:f.traffic.length};
  fs.writeFileSync(path.join(f.root,'report.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report));
}catch(error){f.save();fs.writeFileSync(path.join(f.root,'failure.json'),JSON.stringify({error:String(error.stack||error),checks},null,2));throw error;}
finally{if(bridge){bridge.child.stdin.end();await bridge.closed;}await f.close();}
