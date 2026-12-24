import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';
const exe=path.resolve(process.argv[2]||'ReverieCli-rs/target/release/reverie'+(process.platform==='win32'?'.exe':''));
const base=path.resolve(process.argv[3]||os.tmpdir());
fs.mkdirSync(base,{recursive:true});
const fixture=fs.mkdtempSync(path.join(base,'rv-deletion-guard-'));
const project=path.join(fixture,'synthetic-project'),app=path.join(fixture,'synthetic-app');
fs.mkdirSync(project);fs.mkdirSync(app);
const kept=path.join(project,'worktree-must-remain.txt');
fs.writeFileSync(kept,'isolated evidence');
const sdk=startBridge(exe,project,app);
try{
 await sdk.ready;
 await sdk.request('initialize');
 const own=await sdk.request('createSession',{projectRoot:project,name:'isolated deletion guard'});
 assert.equal(own.type,'session.created',own.error);
 const rejected=await sdk.request('deleteProjectData',{projectRoot:project,confirmed:false});
 assert.equal(rejected.type,'error');
 assert.equal(fs.readFileSync(kept,'utf-8'),'isolated evidence');
 assert.equal((await sdk.request('getSession',{projectRoot:project,sessionId:own.session.id})).type,'session');
 assert.match(rejected.error,/confirm/i,rejected.error);
 console.log(JSON.stringify({passed:true,fixture}));
}finally{await sdk.request('shutdown',{},3000).catch(()=>sdk.child.kill());await sdk.closed.catch(()=>{});}
