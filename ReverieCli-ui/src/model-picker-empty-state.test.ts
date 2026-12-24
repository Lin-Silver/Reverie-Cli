import {expect,it} from 'vitest';
import {modelPickerEmptyLabel} from './model-picker-empty-state';
import type {ModelRecord,ModelSource} from './types';

const source=(fields:Partial<ModelSource>={}):ModelSource=>({
  id:'opencode',display_name:'OpenCode',active:false,selected_model_id:'',models:[],...fields,
});
const unavailable=()=>source({catalog_status:'unavailable',catalog_live:false,catalog_stale:false});
const current=()=>source({catalog_status:'live',catalog_live:true,catalog_stale:false});
const stale=()=>source({catalog_status:'stale',catalog_live:false,catalog_stale:true});

it('distinguishes an unavailable API catalogue from a confirmed empty live receipt',()=>{
  expect(modelPickerEmptyLabel(unavailable(),false)).toBe('provider.opencodeUnavailable');
  expect(modelPickerEmptyLabel(current(),false)).toBe('目录为空');
});
it('does not represent an empty, stale catalogue as a currently confirmed result',()=>{
  expect(modelPickerEmptyLabel(stale(),false)).toBe('provider.opencodeStale');
});
it('labels an in-flight refresh of an empty OpenCode source instead of prompting another refresh',()=>{
  expect(modelPickerEmptyLabel(unavailable(),true)).toBe('正在加载…');
  expect(modelPickerEmptyLabel(stale(),true)).toBe('正在加载…');
});
it('preserves no-match text when real catalogue rows exist but none matched the query',()=>{
  const withRows={...current(),models:[{id:'fixture'} as ModelRecord]};
  expect(modelPickerEmptyLabel(withRows,false)).toBe('没有匹配的模型');
  expect(modelPickerEmptyLabel(withRows,true)).toBe('没有匹配的模型');
});
it('does not present contradictory or incomplete OpenCode receipt flags as a confirmed empty result',()=>{
  expect(modelPickerEmptyLabel(source({catalog_status:'live',catalog_live:false,catalog_stale:false}),false)).toBe('结果未确认');
  expect(modelPickerEmptyLabel(source({catalog_status:'unavailable',catalog_stale:true}),false)).toBe('结果未确认');
  expect(modelPickerEmptyLabel(source(),false)).toBe('结果未确认');
});
it('preserves existing behavior for other source families; their catalogue statuses use a different contract',()=>{
  expect(modelPickerEmptyLabel({...unavailable(),id:'custom:fixture'},false)).toBe('没有匹配的模型');
  expect(modelPickerEmptyLabel({...current(),id:'standard'},true)).toBe('没有匹配的模型');
});
