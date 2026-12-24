// Read-only SDK cold list: one private synthetic legacy record and one empty sibling.
// Native SQLite population, models, mutation, UI and CI are out of scope.
import assert from 'node:assert/strict';
import {createHash,randomUUID} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArg,expectedArg,outArg,...args]=process.argv.slice(2);
assert(exeArg&&outArg&&/^[a-f0-9]{64}$/i.test(expectedArg??'')&&args.length===0,
       'Usage: node rust-memory-list-cold-smoke.mjs EXECUTABLE EXPECTED_SHA256 NEW_OUTPUT_DIRECTORY');
const expected=expectedArg.toUpperCase();
const exe=fs.realpathSync.native(exeArg),out=path.resolve(outArg);
function sha(file) {
  const f=fs.openSync(file,'r'),h=createHash('sha256'),buf=Buffer.alloc(1024*1024);
  try {
    let n;
    while((n=fs.readSync(f,buf,0,buf.length,null))) h.update(buf.subarray(0,n));
    return h.digest('hex').toUpperCase();
  }finally{fs.closeSync(f);}
}
const inputUrls={driver:new URL(import.meta.url),bridge_helper:new URL('./rust-bridge-client.mjs',import.meta.url)};
const inputDigests=Object.fromEntries(Object.entries(inputUrls).map(([name,url])=>[name,sha(url)]));
assert.equal(sha(exe),expected,'executable identity mismatch');
fs.mkdirSync(out); // refuse reuse of any existing directory
const realOut=fs.realpathSync.native(out);
const cmp=x=>process.platform==='win32'?x.toLowerCase():x;
const dest=rel=>path.join(realOut,rel);
const save=(rel,value)=>fs.writeFileSync(dest(rel),JSON.stringify(value,null,2)+'\n',{flag:'wx'});
function inside(file,parent) {
  const f=fs.realpathSync.native(file),p=fs.realpathSync.native(parent);
  assert(cmp(f).startsWith(cmp(p+path.sep)),'fixture path escapes its private root: '+file);
  return f;
}
const app=dest('app'),home=dest('private-home'),temp=dest('private-temp');
const a=dest('project-with-synthetic-legacy'),b=dest('empty-sibling-project');
for(const d of [path.join(app,'.reverie'),home,temp,a,b])fs.mkdirSync(d,{recursive:true});
const config=path.join(app,'.reverie','config.json');
fs.writeFileSync(config,JSON.stringify({mode:'reverie',auto_index:false,models:[],
  active_model_source:'standard',active_model_index:0,stream_responses:false})+'\n',{flag:'wx'});
const configBefore=sha(config);
const allow=['systemroot','systemdrive','windir','comspec','pathext'];
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>allow.includes(k.toLowerCase())));
Object.assign(env,{HOME:home,USERPROFILE:home,APPDATA:home,LOCALAPPDATA:home,
  XDG_CONFIG_HOME:home,XDG_DATA_HOME:home,TEMP:temp,TMP:temp,TMPDIR:temp,
  PATH:path.dirname(process.execPath),NO_PROXY:'127.0.0.1,localhost',GIT_CEILING_DIRECTORIES:realOut});
for(const k of Object.keys(process.env))delete process.env[k];
Object.assign(process.env,env);
const processes=[],actions=[],checks=[];
let active;
async function enter(label,project){
  assert.equal(active,undefined);
  const br=startBridge(exe,project,app,env);
  active={br,label,project,pid:br.child.pid};
  await br.ready;
  const packet=await call('initialize',{projectRoot:project});
  assert.equal(packet.type,'state',packet.error);
  assert.equal(packet.state.core.implementation,'rust');
  assert.equal(cmp(fs.realpathSync.native(packet.state.workspace.project_root)),cmp(fs.realpathSync.native(project)));
  return inside(packet.state.workspace.project_data_dir,app);
}
async function call(action,payload={}){
  const br=active.br;
  const ret=await br.request(action,payload);
  actions.push({process:active.label,action,type:ret.type,operationId:payload.operationId});
  return ret;
}
async function leave(){
  assert(active);
  const {br,label,pid}=active;
  const answer=await call('shutdown');
  assert.equal(answer.type,'shutdown',answer.error);
  br.child.stdin.end();
  const exit=await br.closed;
  active=undefined;
  processes.push({label,pid,exit:exit.code,signal:exit.signal});
  assert.equal(exit.code,0,exit.stderr);
  assert.equal(exit.signal,null);
}
const ordinary=Object.freeze({
 id:'i08-owned-cold-memory-fixture-01', scope:'project', type:'fact',
 content:'  只读备忘：蓝缎\r\n第二行 🧭  ', evidence:[], confidence:0.75,
 tags:['i08-synthetic','cold'], decay:0.02, created_at:'2026-12-01T00:00:00Z',
 updated_at:'2026-12-02T00:00:00Z', source_event_ids:[], status:'active',
 metadata:{}, provenance:'explicit_statement', source:'user', version:1,
 supersedes:[], superseded_by:'', valid_from:'', valid_to:'', last_accessed_at:'', access_count:0,
 fixture_note:'Ordinary stored payload; no model, no credentials, no imported memory.'
});
function observe(dir){
  if(!fs.existsSync(dir))return null;
  const entries=fs.readdirSync(dir,{withFileTypes:true}).sort((x,y)=>x.name.localeCompare(y.name));
  return Object.fromEntries(entries.map(entry=>{
    assert(entry.isFile()&&!entry.isSymbolicLink(),'unexpected non-file in owned memory directory');
    return [entry.name,sha(path.join(dir,entry.name))];
  }));
}
const portableLegacy='memory_items.json';
const forbiddenFiles=['rust-3.0.sqlite3','rust-3.0.sqlite3-wal','rust-3.0.sqlite3-shm','.rust-3.0.lock','memory.sqlite3'];
async function read(project,label){
  const operationId=randomUUID();
  const reply=await call('getMemoryManagement',{projectRoot:project,operationId});
  assert.equal(reply.type,'memory.management',reply.error);
  assert.equal(reply.operation_id,operationId,label);
  const value=reply.memory;
  assert.equal(cmp(fs.realpathSync.native(value.project_root)),cmp(fs.realpathSync.native(project)));
  assert.equal(value.native_available,false);
  assert.equal(value.snapshot.native_revision,0);
  assert.equal(value.snapshot.native_payloads_returned_as_stored,true);
  assert.equal(value.snapshot.native_model_projection_applied,false);
  assert.deepEqual(value.snapshot.native_items,[]);
  assert.deepEqual(value.snapshot.linked_events,{});
  assert.deepEqual(value.snapshot.retained_event_links,[]);
  if(project===a){
    assert.equal(value.snapshot.legacy.diagnostic.present,true);
    assert.equal(value.snapshot.legacy.diagnostic.record_count,1);
    assert.equal(value.snapshot.legacy.diagnostic.ownership,'verified');
    assert.deepEqual(value.snapshot.legacy.diagnostic.issues,[]);
    assert.deepEqual(value.snapshot.legacy.records,[ordinary],label+': changed synthetic record');
  } else {
    assert.equal(value.snapshot.legacy.diagnostic.present,false);
    assert.equal(value.snapshot.legacy.diagnostic.record_count,0);
    assert.deepEqual(value.snapshot.legacy.records,[],label+': foreign record');
  }
  return value.snapshot;
}
let failure;
try{
  const ad=await enter('prepare-A',a);await leave();
  const bd=await enter('prepare-B',b);await leave();
  assert.notEqual(cmp(ad),cmp(bd));
  const adir=path.join(ad,'memory'),bdir=path.join(bd,'memory');
  fs.mkdirSync(adir,{recursive:true});
  const fp=path.join(adir,portableLegacy);
  fs.writeFileSync(fp,JSON.stringify({items:[ordinary]},null,2)+'\n',{flag:'wx'});
  const initialA=observe(adir),initialB=observe(bdir);
  assert.deepEqual(Object.keys(initialA),[portableLegacy]);
  assert(initialB===null||Object.keys(initialB).length===0);
  const seedSha=sha(fp);
  const snapshots={first:[],cold:[]};
  for(const [pass,iterations] of Object.entries(snapshots)){
     const same=await enter(pass,a);
     assert.equal(cmp(same),cmp(ad));
     for(const [project,owner] of [[a,'A'],[b,'B'],[a,'A-repeat']]){
        iterations.push(await read(project,pass+'-'+owner));
     }
     await leave();
     assert.deepEqual(observe(adir),initialA);
     assert.deepEqual(observe(bdir),initialB);
  }
  assert.deepEqual(snapshots.first,snapshots.cold);
  assert.deepEqual(snapshots.cold[0],snapshots.cold[2]);
  assert.equal(sha(fp),seedSha);
  assert.equal(sha(config),configBefore);
  for(const file of forbiddenFiles)for(const dir of [adir,bdir]) assert(!fs.existsSync(path.join(dir,file)),file+' created by readonly access');
  assert.equal(sha(exe),expected);
  for(const [name,url] of Object.entries(inputUrls))assert.equal(sha(url),inputDigests[name],name+' changed during the smoke');
  assert.equal(actions.filter(x=>x.action==='getMemoryManagement').length,6);
  assert(actions.every(x=>['initialize','getMemoryManagement','shutdown'].includes(x.action)));
  checks.push('Public list read returns the exact original legacy record (including CRLF, Unicode, extra field).',
    'Both independently started runtime processes produce identical snapshots.',
    'Empty sibling does not expose the seeded project; reselecting the original returns its original snapshot.',
    'No Rust memory store, lock, source or app config update from read; all four processes exited 0 cleanly.');
  save('snapshots.json',snapshots);
  save('report.json',{schema:'reverie.rust-memory-list-cold-smoke.v1',passed:true,platform:process.platform,arch:process.arch,
    input_sha256:inputDigests,
    executable_sha256:expected,fixture_sha256:seedSha,source_config_sha256:configBefore,
    processes,actions,checks,ordinary_read_scope:'Legacy-backed ordinary raw list + empty sibling only.',
    limitations:['Did not exercise native SQLite-backed nonempty list in this portable driver.',
                 'No model account configured; no prompt, import, mutation, Electron, TUI or CI ran.',
                 'Host platform is the actual local observed result; other platforms are not inferred.']});
  console.log(JSON.stringify({passed:true,platform:process.platform,arch:process.arch,
    checks:checks.length,coldProcesses:2,cleanProcesses:processes.length,publicListCalls:6,receipt_sha256:sha(dest('report.json'))}));
}catch(error){
 failure=error;
 if(active){ active.br.child.stdin.end();const abnormal=await active.br.closed.catch(()=>null);
   if(abnormal)processes.push({label:active.label,pid:active.pid,exit:abnormal.code,signal:abnormal.signal});
   active=undefined;
 }
 save('failed.json',{passed:false,platform:process.platform,arch:process.arch,actions,processes,error:String(failure.stack??failure)});
 throw failure;
}
