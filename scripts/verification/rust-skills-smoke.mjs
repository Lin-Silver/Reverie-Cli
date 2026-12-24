import {verifyBuiltinDistribution} from './rust-builtin-distribution-smoke.mjs';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import http from 'node:http';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';
import {spawnSync} from 'node:child_process';
import {verifyMotion} from './rust-skills-motion.mjs';

const executable=path.resolve(process.argv[2]||`ReverieCli-rs/target/release/reverie${process.platform==='win32'?'.exe':''}`);
const directory=path.resolve(process.argv[3]||'.runtime/rust-3.0/skills-smoke');
fs.mkdirSync(directory,{recursive:true});
const root=fs.mkdtempSync(path.join(directory,'case-'));
const appRoot=path.join(root,'application'),project=path.join(root,'workspace-中文😀'),other=path.join(root,'other-workspace');
const inPlace=process.argv.includes('--installed');
const user=path.join(root,'test-user'),native=inPlace?path.dirname(executable):path.join(root,'native'),assets=path.join(native,'builtin_skills');
for(const folder of [project,other,user,native,path.join(appRoot,'.reverie'),path.join(project,'.git'),path.join(other,'.git')])fs.mkdirSync(folder,{recursive:true});
const installed=path.join(native,path.basename(executable));
if(!inPlace) {
  fs.copyFileSync(executable,installed);
  fs.cpSync(path.join(path.dirname(executable),'builtin_skills'),assets,{recursive:true});
}
const hash=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
const checks=[],requests=[];
const imported=[];
for(const file of ['elayadesign-source.json','emilkowalski-source.json']) {
  const manifest=JSON.parse(fs.readFileSync(path.join(assets,file),'utf8'));
  const reviewed=JSON.parse(fs.readFileSync(new URL('../../ReverieCli-rs/resources/builtin_skills/'+file,import.meta.url),'utf8'));
  assert.deepEqual(manifest,reviewed,file);
  assert.equal(Object.keys(manifest.files).length,file==='emilkowalski-source.json'?33:3);
  if(manifest.license_sha256)assert.equal(hash(fs.readFileSync(path.join(assets,manifest.license_file))),manifest.license_sha256);
  assert(fs.existsSync(path.join(assets,manifest.license_file)));
  for(const [relative,expected] of Object.entries(manifest.files))assert.equal(hash(fs.readFileSync(path.join(assets,relative))),expected,relative);
  imported.push({file,revision:manifest.revision,files:Object.keys(manifest.files).length});
}
checks.push('Standalone native deployment retains the two upstream manifests, all 36 fixed hashes and license files');
const registered=JSON.parse(fs.readFileSync(path.join(assets,'reverie-builtin-skills.json'),'utf8'));
const pixelManifest=JSON.parse(fs.readFileSync(new URL('../../ReverieCli-rs/resources/builtin_skills/pixelcore-source.json',import.meta.url),'utf8'));
assert.deepEqual(JSON.parse(fs.readFileSync(path.join(assets,'pixelcore-source.json'),'utf8')),pixelManifest);
assert.equal(registered.filter(file=>file==='pixelcore/SKILL.md').length,1);
assert.equal(pixelManifest.license_file,'pixelcore/LICENSE');
assert(Object.hasOwn(pixelManifest.files,pixelManifest.license_file));
const pixelRoot=path.join(assets,'pixelcore'),pixelFiles={};
for(const entry of fs.readdirSync(pixelRoot,{recursive:true,withFileTypes:true})) {
  if(entry.isDirectory())continue;
  const file=path.join(entry.parentPath,entry.name);
  assert(entry.isFile(),file);
  pixelFiles[path.relative(assets,file).split(path.sep).join('/')]=hash(fs.readFileSync(file));
}
assert.equal(Object.keys(pixelFiles).length,257);
assert.deepEqual(pixelFiles,pixelManifest.files);
imported.push({file:'pixelcore-source.json',revision:pixelManifest.revision,files:Object.keys(pixelFiles).length});
checks.push('Verify exact PixelCore installation including license, gallery, engine, references and scripts');
assert(registered.includes('photo-to-3d/SKILL.md'));
verifyBuiltinDistribution(assets);
checks.push('Development-only resources are absent from the standalone builtin directory and manifest.');

assert(registered.includes('reverie-motion/SKILL.md'));
const motionFiles=JSON.parse(fs.readFileSync(new URL('../../ReverieCli-rs/resources/builtin_skills/reverie-motion-files.json',import.meta.url),'utf8'));
for(const relative of ['LICENSE','NOTICE.md','PROVENANCE.json','LICENSES/OpenMotion-MIT.txt'])assert(relative in motionFiles);
const motionRoot=path.join(assets,'reverie-motion');
assert(fs.lstatSync(motionRoot).isDirectory());
const installedMotion={};
for(const entry of fs.readdirSync(motionRoot,{recursive:true,withFileTypes:true})) {
  if(entry.isDirectory())continue;
  const file=path.join(entry.parentPath,entry.name);
  const relative=path.relative(motionRoot,file).split(path.sep).join('/');
  assert(entry.isFile() && Object.hasOwn(motionFiles,relative),`Unreviewed Motion entry: ${relative}`);
  installedMotion[relative]=hash(fs.readFileSync(file));
}
assert.deepEqual(installedMotion,motionFiles,'Installed Motion file list and hashes must match the reviewed package');
checks.push(`Standalone deployment matches all ${Object.keys(motionFiles).length} reviewed Motion files and licenses`);

function skill(base,name,body,implicit=true) {
  const folder=path.join(base,name);fs.mkdirSync(path.join(folder,'agents'),{recursive:true});
  fs.writeFileSync(path.join(folder,'SKILL.md'),`---\nname: ${name}\ndescription: >-\n  Native fixture ${name}\n  preserves original evidence.\n---\n${body}`);
  fs.writeFileSync(path.join(folder,'agents/openai.yaml'),`policy:\n  allow_implicit_invocation: ${implicit}\n`);
  return folder;
}
const instructions='# Native skill\n完整原始说明😀\n'+('连续正文及引用 😀\n'.repeat(55));
const packageRoot=skill(path.join(project,'.agents/skills'),'fixture-native',instructions,false);
const reference='原始参考\r\n第二行 😀\n';fs.mkdirSync(path.join(packageRoot,'references'));
fs.writeFileSync(path.join(packageRoot,'references/guide.txt'),reference);
fs.writeFileSync(path.join(packageRoot,'references/binary.dat'),Buffer.from([0,1,2]));
const original=fs.readFileSync(path.join(packageRoot,'SKILL.md'));
skill(path.join(user,'.agents/skills'),'fixture-duplicate','USER_PRIORITY');
skill(path.join(project,'.agents/skills'),'fixture-duplicate','WORKSPACE_SHADOW');
skill(path.join(user,'.agents/skills'),'reverie-motion','USER_SHADOW_OF_BUILTIN');
skill(path.join(project,'.agents/skills'),'reverie-motion','WORKSPACE_SHADOW_OF_BUILTIN');
skill(path.join(user,'.agents/skills'),'motion-user','# User-scope motion guidance');
skill(path.join(project,'.agents/skills'),'motion-workspace','# Workspace-scope motion guidance');
for(let index=0;index<16;index++) {
  skill(path.join(user,'.agents/skills'),`user-bulk-${String(index).padStart(2,'0')}`,`# User catalog fixture ${index}`);
  skill(path.join(project,'.agents/skills'),`workspace-bulk-${String(index).padStart(2,'0')}`,`# Workspace catalog fixture ${index}`);
}
skill(path.join(project,'.agents/skills'),'fixture-container','# Container');
skill(path.join(project,'.agents/skills/fixture-container'),'must-stay-nested','# Nested package');
for(const name of ['fixture-second','fixture-third','fixture-fourth','fixture-fifth'])skill(path.join(project,'.agents/skills'),name,`# ${name}`);
skill(path.join(other,'.agents/skills'),'fixture-native','# OTHER_PROJECT_BODY',false);
const invalid=path.join(project,'.agents/skills/fixture-invalid');fs.mkdirSync(invalid);
fs.writeFileSync(path.join(invalid,'SKILL.md'),'---\nname: [unclosed\n---\nBad YAML');
fs.mkdirSync(path.join(root,'outside'));fs.writeFileSync(path.join(root,'outside/secret.txt'),'PACKAGE_BOUNDARY');
fs.symlinkSync(path.join(root,'outside'),path.join(packageRoot,'external'),process.platform==='win32'?'junction':'dir');
let bridge,held,serverFailure;
const motionCalls=new Map();
function answer(response,body,text) {response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify({choices:[{message:{role:'assistant',content:text},finish_reason:'stop'}]}));}
function tool(response,body,args,name='skill_lookup') {response.writeHead(200,{'content-type':'application/json'});response.end(JSON.stringify({choices:[{message:{role:'assistant',content:null,tool_calls:[{id:`skill-${requests.length}`,type:'function',function:{name,arguments:JSON.stringify(args)}}]},finish_reason:'tool_calls'}]}));}
const server=http.createServer(async(request,response)=>{
  try {
    const chunks=[];for await(const chunk of request)chunks.push(chunk);
    const body=JSON.parse(Buffer.concat(chunks).toString('utf8'));requests.push(body);
    const last=body.messages.at(-1),prompt=body.messages.findLast(message=>message.role==='user').content;
    if(last.role==='tool') {answer(response,body,prompt.startsWith('PIXEL ')?'OK':last.content);return;}
    if(motionCalls.has(prompt)) {
      const {name,args}=motionCalls.get(prompt);
      tool(response,body,args,name);return;
    }
    if(prompt.startsWith('HOLD')) {held={response,body};return;}
    const args={operation:prompt.includes('RESOURCE')?'read_resource':'inspect',skill_name:'fixture-native',force_refresh:true};
    if(args.operation==='read_resource')args.resource_path='references/guide.txt';
    tool(response,body,args,prompt.includes('ALIAS')?'skills_help':'skill_lookup');
  }catch(error){serverFailure=error;response.destroy(error);}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const configuration={mode:'reverie',models:[{model:'skills-fixture',profile_id:'skills-fixture',provider:'openai-chat',base_url:`http://127.0.0.1:${server.address().port}/v1`,api_key:'SKILL_FIXTURE_KEY'}],active_model_source:'standard',active_model_index:0,auto_index:false,stream_responses:false,security:{permission_level:'full_control',permission_mode:'full_access'}};
fs.writeFileSync(path.join(appRoot,'.reverie/config.json'),JSON.stringify(configuration));
const environment={USERPROFILE:user,HOME:user,NO_PROXY:'127.0.0.1,localhost'};
async function request(action,payload={},type) {const reply=await bridge.request(action,payload,30000);if(type)assert.equal(reply.type,type,JSON.stringify(reply));return reply;}
async function run(sessionId,prompt) {const reply=await request('runPrompt',{sessionId,prompt,stream:false},'prompt.result');assert.equal(reply.result.success,true,JSON.stringify(reply));return JSON.parse(reply.result.output_text);}
try {
  bridge=startBridge(installed,project,appRoot,environment);await bridge.ready;
  let state=(await request('initialize',{},'state')).state;
  assert(!state.skills.records.some(row=>row.name==='reverse-skill' && row.scope==='Built-in'));
  checks.push('The native catalog does not register the filtered development-only package.');

  const emil=JSON.parse(fs.readFileSync(path.join(assets,'emilkowalski-source.json'),'utf8'));
  for(const [file,expected] of Object.entries(emil.files)) {
    const [name,...parts]=file.split('/');
    assert(!fs.readFileSync(path.join(assets,file),'utf8').includes('`../'),file);
    if(parts[0]!=='references'&&file!=='review-animations/STANDARDS.md'&&file!=='pick-ui-library/SKILL.md')continue;
    const row=state.skills.records.find(r=>r.key===name&&r.scope==='Built-in'&&!r.shadowed);
    assert(row,name);
    let offset=0,text='';
    for(;;) {
      const part=(await request('lookupSkill',{operation:'read_resource',skill_name:row.path,resource_path:parts.join('/'),body_offset:offset},'skill.lookup')).data;
      assert.equal(part.body_offset,offset);assert.equal(part.content_hash,expected);
      text+=part.body;
      if(part.complete)break;
      assert(part.next_body_offset>offset);offset=part.next_body_offset;
    }
    assert.equal(hash(Buffer.from(text)),expected,file);
  }
  assert(!state.skills.records.some(row=>row.scope==='Built-in'&&['choreograph','animation-performance'].includes(row.key)));
  checks.push('Read the Emil reference set from its owning packages without extra registrations');
  assert(state.skills.records.some(row=>row.name==='photo-to-3d'&&row.scope==='Built-in'));
  assert(!state.skills.records.some(row=>row.name==='reverie-engine'));
  assert(!state.skills.records.some(row=>row.name==='must-stay-nested'));
  assert.equal(state.skills.invalid_count,1);
  const duplicates=state.skills.records.filter(row=>row.name==='fixture-duplicate');assert.equal(duplicates.length,2);
  assert.equal(duplicates.find(row=>!row.shadowed).scope,'User');assert.equal(state.skills.shadowed_count,3);
  const builtinCopies=state.skills.records.filter(row=>row.name==='reverie-motion');
  assert.deepEqual(builtinCopies.map(row=>[row.scope,row.shadowed]),[['Built-in',false],['User',true],['Workspace',true]]);
  checks.push('Discover registered bundled, user and workspace packages with legacy precedence, nested-package boundary, mode gate and invalid YAML diagnostics');
  const inspected=await request('inspectSkill',{skill:'fixture-native'},'skill.inspect');assert.equal(inspected.record.body,instructions.trim());
  const search=await request('lookupSkill',{operation:'search',query:'连续正文',max_results:20},'skill.lookup');assert(search.data.items.some(row=>row.name==='fixture-native'));
  let body='',offset=0,parts=0;
  do {const reply=await request('lookupSkill',{operation:'inspect',skill_name:'fixture-native',body_offset:offset,max_body_chars:200},'skill.lookup');assert([...reply.data.body].length<=200);body+=reply.data.body;parts++;if(reply.data.complete)break;offset=reply.data.next_body_offset;}while(parts<30);
  assert.equal(body,instructions.trim());assert(parts>1);
  const resource=await request('lookupSkill',{operation:'read_resource',skill_name:'fixture-native',resource_path:'references/guide.txt'},'skill.lookup');assert.equal(resource.data.body,reference);
  for(const relative of ['../fixture-second/SKILL.md','external/secret.txt','references/binary.dat'])await request('lookupSkill',{operation:'read_resource',skill_name:'fixture-native',resource_path:relative},'error');
  checks.push('Search complete native bodies, paginate Unicode instructions, preserve reference bytes and reject traversal, junction escape and binary data');
  fs.appendFileSync(path.join(packageRoot,'SKILL.md'),'\nCHANGED');await request('inspectSkill',{skill:'fixture-native'},'error');
  fs.writeFileSync(path.join(packageRoot,'SKILL.md'),original);await request('refreshSkills',{},'skills');
  checks.push('Refuse changed instructions until an explicit rescan without rewriting the package');
  await request('pinSkill',{skill:'fixture-native',draft:true},'skill.pinned');
  const first=(await request('createSession',{name:'Pinned native skills'},'session.created')).session;
  assert.deepEqual((await request('listSkills',{sessionId:first.id},'skills')).skills.pinned.names,['fixture-native']);
  await request('clearPinnedSkills',{draft:true},'skill.pinned');
  const second=(await request('createSession',{name:'Independent pins'},'session.created')).session;
  assert.deepEqual((await request('getSession',{sessionId:second.id,select:false},'session')).skills.pinned.names,[]);
  assert.deepEqual((await request('getSession',{sessionId:first.id,select:false},'session')).skills.pinned.names,['fixture-native']);
  assert.equal((await request('listSessions',{},'sessions')).sessions.current_session_id,second.id);
  await request('pinSkill',{sessionId:first.id,skill:'fixture-second',expectedRevision:-1},'error');
  for(const name of ['fixture-second','fixture-third','fixture-fourth'])assert.equal((await request('pinSkill',{sessionId:first.id,skill:name},'skill.pinned')).status,'pinned');
  assert.equal((await request('pinSkill',{sessionId:first.id,skill:'fixture-fifth'},'skill.pinned')).status,'full');
  checks.push('Persist draft inheritance and independent conversation pins, return session-owned state, reject stale revisions and enforce four slots');
  await request('setSetting',{sessionId:second.id,key:'mode',value:'reverie-gamer'},'setting.updated');
  const gamerCatalog=(await request('listSkills',{sessionId:second.id},'skills')).skills.records;
  assert.equal(gamerCatalog.some(row=>row.name==='reverie-engine'&&row.scope==='Built-in'),registered.includes('reverie-engine/SKILL.md'));
  assert(gamerCatalog.some(row=>row.name==='pixelcore'&&row.scope==='Built-in'));
  assert(!(await request('listSkills',{sessionId:first.id},'skills')).skills.records.some(row=>row.name==='reverie-engine'));
  checks.push('Match Gamer to installed packages and keep any registered Engine exclusive to Gamer across conversations');
  await request('setSetting',{sessionId:second.id,key:'mode',value:'reverie'},'setting.updated');
  const pinned=await run(first.id,'PINNED');assert.equal(pinned.success,true);assert.equal(JSON.parse(pinned.output).body,instructions.trim());
  const firstRequest=requests[0];assert(firstRequest.messages[0].content.includes('"mandatory":true'));assert(firstRequest.messages[0].content.includes(instructions.trim()));
  const loadEvent=bridge.events.find(message=>message.event?.event?.event==='skills_loaded');
  assert(loadEvent);assert(loadEvent.event.event.records.some(record=>record.name==='fixture-native'&&record.complete&&record.sha256===hash(Buffer.from(instructions.trim()))));
  const blocked=await run(second.id,'IMPLICIT reverie motion');assert.equal(blocked.success,false);assert.match(blocked.error,/explicit user request/i);
  const implicitRequest=requests.find(body=>body.messages.at(-1)?.role==='user'&&body.messages.at(-1).content==='IMPLICIT reverie motion');
  const catalogLine=implicitRequest.messages[0].content.split('\n').find(line=>line.startsWith('Skill catalog: ')).slice('Skill catalog: '.length);
  const advertised=JSON.parse(catalogLine);
  const expected=state.skills.records.filter(row=>row.allow_implicit_invocation&&!row.shadowed);
  assert(advertised.length<expected.length,'The fixture must exercise catalog omission under the fixed budget');
  assert(advertised.every(row=>expected.some(candidate=>candidate.path===row.path)));
  assert.equal(new Set(advertised.map(row=>row.path)).size,advertised.length);
  assert.equal(advertised.filter(row=>row.name==='reverie-motion').length,1);
  assert(advertised.some(row=>row.name==='motion-user'));
  assert(advertised.some(row=>row.name==='motion-workspace'));
  assert([...catalogLine].length<=8192);
  assert(advertised.every(row=>!row.mandatory&&!row.explicit));
  checks.push(`Implicit model request fairly rotates built-in, user and workspace entries under the 8192-character catalog budget (${advertised.length}/${expected.length} paths, ${[...catalogLine].length} characters)`);
  const explicit=await run(second.id,'EXPLICIT $fixture-native');assert.equal(JSON.parse(explicit.output).body,instructions.trim());
  const alias=await run(second.id,'ALIAS $fixture-native');assert.equal(alias.success,true);
  const modelReference=await run(second.id,'RESOURCE $fixture-native');assert.equal(JSON.parse(modelReference.output).body,reference);
  checks.push('Load pinned full instructions and body hashes before the actual model request; other skills remain on demand with explicit-only policy and aliases');
  const pixelFile=path.join(pixelRoot,'SKILL.md'),light='references/light.md';
  const marker='a lamp reads as a sticker';
  const pixel=row=>row.key==='pixelcore'&&row.scope==='Built-in'&&!row.shadowed;
  const list=async sessionId=>(await request('refreshSkills',{sessionId},'skills')).skills;
  const inspect=async(sessionId,skill)=>(await request('inspectSkill',{sessionId,skill},'skill.inspect')).record;
  const mode=(sessionId,value)=>request('setSetting',{sessionId,key:'mode',value},'setting.updated');
  const pin=async(sessionId,skill,status,action='pinSkill')=>assert.equal((await request(action,{sessionId,skill},'skill.pinned')).status,status);
  const lookup=async(sessionId,args,type='skill.lookup')=>(await request('lookupSkill',{sessionId,...args},type)).data;
  const readArgs={operation:'read_resource',resource_path:light,max_body_chars:1200,skill_name:'pixelcore',force_refresh:true};
  const checkPixel=async(sessionId,allowed)=>{
    const catalog=await list(sessionId);
    assert.equal(catalog.records.filter(pixel).length,Number(allowed));
    assert(catalog.records.some(r=>r.key==='reverie-motion'&&r.scope==='Built-in'&&!r.shadowed));
    const search=await lookup(sessionId,{operation:'search',query:'pixelcore',max_results:20,force_refresh:true});
    assert.equal(search.items.some(pixel),allowed);
    for(const id of ['$pixelcore',pixelFile]) {
      const record=await inspect(sessionId,id);
      if(!allowed) {
        assert.equal(record,null);
        await lookup(sessionId,{operation:'inspect',skill_name:id},'error');
        await lookup(sessionId,{...readArgs,skill_name:id},'error');
        await pin(sessionId,id,'missing');
        continue;
      }
      assert(pixel(record));assert.equal(record.source_binding.scope,'Built-in');
      assert.equal(record.content_hash,pixelFiles['pixelcore/SKILL.md']);assert(!record.runtime_entry);
      assert.equal(fs.realpathSync.native(record.path),fs.realpathSync.native(pixelFile));
    }
    if(!allowed) {
      assert(!(await lookup(sessionId,{operation:'list',max_results:20})).items.some(pixel));
      return;
    }
    const full=await inspect(sessionId,'pixelcore');
    for(const resource of [null,light,'scripts/new-project.mjs']) {
      const expected=resource?fs.readFileSync(path.join(pixelRoot,resource),'utf8'):full.body;
      let offset=0,text='';
      for(;;) {
        const part=await lookup(sessionId,{operation:resource?'read_resource':'inspect',skill_name:resource?full.path:'pixelcore',resource_path:resource,body_offset:offset,max_body_chars:12000});
        assert.equal(part.body_offset,offset);assert.equal(part.scope,'Built-in');
        assert.equal(part.content_hash,pixelFiles['pixelcore/'+(resource||'SKILL.md')]);
        assert([...part.body].length<=12000);text+=part.body;
        if(part.complete){assert.equal(part.next_body_offset,null);break;}
        assert(part.next_body_offset>offset&&part.next_body_offset<=[...expected].length);
        offset=part.next_body_offset;
      }
      assert.equal(text,expected);assert(offset>0);
    }
    await pin(sessionId,full.path,'pinned');await pin(sessionId,'pixelcore','already');
    assert.deepEqual((await list(sessionId)).pinned.unresolved,[]);
    return full;
  };
  async function modelPixel(sessionId,label,allowed,body) {
    const prompt='PIXEL '+label+' $pixelcore',before=requests.length;
    motionCalls.set(prompt,{name:'skill_lookup',args:readArgs});
    const turn=await request('runPrompt',{sessionId,prompt,stream:false,noIndex:true},'prompt.result');
    assert.equal(turn.result.success,true,turn.result.error);assert.equal(turn.result.output_text,'OK');
    const calls=requests.slice(before);assert.equal(calls.length,2);
    const line=calls[0].messages[0].content.split('\n').find(l=>l.startsWith('Skill catalog: ')).slice('Skill catalog: '.length);
    assert([...line].length<=8192);
    const entry=JSON.parse(line).find(r=>r.name==='pixelcore');
    const result=JSON.parse(calls[1].messages.at(-1).content);
    assert.equal(result.success,allowed);
    if(allowed) {
      assert(entry?.explicit&&entry.mandatory);assert(calls[0].messages[0].content.includes(body));
      assert.equal(result.data.scope,'Built-in');assert(result.data.body.includes(marker));
    }else {
      assert(!entry);assert(!calls.some(c=>JSON.stringify(c.messages).includes(marker)));
      assert(!calls.some(c=>c.messages[0].content.includes('### Required Skill: pixelcore')));
    }
  }
  const fresh=async name=>(await request('createSession',{name},'session.created')).session.id;
  const px=await fresh('PixelCore source and recovery');
  await mode(px,'reverie');const originalPixel=await checkPixel(px,true);
  await modelPixel(px,'initial',true,originalPixel.body);
  await mode(px,'writer');await checkPixel(px,false);
  assert.deepEqual((await list(px)).pinned.unresolved,['pixelcore']);
  const beforeBlocked=requests.length;
  const denied=await request('runPrompt',{sessionId:px,prompt:'Blocked pin',stream:false},'prompt.result');
  assert(!denied.result.success);assert.match(denied.result.error,/unavailable/i);assert.equal(requests.length,beforeBlocked);
  await pin(px,'pixelcore','unpinned','unpinSkill');
  await modelPixel(px,'writer',false);
  await mode(px,'reverie-atlas');await checkPixel(px,false);
  await mode(px,'reverie');assert.deepEqual((await inspect(px,'pixelcore')).source_binding,originalPixel.source_binding);
  await pin(px,'pixelcore','pinned');
  const aio=await fresh('PixelCore AiO');await mode(aio,'aio');const aioPixel=await checkPixel(aio,true);
  await modelPixel(aio,'aio',true,aioPixel.body);
  const gamer=await fresh('PixelCore Gamer');await mode(gamer,'reverie-gamer');await checkPixel(gamer,true);
  const beforeGamer=requests.length;
  assert.match(JSON.stringify(await request('runPrompt',{sessionId:gamer,prompt:'PIXEL gamer $pixelcore',stream:false},'error')),/workflow has not yet been migrated/i);
  assert.equal(requests.length,beforeGamer);
  assert.deepEqual((await request('listSkills',{draft:true},'skills')).skills.pinned.names,[]);
  await mode(px,'writer');
  const independent=skill(path.join(project,'.agents/skills'),'pixelcore','# Workspace-only PixelCore');
  assert.deepEqual((await list(px)).pinned.unresolved,['pixelcore']);
  assert.equal((await inspect(px,'pixelcore')).scope,'Workspace');assert(!(await inspect(px,'pixelcore')).pinned);
  assert.equal(await inspect(px,pixelFile),null);
  assert((await list(aio)).records.some(pixel));assert((await inspect(aio,'pixelcore')).pinned);
  checks.push('Verify mode-bound PixelCore lookup, references, prompt bodies, Writer replay, Atlas exclusion, Gamer gate and independent same-name copies');
  const pending=request('runPrompt',{sessionId:first.id,prompt:'HOLD',stream:false},'prompt.result');
  const deadline=Date.now()+10000;while(!held&&Date.now()<deadline){if(serverFailure)throw serverFailure;await delay(5);}assert(held);
  await request('getState',{projectRoot:other},'state');tool(held.response,held.body,{operation:'inspect',skill_name:'fixture-native',force_refresh:true});held=undefined;
  const heldResult=await pending;assert.equal(heldResult.result.success,true);assert.equal(JSON.parse(JSON.parse(heldResult.result.output_text).output).body,instructions.trim());
  const otherSkills=(await request('refreshSkills',{draft:true},'skills')).skills;
  assert(!otherSkills.records.some(r=>r.key==='pixelcore'&&r.scope==='Workspace'));
  assert.deepEqual(otherSkills.pinned.names,[]);
  checks.push('A running task refreshes its original project catalog after the shared desktop switches workspaces');
  await request('shutdown',{},'shutdown');assert.equal((await bridge.closed).code,0);
  bridge=startBridge(installed,project,appRoot,environment);await bridge.ready;
  assert.equal((await request('listSkills',{sessionId:first.id},'skills')).skills.pinned.names.length,4);
  const restored=(await request('listSkills',{sessionId:px},'skills')).skills;
  assert.deepEqual(restored.pinned.names,['pixelcore']);assert.deepEqual(restored.pinned.unresolved,['pixelcore']);
  assert.equal(await inspect(px,pixelFile),null);assert(!(await inspect(px,'pixelcore')).pinned);
  await mode(px,'reverie');assert.deepEqual((await inspect(px,'pixelcore')).source_binding,originalPixel.source_binding);
  assert((await inspect(px,'pixelcore')).pinned);
  await mode(px,'writer');await pin(px,'pixelcore','unpinned','unpinSkill');
  await pin(px,path.join(independent,'SKILL.md'),'pinned');assert((await inspect(px,'pixelcore')).pinned);
  await mode(px,'reverie');assert.deepEqual((await list(px)).pinned.unresolved,['pixelcore']);
  await pin(px,'pixelcore','unpinned','unpinSkill');
  checks.push('Cold read retains the bound source until explicit release in either direction');
  fs.renameSync(packageRoot,path.join(project,'released-fixture-native'));
  const unavailable=await request('refreshSkills',{sessionId:first.id},'skills');assert.deepEqual(unavailable.skills.pinned.unresolved,['fixture-native']);
  const callsBeforeFailure=requests.length;
  const missing=await request('runPrompt',{sessionId:first.id,prompt:'MISSING',stream:false},'prompt.result');assert.equal(missing.result.success,false);assert.match(missing.result.error,/unavailable/i);assert.equal(requests.length,callsBeforeFailure);
  fs.renameSync(path.join(project,'released-fixture-native'),packageRoot);
  for(const [body,expected] of [['','no instructions'],['x'.repeat(128001),'turn budget']]) {
    fs.writeFileSync(path.join(packageRoot,'SKILL.md'),`---\nname: fixture-native\ndescription: Explicit fixture.\n---\n${body}`);
    const rejected=await request('runPrompt',{sessionId:first.id,prompt:'INVALID_REQUIRED',stream:false},'prompt.result');assert.equal(rejected.result.success,false);assert(rejected.result.error.includes(expected));assert.equal(requests.length,callsBeforeFailure);
  }
  fs.writeFileSync(path.join(packageRoot,'SKILL.md'),original);
  checks.push('Missing, empty and oversized required instructions block the turn before any model request');
  assert.equal((await request('unpinSkill',{sessionId:first.id,skill:'fixture-native'},'skill.pinned')).status,'unpinned');
  assert.deepEqual(fs.readFileSync(path.join(packageRoot,'SKILL.md')),original);
  assert.deepEqual(fs.readFileSync(path.join(appRoot,'.reverie/config.json')),Buffer.from(JSON.stringify(configuration)));
  checks.push('Restore pins after native restart, retain missing-pin diagnostics until explicit release and preserve source/configuration bytes');
  const motion=await verifyMotion({bridge,project,assets,appState:state,motionCalls,checks});
  await request('shutdown',{},'shutdown');assert.equal((await bridge.closed).code,0);
  const report={schema:'reverie.rust-skills-smoke.v1',passed:true,verified_at:new Date().toISOString(),executable:installed,executable_sha256:hash(fs.readFileSync(installed)),root,imported,motion,checks,scope:'Actual standalone Rust deployment, JSONL, files, Unicode chunks, SQLite pins, loopback HTTP model tool execution and installed headless Chromium. Real-model selection and other platforms require separate validation.'};
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(report,null,2)+'\n');
  console.log(JSON.stringify({passed:true,checks:checks.length,report:path.join(root,'report.json')}));
}catch(error){fs.writeFileSync(path.join(root,'failure.json'),JSON.stringify({passed:false,error:String(error),root,checks},null,2)+'\n');throw error;}
finally{if(held)held.response.destroy();if(bridge?.child.exitCode===null){bridge.child.stdin.end();await bridge.closed;}await new Promise(resolve=>server.close(resolve));}
