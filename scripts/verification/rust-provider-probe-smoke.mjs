import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [exe,out]=process.argv.slice(2).map(x=>path.resolve(x));
fs.mkdirSync(out,{recursive:true});
const root=fs.mkdtempSync(path.join(out,'probe-')),app=path.join(root,'app'),project=path.join(root,'project');
for(const dir of [project,path.join(app,'.reverie')])fs.mkdirSync(dir,{recursive:true});
const calls=[],portKey='synthetic-probe-private-key';
let signal;
const server=http.createServer((req,res)=>{
 const key=req.url.split('/')[1];
 calls.push({key,api:req.method,valid:req.headers.authorization==='Bearer '+portKey});
 if(key==='wait'){signal();return;}
 res.writeHead(({denied:401,limited:429,down:503})[key]??200,{'content-type':'application/json'});
 res.end(JSON.stringify({data:key==='empty'?[]:[{id:'test-a'},{id:'test-b'}],error:portKey}));
});
await new Promise(r=>server.listen(0,'127.0.0.1',r));
const providers=['live','empty','denied','limited','down','blank','wait'].map(id=>({id,name:id,format:'openai-chat',base_url:'http://127.0.0.1:'+server.address().port+'/'+id+'/v1',api_key_env:'REVERIE_PROBE_'+(id==='blank'?'NONE':'DEMO')}));
const file=path.join(app,'.reverie/config.json');
fs.writeFileSync(file,JSON.stringify({auto_index:false,models:[],custom_providers:{providers}}));
const bridge=startBridge(exe,project,app,{REVERIE_PROBE_DEMO:portKey,NO_PROXY:'localhost,127.0.0.1'});
try{
 await bridge.ready;await bridge.request('initialize');
 const original=fs.readFileSync(file);
 const keys=providers.slice(0,-1).map(x=>'custom:'+x.id);
 const result=await bridge.request('probeProviders',{keys:[...keys,'codex',keys[0]]});
 assert.equal(result.type,'providers.probed',result.error);
 assert(!JSON.stringify(result).includes(portKey));
 const byKey=Object.fromEntries(result.probes.map(p=>[p.key,p]));
 assert.equal(result.probes.length,7);
 assert.deepEqual([...keys,'codex'].map(k=>byKey[k].status),['online','empty','unauthorized','throttled','offline','unconfigured','not-probed']);
 assert.equal(byKey['custom:live'].model_count,2);
 assert.equal(calls.length,5);assert(calls.every(x=>x.api==='GET'&&x.valid));
 assert.deepEqual(fs.readFileSync(file),original);
 const started=new Promise(r=>{signal=r;});
 const pending=bridge.request('probeProviders',{keys:['custom:wait']});
 await Promise.race([started,pending.then(()=>{throw Error('missing probe');})]);
 assert.equal((await bridge.request('getState')).type,'state');
 await bridge.request('shutdown');bridge.child.stdin.end();
 const cancelled=await pending;
 assert.equal(cancelled.type,'error');assert.match(cancelled.error,/cancel/i);
 assert.equal(calls.length,6);
 const exit=await bridge.closed;assert.equal(exit.code,0);
 console.log(JSON.stringify({root,calls,probes:result.probes,exit}));
}finally{
 bridge.child.stdin.end();await bridge.closed;
 await new Promise(r=>server.close(r));
}
