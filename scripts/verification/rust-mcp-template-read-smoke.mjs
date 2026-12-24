// Formalizable read-only SDK smoke: only the self-owned, text-only stdio fixture is configured.
// No model, HTTP, shell, arbitrary executable, tools/call, prompt invocation, or plugin.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const self=fileURLToPath(import.meta.url);
const helper=new URL('./rust-bridge-client.mjs',import.meta.url);
const [first,second,third,...rest]=process.argv.slice(2);
const cursor='more-templates';
const templates=['fixture://library/notes/{title}','fixture://library/chapter/{number}'];
const uri='fixture://library/chapter/7';
const text='第七章：离线资源模板。';
const failure='Template index temporarily unavailable on page two.';
const sha=file=>{
  const fd=fs.openSync(file,'r'), hash=createHash('sha256'), buf=Buffer.alloc(1024*1024);
  try {
    let n;
    while((n=fs.readSync(fd,buf,0,buf.length,null)))hash.update(buf.subarray(0,n));
    return hash.digest('hex').toUpperCase();
  } finally {fs.closeSync(fd);}
};
const writeJson=(file,value)=>fs.writeFileSync(file,JSON.stringify(value,null,2)+'\n',{flag:'wx'});
const samePath=(a,b)=>process.platform==='win32'?a.toLowerCase()===b.toLowerCase():a===b;
if(first==='--own-stdio-fixture'){
  // The only writable fixture leaf is a new audit file in this self-created case directory.
  assert.equal(rest.length,0);
  assert(['complete','broken'].includes(second));
  const dir=fs.realpathSync.native(third);
  assert.equal(path.basename(dir),second);
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(dir,'fixture-intent.json'),'utf8')),
    {schema:'reverie.mcp.template-read-fixture.v1',phase:second});
  const audit=fs.openSync(path.join(dir,'audit.ndjson'),'wx');
  const log=(method,fields={})=>fs.writeSync(audit,JSON.stringify({method,pid:process.pid,...fields})+'\n');
  log('boot');
  createInterface({input:process.stdin,crlfDelay:Infinity}).on('line',line=>{
    const {id,method,params={}}=JSON.parse(line);
    const reply=value=>process.stdout.write(JSON.stringify({jsonrpc:'2.0',id,...value})+'\n');
    const result=value=>reply({result:value});
    log(method,{cursor:params.cursor??null,uri:params.uri??null});
    switch(method){
      case 'initialize':
        return result({protocolVersion:params.protocolVersion,
          serverInfo:{name:'reverie-owned-template-fixture',version:'1.0.0'},capabilities:{resources:{}}});
      case 'notifications/initialized':
        return;
      case 'resources/list':
        assert.equal(params.cursor,undefined);
        return result({resources:[]});
      case 'resources/templates/list':
        if(params.cursor===undefined)return result({resourceTemplates:[{uriTemplate:templates[0],name:'Notes',mimeType:'text/plain'}],nextCursor:cursor});
        assert.equal(params.cursor,cursor);
        if(second==='broken')return reply({error:{code:-32603,message:failure}});
        return result({resourceTemplates:[{uriTemplate:templates[1],name:'Chapter',mimeType:'text/plain'}]});
      case 'resources/read':
        assert.equal(second,'complete');
        assert.equal(params.uri,uri);
        return result({contents:[{uri,mimeType:'text/plain',text}]});
      default:
        throw new Error('Unexpected method in fixed read-only fixture');
    }
  });
  process.stdin.once('end',()=>log('eof'));
  process.once('exit',code=>{log('fixture-exit',{code});fs.closeSync(audit);});
}else{
  assert(first&&third&&/^[a-f0-9]{64}$/i.test(second??'')&&rest.length===0,
    'Usage: node rust-mcp-template-read-smoke.mjs CLI EXPECTED_SHA256 NEW_OUTPUT_DIRECTORY');
  const exe=fs.realpathSync.native(first), expected=second.toUpperCase();
  const original={driver:sha(self),helper:sha(helper),executable:sha(exe)};
  assert.equal(original.executable,expected,'executable identity mismatch');
  fs.mkdirSync(path.resolve(third));
  const out=fs.realpathSync.native(third),home=path.join(out,'owned-home'),temp=path.join(out,'owned-temp');
  for(const d of [home,temp])fs.mkdirSync(d);
  const safe=['systemroot','systemdrive','windir','comspec','pathext'];
  const env=Object.fromEntries(Object.entries(process.env).filter(([name])=>safe.includes(name.toLowerCase())));
  Object.assign(env,{HOME:home,USERPROFILE:home,APPDATA:home,LOCALAPPDATA:home,
    XDG_CONFIG_HOME:home,XDG_DATA_HOME:home,TEMP:temp,TMP:temp,TMPDIR:temp,
    PATH:path.dirname(process.execPath),NO_PROXY:'127.0.0.1,localhost',GIT_CEILING_DIRECTORIES:out});
  for(const name of Object.keys(process.env))delete process.env[name];
  Object.assign(process.env,env);
  const actions=[],phases=[];
  const pending=new Set();
  function records(audit){
    if(!fs.existsSync(audit))return [];
    return fs.readFileSync(audit,'utf8').trim().split('\n').filter(Boolean).map(JSON.parse);
  }
  async function ended(bridge,label){
    let timer;
    try {
      return await Promise.race([bridge.closed,new Promise((_resolve,reject)=>{
        timer=setTimeout(()=>reject(new Error(label+': SDK did not terminate')),12000);
      })]);
    } finally {clearTimeout(timer);}
  }
  async function run(phase){
    const dir=path.join(out,phase), app=path.join(dir,'app'),project=path.join(dir,'project');
    const config=path.join(app,'.reverie','config.json'),mcp=path.join(app,'.reverie','mcp.json');
    const audit=path.join(dir,'audit.ndjson');
    for(const d of [path.dirname(config),project])fs.mkdirSync(d,{recursive:true});
    writeJson(path.join(dir,'fixture-intent.json'),{schema:'reverie.mcp.template-read-fixture.v1',phase});
    writeJson(config,{mode:'reverie',models:[],auto_index:false,
      security:{permission_mode:'default',permission_level:'read_only'}});
    const configBefore=sha(config);
    const bridge=startBridge(exe,project,app,env);
    pending.add(bridge);
    const call=async(action,payload,want)=>{
      const value=await bridge.request(action,payload);
      actions.push({phase,action,type:value.type});
      assert.equal(value.type,want,value.error??action);
      return value;
    };
    await bridge.ready;
    const initialized=await call('initialize',{projectRoot:project},'state');
    assert.equal(initialized.state.core.implementation,'rust');
    assert(samePath(fs.realpathSync.native(initialized.state.workspace.project_root),fs.realpathSync.native(project)));
    const name='owned-template-only-library';
    // This one project-local fixture explicitly enrolls exactly this fixed text-only server.
    await call('configureMcp',{name,configuration:{type:'stdio',command:process.execPath,
      args:[self,'--own-stdio-fixture',phase,dir],trusted:false,trust:false,enabled:true}},'mcp.updated');
    const listed=await call('listMcp',{},'mcp');
    assert.equal(listed.servers.length,1);
    const server=listed.servers[0];
    assert.equal(server.name,name);assert.equal(server.trust,false);
    assert(!fs.existsSync(audit),'Untrusted enumeration started the stdio fixture');
    await call('setMcpTrust',{name,trusted:true,fingerprint:server.fingerprint},'mcp.updated');
    const mcpBefore=sha(mcp);
    const result=await call('refreshMcp',{},'mcp.result');
    writeJson(path.join(dir,'catalogue.json'),result);
    assert.deepEqual(result.mcp_diagnostics,[]);
    assert.deepEqual(result.authorization_diagnostics,[]);
    const catalogue=result.mcp;
    assert.deepEqual(catalogue.tools,[]);
    assert.deepEqual(catalogue.prompts,[]);
    assert.deepEqual(catalogue.resources,[]);
    assert.deepEqual(catalogue.resource_templates.map(row=>row.uriTemplate),phase==='complete'?templates:[]);
    assert(catalogue.resource_templates.every(row=>row.server_id===server.id));
    assert.equal(catalogue.servers.length,1);
    const state=catalogue.servers[0];
    assert.equal(state.id,server.id);
    if(phase==='complete'){
      assert.equal(state.status,'ready');
      assert.deepEqual(state.errors,[]);
      const answer=await call('readMcpResource',{server_id:server.id,uri},'mcp.result');
      assert.deepEqual(answer.mcp.contents,[{uri,mimeType:'text/plain',text}]);
      writeJson(path.join(dir,'fixed-resource.json'),answer.mcp.contents);
    }else{
      assert.equal(state.status,'partial');
      assert.equal(state.errors.length,1);
      assert(state.errors[0].startsWith('resources/templates/list: MCP JSON-RPC error -32603: '));
      assert(state.errors[0].endsWith(failure));
    }
    await call('shutdown',{},'shutdown');
    bridge.child.stdin.end();
    const close=await ended(bridge,phase);
    pending.delete(bridge);
    assert.deepEqual(close,{code:0,signal:null,stderr:''});
    const rows=records(audit);
    const sequence=['boot','initialize','notifications/initialized','resources/list','resources/templates/list','resources/templates/list',
      ...(phase==='complete'?['resources/read']:[]),'eof','fixture-exit'];
    assert.deepEqual(rows.map(row=>row.method),sequence,'Unexpected duplicate, retry or method');
    assert.equal(new Set(rows.map(row=>row.pid)).size,1);
    const pid=rows[0].pid;
    assert(Number.isSafeInteger(pid)&&pid>0);
    assert.deepEqual(rows.filter(row=>row.method==='resources/templates/list').map(row=>row.cursor),[null,cursor]);
    assert.deepEqual(rows.filter(row=>row.method==='resources/read').map(row=>row.uri),phase==='complete'?[uri]:[]);
    assert.equal(rows.at(-1).code,0,'stdio fixture exit status');
    let reaped=false;
    for(let attempt=0;attempt<80;attempt++){
      try {process.kill(pid,0);}catch(error){if(error.code!=='ESRCH')throw error;reaped=true;break;}
      await delay(25);
    }
    assert(reaped,'Owned fixture remains after shutdown');
    assert.equal(sha(config),configBefore,'read changed the synthetic config');
    assert.equal(sha(mcp),mcpBefore,'read changed the synthetic MCP registration');
    phases.push({phase,status:state.status,templates:catalogue.resource_templates.length,serverPages:2,
      fixedUriReads:phase==='complete'?1:0,bridgeExit:close.code,fixtureExit:rows.at(-1).code,
      eofCount:1,fixtureReaped:reaped,commands:sequence,auditSha256:sha(audit)});
  }
  try{
    for(const phase of ['complete','broken'])await run(phase);
    assert.equal(sha(self),original.driver);
    assert.equal(sha(helper),original.helper);
    assert.equal(sha(exe),original.executable);
    const report=path.join(out,'report.json');
    writeJson(report,{schema:'reverie.rust-mcp-template-read-smoke.v1',passed:true,platform:process.platform,arch:process.arch,
      inputSha256:original,phases,actions,scope:'Owned offline read-only stdio resources/templates; no HTTP, model, tools, plugins, GUI or package.'});
    console.log(JSON.stringify({passed:true,platform:process.platform,arch:process.arch,requests:actions.length,
      ready:phases[0].templates,partial:phases[1].templates,cleanFixtureExited:2,reportSha256:sha(report)}));
  }catch(error){
    for(const bridge of pending){
      bridge.child.stdin.end();
      await ended(bridge,'failure').catch(async()=>{
        if(bridge.child.exitCode===null&&bridge.child.signalCode===null)bridge.child.kill();
        await ended(bridge,'failure cleanup').catch(()=>{});
      });
    }
    writeJson(path.join(out,'failed.json'),{passed:false,platform:process.platform,arch:process.arch,
      inputSha256:original,phases,actions,error:String(error.stack??error)});
    throw error;
  }
}
