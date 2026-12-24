// @vitest-environment jsdom
import {cleanup,render,screen,within} from '@testing-library/react';
import {afterEach,describe,expect,it} from 'vitest';
import {I18nProvider} from './i18n';
import {MemoryOperationReceiptSummary} from './MemoryOperationReceiptSummary';

afterEach(cleanup);
function show(language:'zh-CN'|'en-US',receipt:unknown){
  render(<I18nProvider language={language}><MemoryOperationReceiptSummary receipt={receipt}/></I18nProvider>);
  return within(screen.getByRole('region',{name:language==='en-US'?'Returned memory operation details':'记忆操作返回详情'}));
}
const translations={
  'zh-CN':{note:'这仅是内核返回的回执，尚未通过独立读取核实结果。',revision:'内核返回原生版本：',unknownRevision:'内核返回原生版本未确认。',
    changed:'内核报告已返回替换记忆。',unchanged:'内核报告未返回替换记忆。',unknownChanged:'内核返回的纠正结果未确认。',
    id:'返回的替换记忆 ID：',version:'返回的替换记忆版本：',unknownId:'替换记忆 ID 未确认。',unknownVersion:'替换记忆版本未确认。',
    conflict:'纠正回执字段不一致；请仅参考原始回执。',deleted:'内核报告 deleted=true。',notDeleted:'内核报告 deleted=false。',unknownDeleted:'内核返回的删除结果未确认。',
    hard:'内核返回的删除模式：硬删除。',soft:'内核返回的删除模式：软删除。',unknownMode:'内核返回的删除模式未确认。',erase:'硬删除不代表安全擦除。',
    ambiguous:'回执类型不一致；请仅参考原始回执。'},
  'en-US':{note:'This is the kernel’s returned receipt only; the result has not been verified by an independent read.',revision:'Returned native revision: ',unknownRevision:'Returned native revision is unconfirmed.',
    changed:'The kernel reports a replacement memory was returned.',unchanged:'The kernel reports no replacement memory was returned.',unknownChanged:'The returned correction result is unconfirmed.',
    id:'Returned replacement memory ID: ',version:'Returned replacement memory version: ',unknownId:'Replacement memory ID is unconfirmed.',unknownVersion:'Replacement memory version is unconfirmed.',
    conflict:'The correction receipt fields disagree; refer to the raw receipt only.',deleted:'The kernel reports deleted=true.',notDeleted:'The kernel reports deleted=false.',unknownDeleted:'The returned deletion result is unconfirmed.',
    hard:'Returned deletion mode: hard deletion.',soft:'Returned deletion mode: soft deletion.',unknownMode:'Returned deletion mode is unconfirmed.',erase:'Hard deletion does not establish secure erasure.',
    ambiguous:'The receipt type is inconsistent; refer to the raw receipt only.'}
} as const;
describe('existing correction/deletion receipt display only',()=>{
  for(const language of ['zh-CN','en-US'] as const){
    const w=translations[language];
    it(language+' describes a returned replacement ID/version and revision without claiming persistent verification',()=>{
      const result=Object.freeze({changed:true,native_revision:17,item:Object.freeze({id:'mem_synthetic',version:3,content:'NOT PART OF SUMMARY'})});
      const view=show(language,result);
      expect(view.getByText(w.note)).toBeTruthy();
      expect(view.getByText(w.revision+'17')).toBeTruthy();
      expect(view.getByText(w.changed)).toBeTruthy();
      expect(view.getByText(w.id+'mem_synthetic')).toBeTruthy();
      expect(view.getByText(w.version+'3')).toBeTruthy();
      expect(view.queryByText('NOT PART OF SUMMARY')).toBeNull();
      expect(result.item.content).toBe('NOT PART OF SUMMARY');
    });
    it(language+' distinguishes a real declined/no replacement receipt from unknown fields',()=>{
      const view=show(language,{changed:false,item:null,native_revision:0});
      expect(view.getByText(w.unchanged)).toBeTruthy();
      expect(view.getByText(w.revision+'0')).toBeTruthy();
      expect(view.queryByText(w.changed)).toBeNull();
    });
    it(language+' never invents a replacement identity for a malformed changed receipt',()=>{
      const view=show(language,{changed:true,item:{id:' ',version:0},native_revision:-1});
      expect(view.getByText(w.unknownId)).toBeTruthy();
      expect(view.getByText(w.unknownVersion)).toBeTruthy();
      expect(view.getByText(w.unknownRevision)).toBeTruthy();
    });
    it(language+' distinguishes a null replacement from a true changed flag as a conflicting receipt',()=>{
      const view=show(language,{changed:true,item:null,native_revision:4});
      expect(view.getByText(w.conflict)).toBeTruthy();
      expect(view.queryByText(w.changed)).toBeNull();
    });
    it(language+' does not infer a returned replacement if changed is true but item is absent',()=>{
      const view=show(language,{changed:true,native_revision:4});
      expect(view.getByText(w.unknownChanged)).toBeTruthy();
      expect(view.queryByText(w.changed)).toBeNull();
    });
    it(language+' leaves a missing deletion mode unconfirmed even when the kernel reports deleted=true',()=>{
      const view=show(language,{deleted:true,native_revision:4});
      expect(view.getByText(w.deleted)).toBeTruthy();
      expect(view.getByText(w.unknownMode)).toBeTruthy();
      expect(view.queryByText(w.hard)).toBeNull();
      expect(view.queryByText(w.soft)).toBeNull();
    });
    it(language+' does not present an item as confirmed when the changed flag disagrees',()=>{
      const view=show(language,{changed:false,item:{id:'unconfirmed-record',version:3},native_revision:4});
      expect(view.getByText(w.conflict)).toBeTruthy();
      expect(view.queryByText(w.id+'unconfirmed-record')).toBeNull();
      expect(view.queryByText(w.changed)).toBeNull();
    });
    it(language+' describes a hard deletion echo without asserting secure erasure or a target',()=>{
      const view=show(language,{deleted:true,hard:true,native_revision:19,id:'NOT AN EXISTING TARGET FIELD'});
      expect(view.getByText(w.deleted)).toBeTruthy();
      expect(view.getByText(w.hard)).toBeTruthy();
      expect(view.getByText(w.erase)).toBeTruthy();
      expect(view.getByText(w.note)).toBeTruthy();
      expect(view.queryByText(/NOT AN EXISTING TARGET FIELD/)).toBeNull();
    });
    it(language+' describes soft mode and false deletion result exactly',()=>{
      const view=show(language,{deleted:false,hard:false,native_revision:1});
      expect(view.getByText(w.notDeleted)).toBeTruthy();
      expect(view.getByText(w.soft)).toBeTruthy();
      expect(view.queryByText(w.deleted)).toBeNull();
    });
    it(language+' marks a malformed deletion mode and result as unknown, not a false boolean',()=>{
      const view=show(language,{deleted:'false',hard:0,native_revision:Number.MAX_SAFE_INTEGER+1});
      expect(view.getByText(w.unknownDeleted)).toBeTruthy();
      expect(view.getByText(w.unknownMode)).toBeTruthy();
      expect(view.getByText(w.unknownRevision)).toBeTruthy();
    });
    it(language+' does not select a successful operation when receipt types conflict',()=>{
      const view=show(language,{changed:true,deleted:true,item:{id:'unconfirmed',version:1},hard:true,native_revision:4});
      expect(view.getByText(w.ambiguous)).toBeTruthy();
      expect(view.queryByText(w.changed)).toBeNull();
      expect(view.queryByText(w.deleted)).toBeNull();
    });
    it(language+' rejects a nonboolean correction result even with an item',()=>{
      const view=show(language,{changed:1,item:{id:'unconfirmed',version:1},native_revision:4});
      expect(view.getByText(w.unknownChanged)).toBeTruthy();
      expect(view.queryByText(w.id+'unconfirmed')).toBeNull();
    });
  }
  it('does not alter existing legacy import-only receipt presentation',()=>{
    const {container}=render(<MemoryOperationReceiptSummary receipt={{receipt:{source_digest:'synthetic',imported:0},native_revision:0}}/>);
    expect(container.textContent).toBe('');
  });
});