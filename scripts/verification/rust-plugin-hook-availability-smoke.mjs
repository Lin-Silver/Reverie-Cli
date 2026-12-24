// Local-only read-only Hook status proof: no remote URLs, model invocation, or executable hooks.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const [binary,destination,child]=process.argv.slice(2);
assert(binary&&destination);
const exe=fs.realpathSync(binary), out=path.resolve(destination);
fs.mkdirSync(out,{recursive:true});
if(child!=='--isolated') {
  const tmp=fs.mkdtempSync(path.join(out,'tmp-'));
  const env={
    HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TEMP:tmp,TMP:tmp,TMPDIR:tmp,
    NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',PATH:path.dirname(process.execPath),
    ...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,windir:process.env.SystemRoot}:{LANG:'C'}),
  };
  const run=spawnSync(process.execPath,[fileURLToPath(import.meta.url),exe,out,'--isolated'],{
    env,windowsHide:true,stdio:'inherit',timeout:180000,
  });
  if(run.error)throw run.error;
  process.exit(run.status??1);
}
const root=fs.mkdtempSync(path.join(out,'case-'));
const project=path.join(root,'project'), other=path.join(root,'second'), app=path.join(root,'app'), pkg=path.join(root,'fixture');
for(const dir of [project,other,path.join(app,'.reverie'),path.join(pkg,'hooks')])fs.mkdirSync(dir,{recursive:true});
const save=(name,value)=>fs.writeFileSync(name,JSON.stringify(value,null,2));
save(path.join(app,'.reverie','config.json'),{mode:'reverie',auto_index:false,security:{permission_level:'read_only',permission_mode:'strict'}});
save(path.join(pkg,'plugin.json'),{name:'hook-visibility-fixture',version:'1.0.0',license:'MIT',hooks:'./hooks/hooks.json'});
fs.writeFileSync(path.join(pkg,'LICENSE'),'Local test fixture.\n');
const sentinel='PRIVATE_MARKER_NOT_FOR_STATUS';
const prompt={type:'prompt',prompt:sentinel};
save(path.join(pkg,'hooks/hooks.json'),{hooks:{
  PreToolUse:[{matcher:'Read',hooks:[prompt,prompt]},{matcher:'Write',hooks:[prompt]}],
  Stop:[{hooks:[prompt]}],
  UnknownPrivateEvent:[{hooks:[prompt]}],
}});
const report={sha:createHash('sha256').update(fs.readFileSync(exe)).digest('hex'),states:[],errors:[],exits:[]};
let sdk, pluginId, candidate;
const req=async(action,payload={},type)=>{
  const r=await sdk.request(action,payload,30000);
  if(type)assert.equal(r.type,type,r.error||action);
  return r;
};
const open=async directory=>{
  sdk=startBridge(exe,directory,app);
  await sdk.ready;
  await req('initialize',{projectRoot:directory},'state');
};
const close=async()=>{
  if(!sdk)return;
  await req('shutdown',{},'shutdown');
  const exit=await sdk.closed;
  report.exits.push(exit.code);
  sdk=undefined;
  assert.equal(exit.code,0);
  assert.equal(exit.stderr,'');
};
const control=(action,payload,type='plugin.updated')=>req(action,{pluginId,...payload},type);
const state=async(label,enabled,trusted,confirmed)=>{
  const a=(await req('listPlugins',{},'plugins')).plugins;
  const record=a.records.find(item=>item.id===pluginId);
  assert(record);
  assert.deepEqual([record.enabled,record.trusted,record.hooks_enabled],[enabled,trusted,confirmed],label);
  const details=await control('inspectPlugin',{},'plugin.inspect');
  assert.equal(details.active.approval_profile_sha256,candidate.approval_profile_sha256);
  assert.equal(details.active.sha256,candidate.sha256);
  const hooks=details.active.components.filter(c=>c.kind==='hook');
  assert.equal(hooks.length,4);
  const summary=a.summary.hooks?.[pluginId];
  const available=hooks.map(c=>c.policy.availability??null);
  const snapshot={label,enabled,trusted,confirmed,status:record.status,revision:a.revision,available,summary:summary??null};
  report.states.push(snapshot);
  assert(!JSON.stringify(snapshot).includes(sentinel));
  assert(!JSON.stringify(snapshot).includes('UnknownPrivateEvent'));
  if(!summary||available.includes(null)) report.errors.push(label);
  else {
    assert.deepEqual(summary,{available:false,reason:'requires_host_event',events:['PreToolUse','Stop'],rules:4,entries:5,unknown_rules:1});
    for(const hook of hooks){
      const reason=hook.policy.event==='UnknownPrivateEvent'?'unsupported_hook_event':'requires_host_event';
      assert.equal(hook.policy.availability.status,'unavailable');
      assert.equal(hook.policy.availability.reason,reason);
    }
  }
  const b=(await req('listPlugins',{},'plugins')).plugins;
  assert.equal(b.revision,a.revision);
  assert.deepEqual(b.summary,a.summary);
};
try{
  await open(project);
  const prepared=await req('preparePlugin',{source:{kind:'directory',location:pkg}},'plugin.prepared');
  ({plugin_id:pluginId,candidate}=prepared);
  report.pluginId=pluginId;
  report.profile=candidate.approval_profile_sha256;
  assert.equal((await req('listPlugins',{},'plugins')).plugins.summary.hooks,undefined);
  const hooks=candidate.components.filter(c=>c.kind==='hook');
  assert.equal(hooks.length,4);
  for(const item of hooks) {
    assert.equal(item.policy.availability?.status,'unavailable');
  }
  const approval={approval_profile_sha256:candidate.approval_profile_sha256};
  await req('activatePlugin',{plugin_id:pluginId,candidate_sha256:candidate.sha256,approved_sha256:candidate.sha256},'plugin.updated');
  await state('untrusted',false,false,false);
  await control('setPluginHooks',{hooks_enabled:true,...approval},'error');
  await control('setPluginTrust',{trusted:true,candidate_sha256:candidate.sha256,...approval});
  await control('setPluginAutoUpdate',{auto_update:false});
  await control('setPluginEnabled',{enabled:true});
  await state('enabled',true,true,false);
  await control('setPluginHooks',{hooks_enabled:true},'error');
  await control('setPluginHooks',{hooks_enabled:true,approval_profile_sha256:'0'.repeat(64)},'error');
  await state('rejected',true,true,false);
  await control('setPluginHooks',{hooks_enabled:true,...approval});
  await state('confirmed',true,true,true);
  await close();
  await open(other);
  await state('different-project',false,true,true);
  await close();
  await open(project);
  await state('cold',true,true,true);
  await control('setPluginTrust',{trusted:false});
  await state('revoked',true,false,false);
  await close();
  assert.deepEqual(report.errors,[],'Hostless Hook declarations must not imply executable support.');
  report.passed=true;
  console.log(JSON.stringify({passed:true,checks:report.states.length,root}));
}finally{
  try{await close();}finally{save(path.join(root,'checks.json'),report);}
}
