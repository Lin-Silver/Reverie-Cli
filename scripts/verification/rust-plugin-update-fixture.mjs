import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {spawn,execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

export const fileSha=file=>createHash('sha256').update(fs.readFileSync(file)).digest('hex');
export async function pluginUpdateFixture(destination,binary){
  const root=path.resolve(destination),executable=path.resolve(binary);assert(!fs.existsSync(root));fs.mkdirSync(root,{recursive:true});
  const projectRoot=path.join(root,'project'),appRoot=path.join(root,'app'),runtimeRoot=path.join(root,'desktop'),user=path.join(root,'user'),source=path.join(root,'source'),remotes=path.join(root,'remotes'),remote=path.join(remotes,'source.git');
  for(const directory of [projectRoot,path.join(appRoot,'.reverie'),runtimeRoot,user,path.join(source,'skills/update-fixture'),remotes,path.join(root,'tmp')])fs.mkdirSync(directory,{recursive:true});
  const git=(args,cwd=source)=>execFileSync('git',['-c','core.hooksPath=','-c','core.autocrlf=false',...args],{cwd,encoding:'utf8',windowsHide:true,stdio:['ignore','pipe','pipe']}).trim();
  git(['init','--initial-branch=main']);git(['init','--bare','--initial-branch=main',remote]);git(['init','-q',projectRoot]);git(['remote','add','origin',remote]);
  fs.writeFileSync(path.join(source,'LICENSE'),'MIT first-party isolated verification fixture.\n');
  const audit={requests:[],commits:[],native:[],processes:[]},held=new Set(),workers=new Set();let hold=false;
  const environment={HOME:user,USERPROFILE:user,TEMP:path.join(root,'tmp'),TMP:path.join(root,'tmp'),NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost',HTTP_PROXY:'',HTTPS_PROXY:'',ALL_PROXY:'',http_proxy:'',https_proxy:'',all_proxy:'',GIT_CONFIG_COUNT:'1',GIT_CONFIG_KEY_0:'http.proxy',GIT_CONFIG_VALUE_0:''};
  const commit=version=>{
    fs.writeFileSync(path.join(source,'plugin.json'),version==='invalid'?'{malformed fixture':JSON.stringify({name:'GUI TUI update fixture',license:'MIT'}));
    fs.writeFileSync(path.join(source,'skills/update-fixture/SKILL.md'),`---\nname: update-fixture\ndescription: Isolated native update verification\n---\nVERSION_${version} 中文 😀\n`);
    git(['add','.']);git(['-c','user.name=Reverie verification','-c','user.email=verification@localhost','commit','-qm',String(version)]);git(['push','-q','origin','HEAD:main']);
    const value={version,commit:git(['rev-parse','HEAD'])};audit.commits.push(value);return value;
  };
  commit('one');
  const serve=(req,res,body)=>{
    if(res.destroyed)return;
    if(hold){held.add({req,res,body});return;}
    const url=new URL(req.url,'http://127.0.0.1'),entry={method:req.method,path:url.pathname,query:url.search,time:new Date().toISOString()};audit.requests.push(entry);
    const child=spawn('git',['http-backend'],{windowsHide:true,env:{...process.env,GIT_PROJECT_ROOT:remotes,GIT_HTTP_EXPORT_ALL:'1',PATH_INFO:url.pathname,QUERY_STRING:url.search.slice(1),REQUEST_METHOD:req.method,CONTENT_TYPE:req.headers['content-type']||'',CONTENT_LENGTH:String(body.length),REMOTE_ADDR:'127.0.0.1'},stdio:['pipe','pipe','pipe']});
    workers.add(child);const chunks=[],errors=[];child.stdout.on('data',b=>chunks.push(b));child.stderr.on('data',b=>errors.push(b));child.stdin.end(body);
    child.once('close',code=>{workers.delete(child);entry.code=code;entry.stderr=Buffer.concat(errors).toString();if(res.destroyed)return;const all=Buffer.concat(chunks),end=all.indexOf('\r\n\r\n');if(end<0){res.writeHead(502);res.end(entry.stderr);return;}const headers={};let status=200;for(const line of all.subarray(0,end).toString().split('\r\n')){const index=line.indexOf(':');if(index<0)continue;const name=line.slice(0,index),value=line.slice(index+1).trim();if(name.toLowerCase()==='status')status=parseInt(value);else headers[name]=value;}res.writeHead(status,headers);res.end(all.subarray(end+4));});
  };
  const setHold=value=>{hold=value;if(!value){const pending=[...held];held.clear();for(const item of pending)serve(item.req,item.res,item.body);}};
  const server=http.createServer(async(req,res)=>{try{const url=new URL(req.url,'http://127.0.0.1');if(url.pathname.startsWith('/fixture/')){let value;if(url.pathname==='/fixture/commit')value=commit(url.searchParams.get('version'));else if(url.pathname==='/fixture/hold'){setHold(url.searchParams.get('enabled')==='1');value={hold};}else value={hold,held:held.size,requests:audit.requests.length};res.writeHead(200,{'content-type':'application/json'});res.end(JSON.stringify(value));return;}const chunks=[];for await(const chunk of req)chunks.push(chunk);serve(req,res,Buffer.concat(chunks));}catch(error){res.writeHead(500);res.end(String(error.stack||error));}});
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const base=`http://127.0.0.1:${server.address().port}`;
  fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify({mode:'reverie',models:[],auto_index:false,stream_responses:false}));
  fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot,coreAppRoot:appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
  let bridge;const request=async(action,payload={})=>{const result=await bridge.request(action,{projectRoot,...payload},60000);audit.native.push({action,payload,result});assert.notEqual(result.type,'error',JSON.stringify(result));return result;};
  const closeBridge=async()=>{if(!bridge)return;await request('shutdown');bridge.child.stdin.end();const closed=await bridge.closed;assert.equal(closed.code,0);audit.processes.push({pid:bridge.child.pid,...closed});bridge=undefined;};
  try{
    bridge=startBridge(executable,projectRoot,appRoot,environment);await bridge.ready;
    const prepared=await request('preparePlugin',{source:{kind:'git',location:base+'/source.git'}});assert.equal(prepared.type,'plugin.prepared');const pluginId=prepared.plugin_id,beforeSha=prepared.candidate.sha256;
    await request('activatePlugin',{plugin_id:pluginId,candidate_sha256:beforeSha,...(prepared.candidate.approval_required?{approved_sha256:beforeSha}:{})});
    await request('setPluginTrust',{pluginId,trusted:true,candidate_sha256:beforeSha,approval_profile_sha256:prepared.candidate.approval_profile_sha256});
    await request('setPluginEnabled',{pluginId,enabled:true});await request('setPluginAutoUpdate',{pluginId,auto_update:false});await closeBridge();
    return {root,projectRoot,appRoot,runtimeRoot,user,source,executable,base,pluginId,beforeSha,audit,environment,commit,setHold,heldCount:()=>held.size,close:async()=>{await closeBridge();for(const child of workers)child.kill();server.closeAllConnections();await new Promise(resolve=>server.close(resolve));fs.writeFileSync(path.join(root,'fixture-audit.json'),JSON.stringify(audit,null,2)+'\n');}};
  }catch(error){await closeBridge().catch(()=>bridge?.child.kill());server.closeAllConnections();await new Promise(resolve=>server.close(resolve));fs.writeFileSync(path.join(root,'fixture-failed.json'),JSON.stringify({error:String(error.stack||error),audit},null,2));throw error;}
}
