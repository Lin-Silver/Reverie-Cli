// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,describe,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import {I18nProvider} from './i18n';

afterEach(cleanup);
type Row=Record<string,unknown>;
const root='C:/synthetic-memory', at='2026-01-01T00:00:00.000000002Z';
function fixture(beforeTags:unknown,afterTags:unknown,wrongOwner=false){
  const before:Row={id:'previous',scope:'project',status:'superseded',type:'preference',version:1,content:'Synthetic unchanged text',
    metadata:{workspace_id:wrongOwner?'different':'fixture-owner'},superseded_by:'latest',supersedes:[],valid_from:'2026-01-01T00:00:00.000000001Z',valid_to:at,source_event_ids:[]};
  const after:Row={...before,id:'latest',status:'active',version:2,metadata:{workspace_id:'fixture-owner'},superseded_by:'',supersedes:['previous'],
    valid_from:at,valid_to:'',provenance:'explicit_correction',source_event_ids:['proof'],evidence:[{event_id:'proof',event_type:'memory_corrected',timestamp:at}]};
  if(beforeTags!==undefined)before.tags=beforeTags;
  if(afterTags!==undefined)after.tags=afterTags;
  return {native_revision:2,native_items:[before,after],
    linked_events:{proof:{id:'proof',workspace_id:'fixture-owner',event_type:'memory_corrected',timestamp:at,payload:{memory_id:'previous'}}},
    native_model_projection_applied:false,native_payloads_returned_as_stored:true};
}
async function open(language:'zh-CN'|'en-US',snapshot:ReturnType<typeof fixture>){
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action!=='getMemoryManagement')throw Error('Unexpected synthetic operation: '+action);
    return {type:'memory.management',operation_id:payload.operationId,memory:{project_root:root,native_available:true,snapshot}};
  });
  window.reverie={request} as unknown as Window['reverie'];
  render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
  const labels=language==='zh-CN'
    ?{read:'读取项目记忆',open:'查看上次纠正',raw:'原始记忆快照',before:'纠正前标签 JSON',after:'纠正后标签 JSON',unknownBefore:'纠正前标签未确认。',unknownAfter:'纠正后标签未确认。',identical:'纠正前后正文相同。',unavailable:'无法核实上次纠正。'}
    :{read:'Read project memory',open:'View last correction',raw:'Raw memory snapshot',before:'Tags before correction (JSON)',after:'Tags after correction (JSON)',unknownBefore:'Tags before correction are unconfirmed.',unknownAfter:'Tags after correction are unconfirmed.',identical:'The before and after text is identical.',unavailable:'The last correction could not be verified.'};
  fireEvent.click(screen.getByRole('button',{name:labels.read}));
  fireEvent.click(await screen.findByRole('button',{name:labels.open+' latest'}));
  expect(JSON.parse(screen.getByLabelText(labels.raw).textContent!)).toEqual(snapshot);
  expect(request.mock.calls.map(([name])=>name)).toEqual(['getMemoryManagement']);
  return {region:within(screen.getByRole('region',{name:labels.open})),labels};
}
describe('verified immediate correction tag readback',()=>{
  for(const language of ['zh-CN','en-US'] as const){
    it(language+' preserves original tag sequence, duplicates and Chinese when correction text was unchanged',async()=>{
      const before=['中文','two','中文'], after=['中文','two','中文','新标签','corrected'];
      const {region,labels}=await open(language,fixture(before,after));
      expect(region.getByText(labels.identical)).toBeTruthy();
      expect(JSON.parse(region.getByLabelText(labels.before).textContent!)).toEqual(before);
      expect(JSON.parse(region.getByLabelText(labels.after).textContent!)).toEqual(after);
    });
    it(language+' reports an actual empty tag list separately from unreturned tags',async()=>{
      const {region,labels}=await open(language,fixture([],undefined));
      expect(JSON.parse(region.getByLabelText(labels.before).textContent!)).toEqual([]);
      expect(region.getByText(labels.unknownAfter)).toBeTruthy();
      expect(region.queryByLabelText(labels.after)).toBeNull();
    });
    it(language+' does not turn malformed tag fields into empty arrays',async()=>{
      const {region,labels}=await open(language,fixture([42,'synthetic'],['valid','corrected']));
      expect(region.getByText(labels.unknownBefore)).toBeTruthy();
      expect(region.queryByLabelText(labels.before)).toBeNull();
      expect(JSON.parse(region.getByLabelText(labels.after).textContent!)).toEqual(['valid','corrected']);
    });
  }
  it('does not include tags from a disputed same-ID predecessor / wrong workspace',async()=>{
    const {region,labels}=await open('zh-CN',fixture(['NOT PART OF VERIFIED TAG VIEW'],['also unavailable'],true));
    expect(region.getByText(labels.unavailable)).toBeTruthy();
    expect(region.queryByLabelText(labels.before)).toBeNull();
    expect(region.queryByLabelText(labels.after)).toBeNull();
    expect(region.queryByText('NOT PART OF VERIFIED TAG VIEW')).toBeNull();
  });
});