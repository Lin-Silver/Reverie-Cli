import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {startBridge} from './rust-bridge-client.mjs';

const exe=path.resolve(process.argv[2] || 'ReverieCli-rs/target/release/reverie'+(process.platform==='win32'?'.exe':''));
const base=path.resolve(process.argv[3] || '.runtime/rust-3.0/provider-migration-smoke');
fs.mkdirSync(base,{recursive:true});
const root=fs.mkdtempSync(path.join(base,'case-'));
const app=path.join(root,'app'), project=path.join(root,'project');
const dir=path.join(app,'.reverie'), configFile=path.join(dir,'config.json');
const profile=path.join(dir,'Providers','Existing \u6d4b\u8bd5.json');
const legacy=path.join(dir,'profiles','Inventory.json'), unrelated=path.join(dir,'Providers','Untouched.json');
fs.mkdirSync(project,{recursive:true});
function put(file,value) {
  fs.mkdirSync(path.dirname(file),{recursive:true});
  fs.writeFileSync(file,'\uFEFF'+JSON.stringify(value,null,2)+'\r\n');
}
const read=file=>JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,''));
const key='synthetic-migration-literal-do-not-serialize';
let traffic=0, bridge;
const checks=[];
const server=http.createServer((_req,res)=>{traffic++;res.writeHead(500);res.end();});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
try {
  const provider=id=>({id,name:'Legacy '+id,base_url:'http://127.0.0.1:'+server.address().port+'/v1',
    format:'openai-chat',api_key:key,selected_model_id:'fixture',models:[{id:'fixture',future_model:[id]}],
    model_context_limits:{fixture:96000},future_provider:{id}});
  const index={active_model_source:'custom',auto_index:false,custom_providers:{active_provider_id:'inline',future_section:true,providers:[
    provider('inline'),{id:'profile',profile:path.basename(profile),future_ref:42},
    {...provider('inventory'),catalog_profile:path.basename(legacy)}
  ]},future_root:{untouched:true}};
  put(configFile,index);
  put(profile,{...provider('profile'),provider_id:'profile'});
  put(legacy,{provider_id:'inventory',connection_key:'old',models:[{id:'fixture',future_model:['legacy']}],
    model_context_limits:{fixture:97000}});
  put(unrelated,{provider_id:'different',future_extra:true});
  const original=new Map([configFile,profile,legacy,unrelated].map(file=>[file,fs.readFileSync(file)]));
  const matches=files=>files.forEach(file=>assert(fs.readFileSync(file).equals(original.get(file)),path.basename(file)+' changed'));
  async function open() {
    bridge=startBridge(exe,project,app,{NO_PROXY:'127.0.0.1,localhost',no_proxy:'127.0.0.1,localhost'});
    await bridge.ready;
    return (await call('initialize')).state;
  }
  async function call(action,fields={}) {
    const result=await bridge.request(action,{projectRoot:project,...fields});
    assert(!JSON.stringify(result).includes(key),'SDK reply exposed literal credential');
    assert.notEqual(result.type,'error',result.error);
    return result;
  }
  async function close() {
    await call('shutdown');
    assert.equal((await bridge.closed).code,0);
    bridge=null;
  }
  const providers=state=>state.models.sources.find(source=>source.id==='custom').custom_providers;
  const names=state=>Object.fromEntries(providers(state).map(provider=>[provider.id,provider.name]));
  const initial=names(await open());
  assert.deepEqual(initial,{inline:'Legacy inline',profile:'Legacy profile',inventory:'Legacy inventory'});
  matches([...original.keys()]);
  checks.push('Startup reads three legacy layouts without migrating or modifying bytes');
  const changed=await call('updateCustomProvider',{providerId:'inline',patch:{name:'Explicit edit'}});
  assert.equal(changed.type,'custom-provider.updated');
  assert.equal(changed.provider.name,'Explicit edit');
  assert.equal(changed.transaction.status,'completed');
  const receipt=changed.transaction.receipt;
  assert(typeof receipt==='string' && fs.existsSync(receipt)); 
  const migrated=read(configFile);
  assert.deepEqual(migrated.future_root,index.future_root);
  assert.equal(migrated.custom_providers.future_section,true);
  assert.deepEqual(migrated.custom_providers.providers.find(row=>row.id==='profile'),index.custom_providers.providers[1]);
  const currentProfile=id=>path.join(dir,'Providers',migrated.custom_providers.providers.find(row=>row.id===id).profile);
  const generated=['inline','inventory'].map(currentProfile);
  assert.equal(read(generated[0]).name,'Explicit edit');
  assert.equal(read(generated[1]).model_context_limits.fixture,97000);
  assert.deepEqual(read(generated[1]).models[0].future_model,['legacy']);
  matches([profile,legacy,unrelated]);
  checks.push('Explicit edit migrates inline and inventory, preserves existing profile identity and unknown fields');
  await close();
  const migratedBytes=fs.readFileSync(configFile);
  assert.equal(names(await open()).inline,'Explicit edit');
  assert(fs.readFileSync(configFile).equals(migratedBytes),'Cold startup changed migrated configuration');
  const noChange=await call('updateCustomProvider',{providerId:'inline',patch:{name:'Explicit edit'}});
  assert.equal(noChange.transaction.status,'no_changes');
  assert(fs.readFileSync(configFile).equals(migratedBytes));
  checks.push('Cold restart preserves saved layout; same edit is not re-applied');
  const originalGenerated=fs.readFileSync(generated[0]);
  const external=Buffer.from('synthetic external edit');
  fs.writeFileSync(generated[0],external);
  const rejected=await bridge.request('updateCustomProvider',{projectRoot:project,recovery:{action:'restore',receipt}});
  assert.equal(rejected.type,'error');
  assert(!JSON.stringify(rejected).includes(key),'SDK error exposed literal credential');
  assert(fs.readFileSync(configFile).equals(migratedBytes),'Rejected rollback changed index');
  assert(fs.readFileSync(generated[0]).equals(external),'Rejected rollback overwrote external edit');
  fs.writeFileSync(generated[0],originalGenerated);
  checks.push('Rollback refuses a changed profile before touching the index or overwriting external bytes');
  const restored=await call('updateCustomProvider',{recovery:{action:'restore',receipt}});
  assert.deepEqual(restored.recovery,{status:'completed',action:'restore'});
  matches([...original.keys()]);
  const retainedProfiles=generated.filter(file=>fs.existsSync(file)).length;
  await close();
  assert.deepEqual(names(await open()),initial,'Cold startup picked up a profile outside restored index');
  matches([...original.keys()]);
  assert.equal(traffic,0);
  checks.push('Rollback after restart restores every original byte (including BOM/CRLF), retained files are not loaded and no provider call');
  await close();
  fs.writeFileSync(path.join(root,'report.json'),JSON.stringify({ok:true,checks,retainedProfiles,providerRequests:traffic},null,2));
  console.log(JSON.stringify({ok:true,root,checks,retainedProfiles,providerRequests:traffic}));
} finally {
  if(bridge) {
    bridge.child.kill();
    await bridge.closed.catch(()=>{});
  }
  await new Promise(resolve=>server.close(resolve));
}

