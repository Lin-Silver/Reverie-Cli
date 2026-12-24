import { describe, expect, it } from 'vitest';
import { formatSessionListSummary } from './session-list-summary';
import { translate } from './i18n';

describe('ordinary session list message count',()=>{
  for (const language of ['en-US','zh-CN'] as const) {
    const t=(key:string,values?:Record<string,string|number>)=>translate(language,key,values);
    const summary=(count:unknown,time='10:30')=>formatSessionListSummary(count,time,language,t);
    const unknown=language==='zh-CN'?'消息数未确认':'Message count unconfirmed';
    it.each([0,2,17,Number.MAX_SAFE_INTEGER])(language+' preserves the existing valid stored count %s',count=>{
      expect(summary(count)).toBe(t('session.count',{count,time:'10:30'}));
    });
    it(language+' labels exactly one recorded message without changing the localized time',()=>{
      const time=t('未知');
      expect(summary(1,time)).toBe((language==='en-US'?'1 message':'1 条')+' · '+time);
      expect(summary(1)).toBe(language==='en-US'?'1 message · 10:30':'1 条 · 10:30');
    });
    it(language+' preserves an independently unknown timestamp',()=>{
      expect(summary(0,t('未知'))).toBe(t('session.count',{count:0,time:t('未知')}));
      expect(summary(null,t('未知'))).toBe(unknown+' · '+t('未知'));
    });
    it.each([undefined,null,-1,0.5,Number.MAX_SAFE_INTEGER+1,NaN,Infinity,'0','12','',false,true,{},[]])(language+' distinguishes unconfirmed counts from a recorded zero (%j)',count=>{
      expect(summary(count)).toBe(unknown+' · 10:30');
      expect(summary(count)).not.toBe(summary(0));
    });
    it(language+' does not guess a count from nonnumeric record contents',()=>{
      expect(summary({messages:[{role:'user',content:'fixture'}]})).toBe(unknown+' · 10:30');
    });
  }
});