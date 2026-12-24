import {expect,it} from 'vitest';
import {incompleteLegacyJsonNotice} from './legacy-json-receipt';

const reason='Legacy JSON record is incomplete; no migration defaults were guessed.';
const receipt={present:true,ownership:'unreadable',schema_version:null,revision:null,issues:[reason]};
it('translates the sole native missing-field reason without guessing a field, archive version or record count',()=>{
  expect(incompleteLegacyJsonNotice(receipt,'en-US')).toBe('A legacy JSON record is missing a required field. The importer does not fill in missing fields.');
  expect(incompleteLegacyJsonNotice(receipt,'zh-CN')).toBe('旧版 JSON 中有记录缺少必填字段；导入程序不会代为补全。');
});
it('does not infer the format from a path, absent schema, handwritten wording or unrelated source trouble',()=>{
  for(const value of [
    null,[],{}, {json_path:'memory_items.json'}, {...receipt,present:false}, {...receipt,ownership:'unknown'},
    {...receipt,ownership:'verified'}, {...receipt,ownership:'conflict'}, {...receipt,schema_version:2},
    {...receipt,schema_version:undefined}, {...receipt,revision:undefined}, {...receipt,revision:0},
    {...receipt,issues:[]}, {...receipt,issues:reason}, {...receipt,issues:[{message:reason}]},
    {...receipt,issues:[reason+' ']}, {...receipt,issues:[reason,'second issue']},
    {...receipt,issues:['Legacy JSON record has no explicit memory type.']},
  ])expect(incompleteLegacyJsonNotice(value,'en-US')).toBe(null);
});
