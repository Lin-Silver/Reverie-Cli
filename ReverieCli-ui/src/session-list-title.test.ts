import { describe, expect, it } from 'vitest';
import { displaySessionListTitle } from './session-list-title';
import { translate } from './i18n';
describe('display-only ordinary session title',()=>{
  for(const language of ['en-US','zh-CN'] as const){
    const unnamed=language==='en-US'?'Untitled chat':'未命名会话';
    it.each(['',' ','\t\n','\u3000','\u00a0'])(language+' gives a blank legacy string a visible list title (%j)',name=>{
      expect(displaySessionListTitle(name,language)).toBe(unnamed);
      expect(translate(language,'session.manage',{name:displaySessionListTitle(name,language)})).toContain(unnamed);
    });
    it.each(['A session','  A session  ','中文😀','第一行\n第二行','0','Untitled chat'])(language+' preserves nonblank existing names exactly (%j)',name=>{
      expect(displaySessionListTitle(name,language)).toBe(name);
    });
    it(language+' does not change the underlying list metadata',()=>{
      const saved=Object.freeze({id:'existing',name:'  ',message_count:0});
      expect(displaySessionListTitle(saved.name,language)).toBe(unnamed);
      expect(saved).toEqual({id:'existing',name:'  ',message_count:0});
    });
  }
});