import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const exe = path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie' + (process.platform === 'win32' ? '.exe' : ''));
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/modelscope');
fs.mkdirSync(directory, {recursive:true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const checks = [], traffic = [];
const qwen = 'Qwen/Qwen3.8-27B', glm = 'ZhipuAI/GLM-5.3';
const fixed = 'deepseek-ai/DeepSeek-V4.1-Flash', legacy = 'deepseek-ai/DeepSeek-V4-Pro';
const step = 'stepfun-ai/Step-3.7-Flash';
const unknown = {id:'inventory/new', architecture:{input_modalities:['image','text']},
  capabilities:{tools:false,reasoning:true}, context_window:'32768', max_tokens:320};
const inventory = {data:[unknown, qwen, glm, 'Inventory/New', {id:'image-only',output_modalities:['image']}]};
const environment = {MODELSCOPE_API_KEY:'', MODELSCOPE_TOKEN:'', MODELSCOPE_ACCESS_TOKEN:'', REVERIE_MODELSCOPE_ABSENT_KEY:'',
  REVERIE_NAMED_TEST_KEY:'fixture-env-only', NO_PROXY:'127.0.0.1,localhost'};
let bridge, failure;

async function server(name) {
  const state = {catalog:inventory, status:200, token:environment.REVERIE_NAMED_TEST_KEY};
  const instance = http.createServer(async (req,res) => {
    try {
      assert.equal(req.headers.authorization, 'Bearer ' + state.token);
      res.setHeader('content-type','application/json');
      if (req.method === 'GET') {
        assert.equal(req.url,'/v1/models');
        traffic.push({name, path:req.url, status:state.status});
        if (state.hold) {
          const held = state.hold;
          state.hold = undefined;
          held.started.resolve();
          await held.release.promise;
        }
        res.writeHead(state.status);
        res.end(JSON.stringify(state.catalog));
        return;
      }
      assert.equal(req.method,'POST');
      assert.equal(req.url,'/v1/chat/completions');
      let raw = '';
      for await (const bytes of req) raw += bytes;
      const body = JSON.parse(raw);
      assert(!raw.includes(state.token));
      traffic.push({name,path:req.url,model:body.model,kwargs:body.chat_template_kwargs,
        effort:body.reasoning_effort,max:body.max_tokens,top_p:body.top_p,tools:!!body.tools});
      res.end(JSON.stringify({choices:[{message:{role:'assistant',content:name + '/' + body.model},finish_reason:'stop'}]}));
    } catch (error) {failure = error; res.destroy(error);}
  });
  await new Promise(resolve => instance.listen(0,'127.0.0.1',resolve));
  return Object.assign(state, {instance,url:'http://127.0.0.1:' + instance.address().port});
}
const first = await server('first'), second = await server('second');
const source = reply => reply.models.sources.find(item => item.id === 'modelscope');
async function closeBridge() {
  if (!bridge) return;
  await bridge.request('shutdown');
  assert.equal((await bridge.closed).code,0);
  bridge = undefined;
}

const projectName = project => project.trim().replace(/[<>:"/\\|?*\u0000-\u001f]/g,'_')
  .replace(/_+/g,'_').replace(/\s+/g,' ').replace(/^[ ._]+|[ ._]+$/g,'').slice(0,120);
const projectAllocations = new Map();
function projectData(app,project) {
  if(!projectAllocations.has(app)) projectAllocations.set(app,new Map());
  const allocations=projectAllocations.get(app);
  if(!allocations.has(project)) {
    let name=projectName(project);
    if([...allocations.values()].includes(name)) {
      const identity=createHash('sha1').update(project.replaceAll('\\','/').replace(/\/+$/,'').toLowerCase()).digest('hex').slice(0,16);
      name=name.slice(0,102)+'--'+identity;
    }
    allocations.set(project,name);
  }
  return path.join(app,'.reverie/projects',allocations.get(project));
}
const database = (base,readOnly=false) => new DatabaseSync(path.toNamespacedPath(path.join(base,'conversations.sqlite3')),{readOnly});
const jsonFile = (file,value) => {fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,JSON.stringify(value,null,2)+'\r\n');};
function legacySession(base,id,metadata={}) {
  const file=path.join(base,'sessions',id+'.json');
  jsonFile(file,{id,name:id,created_at:'2025-01-01T02:03:04',updated_at:'2025-02-03T04:05:06',metadata,
    messages:[{role:'user',content:'保留原文\r\n😀',unknown:{keep:true}}]});
  return {file,bytes:fs.readFileSync(file)};
}
function owner(base,project) {
  jsonFile(path.join(base,'project_metadata.json'),{schema:'reverie.project_storage.v4',project_path:project,project_data_name:path.basename(base)});
}
function seedConfig(app,split,model='manual-before',target) {
  const main=target||path.join(app,'.reverie/config.json');
  const manual={model,profile_id:'manual-profile',provider:'openai-chat',base_url:first.url+'/v1',api_key:environment.REVERIE_NAMED_TEST_KEY};
  const ms={api_url:first.url+'/v1',api_key_env:'REVERIE_NAMED_TEST_KEY',selected_model_id:qwen};
  const root={mode:'reverie',active_model_source:'standard',active_model_index:0,models:[manual],modelscope:ms,
    stream_responses:false,auto_index:false,api_max_retries:0,unknown:{preserve:['中文','😀']}};
  if(split) {
    delete root.models; delete root.modelscope;
    root.provider_files={standard:'manual.json',modelscope:'modelscope.json'};
    jsonFile(path.join(path.dirname(main),'Providers/manual.json'),{provider_id:'standard',models:[manual]});
    jsonFile(path.join(path.dirname(main),'Providers/modelscope.json'),{provider_id:'modelscope',chat:ms,unknown:'keep'});
  }
  if(target) root.use_workspace_config=true;
  jsonFile(main,root);
  return main;
}
async function openFixture(project,app) {
  bridge=startBridge(exe,project,app,environment); await bridge.ready;
  const request=async(action,payload={}) => {
    const reply=await bridge.request(action,{projectRoot:project,...payload});
    if(failure) throw failure;
    assert.notEqual(reply.type,'error',reply.error);
    return reply;
  };
  await request('initialize');
  return request;
}
function inspectStore(base) {
  const db=database(base,true);
  try {
    return {
      rows:db.prepare('SELECT * FROM conversations ORDER BY id').all().map(row=>({...row,metadata:JSON.parse(row.metadata)})),
      messages:db.prepare('SELECT * FROM messages ORDER BY session_id,sequence').all(),
      navigation:db.prepare('SELECT * FROM navigation ORDER BY key').all(),
      reads:db.prepare('SELECT * FROM conversation_read_states ORDER BY session_id').all(),
      versions:db.prepare('SELECT * FROM configuration_versions ORDER BY session_id,revision').all(),
    };
  } finally {db.close();}
}
function backupDirectories(base) {
  const directory=path.join(base,'backups');
  return fs.existsSync(directory)&&fs.statSync(directory).isDirectory()
    ? fs.readdirSync(directory).filter(name=>name.startsWith('before-modelscope-')).map(name=>path.join(directory,name)) : [];
}
async function freezeSmoke(split) {
  first.status=200; first.catalog=inventory; first.token=environment.REVERIE_NAMED_TEST_KEY;
  const layout=split?'split':'inline';
  const home=path.join(root,'freeze-'+layout), app=path.join(home,'app');
  const projects=['a','b','c'].map(name=>path.join(home,name));
  for(const project of projects) fs.mkdirSync(project,{recursive:true});
  const [a,b,c]=projects, [dataA,dataB,dataC]=projects.map(project=>projectData(app,project));
  assert.equal(new Set([dataA,dataB,dataC]).size,3,'Freeze fixtures must use distinct project storage directories');
  owner(dataA,a);
  const aio=path.join(app,'.reverie/aio'), main=seedConfig(app,split);
  const sources=[];
  for(const id of ['active','archived','current','deleted','existing-null','existing-invalid']) {
    sources.push(legacySession(dataA,id,id==='archived'?{archived:true,unknown:['keep']}
      :id==='existing-null'?{runtime_config:null}:id==='existing-invalid'?{runtime_config:'invalid snapshot'}:{unknown:{keep:true}}));
  }
  sources.push(legacySession(dataB,'b-unimported',{archived:true,unknown:'keep'}));owner(dataB,b);
  sources.push(legacySession(dataC,'independent',{unknown:'keep'}));owner(dataC,c);
  jsonFile(path.join(dataC,'config.json'),{use_workspace_config:true});
  sources.push(legacySession(aio,'aio-unimported',{assistant_id:'aio',unknown:'keep'}));
  let request=await openFixture(a,app);
  await closeBridge();
  const setup=database(dataA);
  setup.prepare("UPDATE conversations SET deleted=1 WHERE id='deleted'").run();
  setup.prepare("INSERT OR REPLACE INTO navigation VALUES ('selected','current')").run();
  setup.prepare("INSERT OR REPLACE INTO conversation_read_states VALUES ('active',1)").run();
  setup.close();
  request=await openFixture(a,app);
  await request('selectModel',{source:'modelscope',modelId:qwen,sessionId:'current'});
  assert.equal(JSON.parse(fs.readFileSync(main)).active_model_source,'standard');
  const before=inspectStore(dataA);
  await request('selectModel',{source:'modelscope',modelId:qwen});
  const after=inspectStore(dataA);
  assert.deepEqual(after.messages,before.messages);
  assert.deepEqual(after.navigation,before.navigation);
  assert.deepEqual(after.reads,before.reads);
  for(const row of before.rows) {
    const actual=after.rows.find(item=>item.id===row.id);
    if(['active','archived'].includes(row.id)) {
      const {runtime_config,...metadata}=actual.metadata;
      assert.deepEqual(metadata,row.metadata);
      assert.equal(runtime_config.model_ref.source,'standard');
      assert.equal(runtime_config.model_ref.model,'manual-before');
      assert.equal(runtime_config.model_ref.profile_id,'manual-profile');
      assert(!JSON.stringify(runtime_config).includes(environment.REVERIE_NAMED_TEST_KEY));
      assert.deepEqual({...actual,metadata:row.metadata,revision:row.revision},row);
      assert.equal(actual.revision,row.revision+1);
      const versions=after.versions.filter(version=>version.session_id===row.id);
      assert.equal(versions.length,1);assert.equal(versions[0].revision,actual.revision);
      assert.deepEqual(JSON.parse(versions[0].payload),runtime_config);
    } else assert.deepEqual(actual,row);
  }
  assert.equal(inspectStore(dataB).rows[0].metadata.runtime_config.model_ref.model,'manual-before');
  assert.equal(inspectStore(aio).rows[0].metadata.runtime_config.model_ref.model,'manual-before');
  assert(!fs.existsSync(path.join(dataC,'conversations.sqlite3')));
  for(const source of sources) assert(fs.readFileSync(source.file).equals(source.bytes));
  const backupA=backupDirectories(dataA);assert.equal(backupA.length,1);
  const saved=database(backupA[0],true);
  assert.equal(JSON.parse(saved.prepare("SELECT metadata FROM conversations WHERE id='active'").get().metadata).runtime_config,undefined);
  assert.equal(JSON.parse(saved.prepare("SELECT metadata FROM conversations WHERE id='current'").get().metadata).runtime_config.model_ref.source,'modelscope');
  saved.close();
  const backupB=backupDirectories(dataB);assert.equal(backupB.length,1);
  assert(!fs.existsSync(path.join(backupB[0],'conversations.sqlite3')));
  assert(fs.readFileSync(path.join(backupB[0],'sessions/b-unimported.json')).equals(sources[6].bytes));
  const created=(await request('createSession',{name:'new-modelscope-default'})).session.id;
  assert.equal((await request('getConversationConfig',{sessionId:created})).configuration.model_ref.source,'modelscope');
  const repeated=inspectStore(dataA);
  await request('selectModel',{source:'modelscope',modelId:qwen});
  const repeatedAfter=inspectStore(dataA);
  assert.deepEqual(repeatedAfter.rows,repeated.rows);assert.deepEqual(repeatedAfter.versions,repeated.versions);
  await closeBridge();request=await openFixture(a,app);
  for(const [id,model] of [['active','manual-before'],['current',qwen],[created,qwen]]) {
    const result=await request('runPrompt',{sessionId:id,prompt:'route after restart',noIndex:true});
    assert.equal(result.result?.output_text,'first/'+model,JSON.stringify(result));
    assert.equal(traffic.at(-1).model,model);
  }
  await closeBridge();
  checks.push(layout+' global activation freezes active/archive, other inheriting project and AiO; skips deleted/existing keys/independent config; preserves bytes, versions, navigation and unread; routes old/current/new sessions after restart');

  const workspaceHome=path.join(root,'workspace-'+layout), workspaceApp=path.join(workspaceHome,'app');
  const workspaceA=path.join(workspaceHome,'a'), workspaceB=path.join(workspaceHome,'b');
  fs.mkdirSync(workspaceA,{recursive:true});fs.mkdirSync(workspaceB,{recursive:true});
  const workspaceData=projectData(workspaceApp,workspaceA), otherData=projectData(workspaceApp,workspaceB);
  const globalConfig=seedConfig(workspaceApp,split,'global-before');
  const workspaceConfig=seedConfig(workspaceApp,split,'workspace-before',path.join(workspaceData,'config.json'));
  legacySession(workspaceData,'workspace-old');owner(workspaceData,workspaceA);legacySession(otherData,'global-old');owner(otherData,workspaceB);
  const workspaceAio=path.join(workspaceApp,'.reverie/aio');legacySession(workspaceAio,'global-aio');
  const originalGlobal=fs.readFileSync(globalConfig);
  request=await openFixture(workspaceA,workspaceApp);
  await request('selectModel',{source:'modelscope',modelId:qwen});
  assert.equal(inspectStore(workspaceData).rows[0].metadata.runtime_config.model_ref.model,'workspace-before');
  assert.equal(JSON.parse(fs.readFileSync(workspaceConfig)).active_model_source,'modelscope');
  assert(fs.readFileSync(globalConfig).equals(originalGlobal));
  assert(!fs.existsSync(path.join(otherData,'conversations.sqlite3')));
  assert(!fs.existsSync(path.join(workspaceAio,'conversations.sqlite3')));
  await closeBridge();
  checks.push(layout+' workspace activation freezes only its own old effective model and leaves global inheritors/AiO untouched');

  const failureHome=path.join(root,'failure-'+layout), failureApp=path.join(failureHome,'app');
  const failureA=path.join(failureHome,'a'), failureB=path.join(failureHome,'b');
  fs.mkdirSync(failureA,{recursive:true});fs.mkdirSync(failureB,{recursive:true});
  // A colliding digest directory sorts before the legacy directory blocked below.
  const failureDataB=projectData(failureApp,failureB), failureDataA=projectData(failureApp,failureA);
  const failureConfig=seedConfig(failureApp,split);
  legacySession(failureDataA,'before-failure');owner(failureDataA,failureA);legacySession(failureDataB,'retry-import');owner(failureDataB,failureB);
  const failureAio=path.join(failureApp,'.reverie/aio');legacySession(failureAio,'retry-aio');
  request=await openFixture(failureA,failureApp);
  const originalDefaults=fs.readFileSync(failureConfig);
  const invalid=await bridge.request('selectModel',{projectRoot:failureA,source:'modelscope',modelId:'invalid/not-in-the-inventory'});
  assert.equal(invalid.type,'error');assert.equal(backupDirectories(failureDataA).length,0);
  assert(!fs.existsSync(path.join(failureDataB,'conversations.sqlite3')));
  assert(fs.readFileSync(failureConfig).equals(originalDefaults));
  const blockedRootBackup=path.join(failureApp,'.reverie/backups');
  fs.writeFileSync(blockedRootBackup,'block configuration backup');
  const rootBackupError=await bridge.request('selectModel',{projectRoot:failureA,source:'modelscope',modelId:qwen});
  assert.equal(rootBackupError.type,'error');assert.equal(backupDirectories(failureDataA).length,0);
  assert(fs.readFileSync(failureConfig).equals(originalDefaults));
  fs.unlinkSync(blockedRootBackup);
  fs.writeFileSync(path.join(failureDataB,'backups'),'block session backup');
  const partial=await bridge.request('selectModel',{projectRoot:failureA,source:'modelscope',modelId:qwen});
  assert.equal(partial.type,'error');assert.match(partial.error,/after freezing 1 conversations/);
  assert(partial.error.replaceAll('\\','/').includes(failureDataB.replaceAll('\\','/')), JSON.stringify({error:partial.error,expected_path:failureDataB}));assert(fs.readFileSync(failureConfig).equals(originalDefaults));
  const partialState=inspectStore(failureDataA);
  assert.equal(partialState.rows[0].metadata.runtime_config.model_ref.model,'manual-before');
  assert(!fs.existsSync(path.join(failureDataB,'conversations.sqlite3')));
  fs.unlinkSync(path.join(failureDataB,'backups'));
  await request('selectModel',{source:'modelscope',modelId:qwen});
  assert.deepEqual(inspectStore(failureDataA).rows,partialState.rows);
  assert.deepEqual(inspectStore(failureDataA).versions,partialState.versions);
  assert.equal(inspectStore(failureDataB).rows[0].metadata.runtime_config.model_ref.model,'manual-before');
  assert.equal(inspectStore(failureAio).rows[0].metadata.runtime_config.model_ref.model,'manual-before');
  const unknownProject=path.join(failureHome,'unknown'), unknownData=projectData(failureApp,unknownProject);
  legacySession(unknownData,'unknown-owner');
  const beforeUnknown=fs.readFileSync(failureConfig);
  const unknownOwner=await bridge.request('selectModel',{projectRoot:failureA,source:'modelscope',modelId:glm});
  assert.equal(unknownOwner.type,'error');assert.match(unknownOwner.error,/owner is unknown/);
  assert(unknownOwner.error.replaceAll('\\','/').includes(unknownData.replaceAll('\\','/')), JSON.stringify({error:unknownOwner.error,expected_path:unknownData}));assert(!fs.existsSync(path.join(unknownData,'conversations.sqlite3')));
  assert(fs.readFileSync(failureConfig).equals(beforeUnknown));
  await closeBridge();
  checks.push(layout+' invalid target/config backup failure has no freeze; later session backup failure preserves old defaults and earlier freezes; retry is idempotent; unknown owner fails closed with exact directory');
}
try {
  for (const split of [false,true]) {
    const layout = split ? 'split' : 'inline';
    const project = path.join(root,layout), app = path.join(project,'app');
    const dir = path.join(app,'.reverie');
    fs.mkdirSync(path.join(dir,'Providers'),{recursive:true});
    const main = path.join(dir,'config.json'), profile = path.join(dir,'Providers/modelscope.json');
    const cfg = {api_url:first.url+'/v1/messages/',api_key:'fixture-literal',timeout:'52',max_tokens:4100};
    fs.writeFileSync(main,JSON.stringify({mode:'reverie',active_model_source:'standard',models:[],
      stream_responses:false,auto_index:false,api_max_retries:0,...(split ? {provider_files:{modelscope:'modelscope.json'}} : {modelscope:cfg})}));
    if (split) fs.writeFileSync(profile,JSON.stringify({provider_id:'modelscope',chat:cfg,extra:'untouched'}));
    first.status=200; first.catalog=inventory; first.token=environment.REVERIE_NAMED_TEST_KEY;
    const readConfig = () => split ? JSON.parse(fs.readFileSync(profile)).chat : JSON.parse(fs.readFileSync(main)).modelscope;
    const launch = async () => {bridge=startBridge(exe,project,app,environment); await bridge.ready; await request('initialize');};
    async function request(action,payload={}) {
      const r = await bridge.request(action,{projectRoot:project,...payload});
      if (failure) throw failure;
      assert.notEqual(r.type,'error',r.error);
      if (action !== 'revealProviderSecret') {
        for (const secret of ['fixture-literal',environment.REVERIE_NAMED_TEST_KEY]) assert(!JSON.stringify(r).includes(secret),action);
      }
      return r;
    }
    const patch = values => request('setProviderConfig',{source:'modelscope',patch:values});
    const select = (modelId,reasoning,sessionId) => request('selectModel',{source:'modelscope',modelId,reasoning,sessionId});
    const refresh = sessionId => request('refreshModelSources',{sessionId});
    const talk = async (sessionId,where,model) => {
      const r = await request('runPrompt',{sessionId,prompt:'reply with the fixture identifier',noIndex:true});
      assert.equal(r.result?.output_text,where+'/'+model,JSON.stringify(r.result));
      return traffic.at(-1);
    };
    await launch();
    let rows=source(await request('getModelSources'));
    assert.equal(rows.models.length,6); assert.equal(rows.catalog_live,false);
    assert.equal(rows.api_key_source,'config'); assert.equal(rows.enabled,true);
    assert.equal(rows.config.values.api_url,first.url+'/v1');
    assert.equal((await request('revealProviderSecret',{kind:'provider',source:'modelscope',field:'api_key'})).value,'fixture-literal');
    assert.equal((await bridge.request('revealProviderSecret',{kind:'provider',source:'modelscope',field:'api_url'})).type,'error');
    assert.equal(source(await patch({api_key_env:'REVERIE_NAMED_TEST_KEY'})).api_key_source,'env');
    assert.equal((await request('revealProviderSecret',{kind:'provider',source:'modelscope'})).value,'');
    await select(qwen,'low');
    const session=(await request('createSession',{name:layout})).session.id;
    let c=await request('getConversationConfig',{sessionId:session});
    assert.deepEqual(c.configuration.provider_settings,{max_tokens:4100,timeout:52,reasoning_effort:'low'});
    c.configuration.provider_settings={max_tokens:711,timeout:67,reasoning_effort:'medium'};
    await request('getConversationConfig',{sessionId:session,revision:c.revision,configuration:c.configuration});
    await select(qwen,'none',session);
    let hit=await talk(session,'first',qwen);
    assert.deepEqual(hit.kwargs,{enable_thinking:false}); assert.equal(hit.effort,undefined); assert.equal(hit.max,711);
    await select(qwen,'low',session);
    hit=await talk(session,'first',qwen);
    assert.deepEqual(hit.kwargs,{enable_thinking:true}); assert.equal(hit.effort,'low');
    await select(glm,'high',session);
    hit=await talk(session,'first',glm);
    assert.deepEqual(hit.kwargs,{enable_thinking:true,reasoning_effort:'high'}); assert.equal(hit.max,711);
    await select(step,'medium',session);
    hit=await talk(session,'first',step);
    assert.deepEqual(hit.kwargs,{reasoning_effort:'medium'}); assert.equal(hit.top_p,0.95);
    await select(fixed,undefined,session);
    assert.equal((await talk(session,'first',fixed)).kwargs,undefined);
    await select(legacy,'off',session);
    assert(source(await request('getModelSources',{sessionId:session})).models.some(m=>m.id===legacy && m.deprecated));
    assert.deepEqual((await talk(session,'first',legacy)).kwargs,{reasoning_effort:false});
    c=await request('getConversationConfig',{sessionId:session});
    assert.equal(c.configuration.provider_settings.timeout,67);
    assert.equal(source(await request('getWorkspaceConfig')).selected_model_id,qwen);
    checks.push(layout+' credentials, historical URL and model, independent session limits and wire parameters for four model families');

    rows=source(await refresh(session));
    assert.equal(rows.catalog_live,true);
    assert.equal(rows.models.length,3);
    const entry=rows.models.find(m=>m.id===unknown.id);
    assert.equal(entry.context_length,32768); assert.equal(entry.vision,true); assert.equal(entry.tool_calling,false);
    assert.equal(entry.reasoning.control,'fixed');
    await select(unknown.id,undefined,session);
    hit=await talk(session,'first',unknown.id);
    assert.equal(hit.max,320); assert.equal(hit.tools,false);
    const savedCache=readConfig().model_catalog;
    const key=createHash('sha256').update(first.url+'/v1/models\0'+environment.REVERIE_NAMED_TEST_KEY).digest('hex');
    assert.equal(savedCache.connection_key,key);
    first.status=503;
    const failed=await refresh(session);
    assert.match(failed.catalog_error,/503/); assert.deepEqual(source(failed).models,rows.models);
    assert.deepEqual(readConfig().model_catalog,savedCache);
    const before=traffic.length; await closeBridge(); await launch();
    assert.equal(source(await request('getModelSources',{sessionId:session})).selected_model_id,unknown.id);
    assert.equal(traffic.length,before);
    await talk(session,'first',unknown.id);
    first.status=200;
    first.catalog={data:[{id:qwen,reasoning:false},{id:glm,thinking_control:'fixed'}]};
    rows=source(await refresh(session));
    for (const [id,control] of [[qwen,'none'],[glm,'fixed']]) {
      const row=rows.models.find(m=>m.id===id);
      assert.equal(row.reasoning.control,control);
      assert.deepEqual(row.reasoning.options,[]);
      await select(id,'high',session);
      const actual=await talk(session,'first',id);
      assert.equal(actual.kwargs,undefined);
      assert.equal(actual.effort,undefined);
    }
    first.catalog={data:[]};
    const empty=source(await refresh(session));
    assert.equal(empty.catalog_live,true); assert.deepEqual(empty.models,[]);
    await closeBridge(); await launch(); assert.deepEqual(source(await request('getModelSources',{sessionId:session})).models,[]);
    const missing=await bridge.request('runPrompt',{sessionId:session,prompt:'do not switch',noIndex:true});
    assert.equal(missing.type,'error'); assert.match(missing.error,/not found|unavailable/i);
    const held = {started:Promise.withResolvers(), release:Promise.withResolvers()};
    first.hold = held;
    const pending = bridge.request('refreshModelSources',{projectRoot:project,sessionId:session});
    try {
      await Promise.race([held.started.promise, pending.then(r=>{throw Error('Refresh returned before its HTTP request: '+r.type);})]);
      await patch({api_url:second.url+'/chat/completions'});
    } finally { held.release.resolve(); }
    const stale = await pending;
    assert.equal(stale.type,'error'); assert.match(stale.error,/connection changed/i);
    assert.equal(source(await request('getModelSources')).catalog_live,false);
    await select(qwen,'low',session); await talk(session,'second',qwen);
    await refresh(session);
    assert.equal(source(await patch({api_key_env:'REVERIE_MODELSCOPE_ABSENT_KEY'})).api_key_source,'none');
    assert.equal(source(await request('getModelSources')).catalog_live,false);
    const denied=await bridge.request('runPrompt',{sessionId:session,prompt:'no key',noIndex:true});
    assert.equal(denied.type,'error'); assert.match(denied.error,/API key/);
    const configFile = split ? profile : main;
    const disabled = JSON.parse(fs.readFileSync(configFile));
    (split ? disabled.chat : disabled.modelscope).enabled = false;
    fs.writeFileSync(configFile,JSON.stringify(disabled));
    assert.equal(source(await request('getModelSources')).enabled,false);
    const disabledRun=await bridge.request('runPrompt',{sessionId:session,prompt:'disabled',noIndex:true});
    assert.equal(disabledRun.type,'error'); assert.match(disabledRun.error,/disabled/i);
    if(split) {
      assert.equal(JSON.parse(fs.readFileSync(main)).modelscope,undefined);
      assert.equal(JSON.parse(fs.readFileSync(profile)).extra,'untouched');
    }
    checks.push(layout+' live inventory, per-model limits, empty list, failure fallback and restart');
    checks.push(layout+' stale in-flight refresh, URL and credential isolation, missing key and disabled provider');
    await closeBridge();
    await freezeSmoke(split);
  }
  const report=path.join(root,'report.json');
  fs.writeFileSync(report,JSON.stringify({passed:true,checks,traffic,sha256:createHash('sha256').update(fs.readFileSync(exe)).digest('hex')},null,2));
  console.log(JSON.stringify({passed:true,checks:checks.length,requests:traffic.length,report}));
} finally {
  if(bridge){bridge.child.kill();await bridge.closed;}
  for(const s of [first,second]) {s.instance.closeAllConnections(); await new Promise(resolve=>s.instance.close(resolve));}
}
