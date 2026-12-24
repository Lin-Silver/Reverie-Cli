// Two inert local MCP servers plus an untrusted one. No models or subprocess tools.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const [binary,destination,child]=process.argv.slice(2);
assert(binary&&destination);
const exe=fs.realpathSync(binary);
const out=path.resolve(destination);
fs.mkdirSync(out,{recursive:true});
if(child!=='--isolated'){
 const tmp=fs.mkdtempSync(path.join(out,'tmp-'));
 const env={
  HOME:tmp,USERPROFILE:tmp,LOCALAPPDATA:tmp,APPDATA:tmp,TEMP:tmp,TMP:tmp,TMPDIR:tmp,
  NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',PATH:path.dirname(process.execPath),
  ...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,windir:process.env.SystemRoot}:{LANG:'C'})
 };
 const run=spawnSync(process.execPath,[fileURLToPath(import.meta.url),exe,out,'--isolated'],{
  env,windowsHide:true,stdio:'inherit',timeout:120000
 });
 if(run.error)throw run.error;
 process.exit(run.status??1);
}
const root=fs.mkdtempSync(path.join(out,'case-'));
const audit=[], checks=[], exits=[];
let bridge, ordinal=0, held, fault;
const canned='Local note 中文';
const server=http.createServer(async(req,res)=>{
 try{
  const key=req.url;
  assert(['/alpha','/beta','/untrusted'].includes(key));
  if(req.method==='DELETE'){audit.push({key,method:'disconnect'});res.writeHead(204);res.end();return;}
  assert.equal(req.method,'POST');
  const pieces=[];
  for await(const piece of req)pieces.push(piece);
  const message=JSON.parse(Buffer.concat(pieces));
  audit.push({key,method:message.method,name:message.params?.name,uri:message.params?.uri});
  const ok=result=>{
   res.writeHead(200,{'Content-Type':'application/json'});
   res.end(JSON.stringify({jsonrpc:'2.0',id:message.id,result}));
  };
  if(message.method.startsWith('notifications/')){res.writeHead(202);res.end();return;}
  switch(message.method){
   case 'initialize': return ok({protocolVersion:message.params.protocolVersion,serverInfo:{name:key,version:'1'},capabilities:{resources:{},prompts:{}}});
   case 'resources/list': return ok({resources:[{uri:'fixture://note',name:'Note'},{uri:'fixture://hold',name:'Hold'}]});
   case 'resources/templates/list': return ok({resourceTemplates:[]});
   case 'prompts/list': return ok({prompts:[{name:'fixture-note',arguments:[{name:'name',required:true}]}]});
   case 'resources/read':
    if(message.params.uri==='fixture://hold'){held=res;return;}
    assert.equal(message.params.uri,'fixture://note');
    return ok({contents:[{uri:message.params.uri,mimeType:'text/plain',text:key+':'+canned}]});
   case 'prompts/get':
    assert.equal(message.params.name,'fixture-note');
    assert(typeof message.params.arguments.name==='string');
    return ok({messages:[{role:'user',content:{type:'text',text:key+':'+message.params.arguments.name}}]});
   default: throw new Error('unexpected method: '+message.method);
  }
 }catch(error){fault=error;res.writeHead(500);res.end();}
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
async function req(action,params={},type){
 const response=await bridge.request(action,params,12000);
 if(type)assert.equal(response.type,type,response.error||action);
 if(fault)throw fault;
 return response;
}
const connections=(start,key)=>audit.slice(start).filter(row=>!key||row.key===key);
function check(name,pass,actual){
 checks.push({name,pass,actual});
}
const sha=path=>createHash('sha256').update(fs.readFileSync(path)).digest('hex');
async function start(modeHidden=false){
 const base=path.join(root,'round-'+(++ordinal));
 const app=path.join(base,'app'), project=path.join(base,'project');
 for(const p of [path.join(app,'.reverie'),project])fs.mkdirSync(p,{recursive:true});
 fs.writeFileSync(path.join(app,'.reverie/config.json'),JSON.stringify({models:[],mode:'reverie',auto_index:false}));
 const config=path.join(app,'.reverie/mcp.json');
 fs.writeFileSync(config,JSON.stringify({mcp:{discovery_timeout_ms:3000},mcpServers:Object.fromEntries(
 ['alpha','beta','untrusted'].map(key=>[key,{type:'http',url:'http://127.0.0.1:'+server.address().port+'/'+key,enabled:true,trust:key!=='untrusted',timeout:20000,...(modeHidden&&key==='beta'?{excludeModes:['reverie']}:{})}])
 )}));
 bridge=startBridge(exe,project,app);
 await bridge.ready;
 await req('initialize',{projectRoot:project},'state');
 return {config,before:sha(config)};
}
async function close(fixture){
 if(!bridge)return;
 const current=bridge;bridge=undefined;
 try{
  if(held){held.destroy();held=undefined;}
  await current.request('shutdown',{},12000);
 } catch(error) {
  current.child.kill();
  await current.closed.catch(()=>{});
  throw error;
 }
 const status=await current.closed;
 exits.push(status.code);
 assert.equal(status.code,0,status.stderr);
 assert.equal(status.stderr,'');
 if(fixture)assert.equal(sha(fixture.config),fixture.before,'MCP definitions changed during read.');
}
const alpha='manual:alpha', beta='manual:beta';
let current;
try{
 current=await start();
 const beforeUnknown=audit.length;
 await req('listMcp',{},'mcp');
 assert.equal(audit.length,beforeUnknown);
 await req('readMcpResource',{server_id:'manual:missing',uri:'fixture://note'},'error');
 check('unknown target causes no network operations',connections(beforeUnknown).length===0,connections(beforeUnknown).length);
 await close(current);
 current=await start();
 const beforeResource=audit.length;
 const resource=await req('readMcpResource',{server_id:alpha,uri:'fixture://note'},'mcp.result');
 assert.equal(resource.mcp.contents[0].text,'/alpha:'+canned);
 assert.equal(connections(beforeResource,'/alpha').filter(x=>x.method==='resources/read').length,1);
 check('resource read contacts selected server only',connections(beforeResource,'/beta').length===0,connections(beforeResource,'/beta').length);
 await close(current);
 current=await start();
 const beforePrompt=audit.length;
 const prompt=await req('getMcpPrompt',{server_id:beta,name:'fixture-note',arguments:{name:'提示😀'}},'mcp.result');
 assert.equal(prompt.mcp.messages[0].content.text,'/beta:提示😀');
 assert.equal(connections(beforePrompt,'/beta').filter(x=>x.method==='prompts/get').length,1);
 check('prompt fetch contacts selected server only',connections(beforePrompt,'/alpha').length===0,connections(beforePrompt,'/alpha').length);
 await close(current);
 current=await start();
 const beforeUntrusted=audit.length;
 await req('getMcpPrompt',{server_id:'manual:untrusted',name:'fixture-note',arguments:{name:'ignored'}},'error');
 check('untrusted target causes no network operations',connections(beforeUntrusted).length===0,connections(beforeUntrusted).length);
 await close(current);
 current=await start();
 const beforeHold=audit.length;
 const pending=req('readMcpResource',{server_id:alpha,uri:'fixture://hold',operation_id:'fixture-hold'});
 const end=Date.now()+4000;
 while(!held&&Date.now()<end)await delay(10);
 assert(held,'The selected resource request was not delivered.');
 const stopped=await req('stopPluginOperation',{operation_id:'fixture-hold'},'plugin.control');
 assert.equal(stopped.cancelled,true);
 assert.equal((await pending).type,'error');
 assert.equal(connections(beforeHold,'/alpha').filter(x=>x.method==='resources/read'&&x.uri==='fixture://hold').length,1);
 check('target cancel does not touch unrelated server',connections(beforeHold,'/beta').length===0,connections(beforeHold,'/beta').length);
 held.destroy();held=undefined;
 const again=await req('readMcpResource',{server_id:alpha,uri:'fixture://note'},'mcp.result');
 assert.equal(again.mcp.contents[0].text,'/alpha:'+canned);
 await close(current);
 current=await start();
 const beforeEmpty=audit.length;
 await req('readMcpResource',{server_id:alpha,uri:''},'error');
 await req('getMcpPrompt',{server_id:beta,name:''},'error');
 check('empty URI and prompt name do not start a service',connections(beforeEmpty).length===0,connections(beforeEmpty).length);
 await close(current);
 current=await start(true);
 const beforeHidden=audit.length;
 await req('readMcpResource',{server_id:beta,uri:'fixture://note'},'error');
 check('server hidden by mode does not start any service',connections(beforeHidden).length===0,connections(beforeHidden).length);
 await close(current);
 current=await start();
 const beforeInventory=audit.length;
 const all=(await req('refreshMcp',{},'mcp.result')).mcp;
 const rows=all.servers.filter(s=>s.status==='ready');
 assert.deepEqual(rows.map(s=>s.id).sort(),[alpha,beta]);
 for(const key of ['/alpha','/beta'])assert.equal(connections(beforeInventory,key).filter(x=>x.method==='initialize').length,1);
 const betaGeneration=rows.find(s=>s.id===beta).generation;
 const beforePeek=audit.length;
 await req('readMcpResource',{server_id:alpha,uri:'fixture://note'},'mcp.result');
 const tools=await req('listTools',{},'tools');
 check('full discovery and unrelated live generation preserved',
   tools.mcp.servers.find(s=>s.id===beta)?.generation===betaGeneration&&connections(beforePeek,'/beta').length===0,
   connections(beforePeek,'/beta').length);
 await close(current);
 assert(!audit.some(row=>row.key==='/untrusted'));
 if(fault)throw fault;
 assert(checks.every(x=>x.pass),checks.filter(x=>!x.pass).map(x=>x.name).join('; '));
 console.log(JSON.stringify({passed:true,checks:checks.length,root}));
} finally{
 try{await close(current);}
 finally{
  server.closeAllConnections();
  await new Promise(resolve=>server.close(resolve));
  fs.writeFileSync(path.join(root,'checks.json'),JSON.stringify({sha:sha(exe),checks,audit,exits},null,2));
 }
}

