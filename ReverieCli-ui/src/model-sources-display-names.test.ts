import {expect,it} from 'vitest';
import {activeSourceId,coreSourceId,customProviderIdOf,expandModelSources,settingsModelSources} from './model-sources';
import type {CustomProviderRecord,ModelSource} from './types';

const source=(id:string,display_name:string):ModelSource=>({id,display_name,active:false,selected_model_id:'',models:[]});
function provider(id:string,name:string,active=false):CustomProviderRecord{
  return {id,name,active,enabled:true,format:'openai',format_label:'OpenAI',base_url:'',models_url:'',
    api_key_masked:'',api_key_configured:false,api_key_source:'none',selected_model_id:'shared-model',
    selected_model_display_name:'Shared model',max_context_tokens:0,max_tokens:0,supports_vision:false,
    thinking:false,model_context_limits:{},models_synced_at:0,models:[]};
}
function custom(...providers:CustomProviderRecord[]):ModelSource{
  return {...source('custom','Custom provider'),custom_providers:providers};
}
const names=(rows:ModelSource[])=>rows.map(row=>row.display_name);
function byId(rows:ModelSource[]){return Object.fromEntries(rows.map(row=>[row.id,row.display_name]).sort(([a],[b])=>a.localeCompare(b)));}

it('distinguishes same-name providers without changing native names, provider IDs, models or active selection',()=>{
  const east=provider('east','Gateway',true),west=provider('west','Gateway');
  const aggregate=custom(east,west),original=JSON.stringify(aggregate);
  const rows=expandModelSources([aggregate]);
  expect(names(rows)).toEqual(['Gateway (east)','Gateway (west)']);
  expect(rows.map(row=>[row.id,coreSourceId(row),customProviderIdOf(row),row.selected_model_id])).toEqual([
    ['custom:east','custom','east','shared-model'],['custom:west','custom','west','shared-model']]);
  expect(rows[0].models).toBe(east.models);
  expect(activeSourceId(rows,'custom')).toBe('custom:east');
  expect(JSON.stringify(aggregate)).toBe(original);
  expect(settingsModelSources([aggregate])[0]).toBe(aggregate);
});
it('keeps the built-in label untouched when a custom provider has the same visible name',()=>{
  const builtin=source('standard','Gateway');
  const rows=expandModelSources([custom(provider('east','Gateway')),builtin]);
  expect(names(rows)).toEqual(['Gateway (east)','Gateway']);
  expect(rows[1]).toBe(builtin);
});
it('reserves literal display names before generating qualifiers so a disambiguated label is never another source’s label',()=>{
  const east=provider('east','Gateway'),west=provider('west','Gateway'),literal=provider('literal','Gateway (east)');
  const reserved=source('standard','Gateway (east) #2');
  const rows=expandModelSources([custom(east,west,literal),reserved]);
  expect(names(rows)).toEqual(['Gateway (east) #3','Gateway (west)','Gateway (east)','Gateway (east) #2']);
  expect(byId(expandModelSources([reserved,custom(literal,west,east)]))).toEqual(byId(rows));
});
it('treats visibly collapsed spacing as a collision without renaming distinct or case-sensitive names',()=>{
  const rows=expandModelSources([custom(provider('one','Same  Relay'),provider('two','Same Relay'),
    provider('three','Other Relay'),provider('four','other relay'))]);
  expect(names(rows)).toEqual(['Same  Relay (one)','Same Relay (two)','Other Relay','other relay']);
});
it('only qualifies labels against visible sources and leaves ordinary fallback labels unchanged',()=>{
  const rows=expandModelSources([source('unlimitedsurf','Gateway'),custom(provider('one','Gateway'),provider('two',''))]);
  expect(names(rows)).toEqual(['Gateway','two']);
});
