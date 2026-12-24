// Windows/native SDK read-only project scope. Synthetic logs; never start subagents.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {startBridge} from './rust-bridge-client.mjs';

import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const [binary,dest,child]=process.argv.slice(2);
assert(binary&&dest);
const exe=fs.realpathSync(binary);
fs.mkdirSync(dest,{recursive:true});
if(child!=='--isolated'){
 const tmp=fs.mkdtempSync(path.join(path.resolve(dest),'tmp-'));
 const env={
  HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TEMP:tmp,TMP:tmp,TMPDIR:tmp,
  NO_PROXY:'127.0.0.1,localhost',PATH:path.dirname(process.execPath),
  ...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,windir:process.env.SystemRoot}:{LANG:'C'})
 };
 const run=spawnSync(process.execPath,[fileURLToPath(import.meta.url),exe,dest,'--isolated'],{
  env,windowsHide:true,stdio:'inherit',timeout:120000
 });
 if(run.error)throw run.error;
 process.exit(run.status??1);
}
const root=fs.mkdtempSync(path.join(path.resolve(dest),'case-'));
const app=path.join(root,'app'), first=path.join(root,'alpha'), second=path.join(root,'beta'), fresh=path.join(root,'gamma');
const appConfig=path.join(app,'.reverie/config.json');
const storage=path.join(app,'.reverie/projects');
for(const dir of [path.dirname(appConfig),first,second,fresh])fs.mkdirSync(dir,{recursive:true});
const save=(name,value)=>fs.writeFileSync(name,JSON.stringify(value,null,2));
const hash=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const fixed={mode:'reverie',models:[],auto_index:false,
  subagents:{enabled:true,agents:[{id:'global-roster',name:'Global roster',mode:'reverie'}]}};
save(appConfig,fixed);
const report={sha:hash(exe),exits:[],checks:[],observations:[]};
let sdk;
const req=(action,payload={})=>sdk.request(action,payload,10000);
function expect(reply,type){assert.equal(reply.type,type,reply.error||type);return reply;}
async function start(project){
 sdk=startBridge(exe,project,app);
 await sdk.ready;
 return expect(await req('initialize',{projectRoot:project}),'state').state;
}
async function stop(){
 if(!sdk)return;
 const handle=sdk;sdk=undefined;
 await handle.request('shutdown',{},10000);
 const status=await handle.closed;
 report.exits.push(status.code);
 assert.equal(status.code,0,status.stderr);
 assert.equal(status.stderr,'');
}
function pathEq(one,two){
 return path.resolve(one).replace(/^\\\\\?\\/, '').toLowerCase()===path.resolve(two).replace(/^\\\\\?\\/, '').toLowerCase();
}
function check(label,pass){
 report.observations.push({label,pass});
 if(pass)report.checks.push(label);
}
const dataRoot=state=>fs.realpathSync.native(state.workspace.project_data_dir);
const nativePath=(value)=>path.toNamespacedPath(fs.realpathSync.native(value));
const entries=()=>fs.readdirSync(storage).sort();
async function current(){
 const state=expect(await req('getState'),'state').state;
 return [state.workspace.project_root,state.sessions.current_session_id];
}
try{
 const beta=await start(second), betaData=dataRoot(beta);
 const workspaceConfig=path.join(betaData,'config.json');
 save(workspaceConfig,{...fixed,use_workspace_config:true,subagents:{enabled:true,agents:[{id:'beta-roster',name:'Beta roster',mode:'reverie'}]}});
 await req('getState',{projectRoot:second});
 const betaSession=expect(await req('createSession',{projectRoot:second,name:'Beta session'}),'session.created').session.id;
 await stop();
 const logs=path.join(betaData,'subagents','fixture-agent','runs');
 fs.mkdirSync(logs,{recursive:true});
 const betaLog=path.join(logs,'fixture-run.json'), legacy=path.join(logs,'legacy-run.json');
 const base={
  schema:'reverie.subagent-run.v1',
  owner:{project_root:nativePath(second),data_root:nativePath(betaData),assistant_id:null,parent_session:betaSession,parent_run:'fixture-parent'},
  model:{model:'test-model',provider:'fixture',api_key:'private-placeholder'},
  run:{run_id:'fixture-run',subagent_id:'fixture-agent',status:'running',started_at:'2026-12-17T00:00:01Z'},
  output:'Synthetic beta record'
 };
 save(betaLog,base);
 save(legacy,{run:{...base.run,run_id:'legacy-run',status:'completed',started_at:'2026-12-17T00:00:00Z'},output:'Synthetic legacy record'});
 await start(first);
 const alpha=expect(await req('createSession',{name:'Keep Alpha selected'}),'session.created').session.id;
 const directories=entries();
 const files=[betaLog,legacy,workspaceConfig,appConfig,path.join(betaData,'conversations.sqlite3')].map(name=>[name,hash(name)]);
 const betaPeek=expect(await req('getSubagents',{projectRoot:second,sessionId:betaSession}),'subagents').subagents;
 assert.deepEqual(betaPeek.agents.map(x=>x.id),['beta-roster']);
 assert.deepEqual(betaPeek.runs.map(x=>x.run_id),['fixture-run','legacy-run']);
 assert.equal(betaPeek.runs[0].status,'interrupted');
 let [project,session]=await current();
 check('cross-project roster preserves active project and session',pathEq(project,first)&&session===alpha);
 // Re-select Alpha if this is the RED executable, so each case is independent.
 await req('getState',{projectRoot:first});
 const betaDirect=expect(await req('getSubagentRunLog',{projectRoot:second,runId:'fixture-run'}),'subagent.log').log;
 assert.equal(betaDirect.run.status,'interrupted');
 assert.equal(betaDirect.output,'Synthetic beta record');
 assert.equal(betaDirect.model.api_key,undefined);
 assert.equal(betaDirect.owner.parent_session,betaSession);
 [project,session]=await current();
 check('cross-project log preserves active project and session',pathEq(project,first)&&session===alpha);
 await req('getState',{projectRoot:first});
 const wrong=await req('getSubagents',{projectRoot:second,sessionId:alpha});
 assert.equal(wrong.type,'error','Beta must not accept an Alpha session.');
 [project,session]=await current();
 check('invalid foreign session preserves selection',pathEq(project,first)&&session===alpha);
 await req('getState',{projectRoot:first});
 const noCross=await req('getSubagentRunLog',{projectRoot:first,runId:'fixture-run'});
 assert.equal(noCross.type,'error');
 assert.match(noCross.error,/not found/i);
 const absent=expect(await req('getSubagents',{projectRoot:fresh}),'subagents').subagents;
 assert.deepEqual(absent.runs,[]);
 assert.deepEqual(absent.agents.map(x=>x.id),['global-roster']);
 [project,session]=await current();
 check('new ordinary project read does not allocate or switch',JSON.stringify(entries())===JSON.stringify(directories)&&pathEq(project,first)&&session===alpha);
 await req('getState',{projectRoot:first});
 assert.equal((await req('getSubagentRunLog',{projectRoot:fresh,runId:'fixture-run'})).type,'error');
 [project,session]=await current();
 check('missing log does not allocate or switch',JSON.stringify(entries())===JSON.stringify(directories)&&pathEq(project,first)&&session===alpha);
 await stop();
 await start(first);
 const restart=expect(await req('getSubagentRunLog',{projectRoot:second,runId:'legacy-run'}),'subagent.log').log;
 assert.equal(restart.provenance,'legacy_database_scope');
 assert.equal(restart.output,'Synthetic legacy record');
 [project,session]=await current();
 check('legacy log cold read preserves active project',pathEq(project,first)&&session===alpha);
 const unchanged=files.filter(([file,before])=>hash(file)===before).length;
 check('logs and settings not rewritten',unchanged===files.length);
 check('read-only malformed project rejected',(await req('getSubagents',{projectRoot:{name:'bad'}})).type==='error');
 check('read-only malformed session rejected',(await req('getSubagents',{sessionId:{name:'bad'}})).type==='error');
 check('unknown assistant rejected',(await req('getSubagents',{assistantId:'not-aio'})).type==='error');
 const malformed=await req('getSubagentRunLog',{projectRoot:null,runId:''});
 check('missing run identity rejected',malformed.type==='error'&&/runId is required/.test(malformed.error));
 report.passed=report.observations.every(v=>v.pass);
 await stop();
 assert(report.passed,report.observations.filter(v=>!v.pass).map(v=>v.label).join('; '));
 console.log(JSON.stringify({passed:true,checks:report.checks.length,root}));
} finally{
 try{await stop();}finally{save(path.join(root,'checks.json'),report);}
}

