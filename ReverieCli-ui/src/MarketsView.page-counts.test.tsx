// @vitest-environment jsdom
import {cleanup,render} from '@testing-library/react';
import {afterEach,expect,it} from 'vitest';
import {I18nProvider} from './i18n';
import type {MarketsController} from './market-state';
import {MarketsView} from './MarketsView';

afterEach(cleanup);
const source={id:'fixture',name:'Local fixture',kind:'directory',enabled:true,status:'cached',entry_count:0};
type EmptyKind='none'|'zero'|'past';
const cases:Array<[string,unknown,unknown,number,string|null,EmptyKind]>=[
  ['first page',0,40,2,'1–2 / 40','none'],['last page',30,32,2,'31–32 / 32','none'],
  ['true zero',0,0,0,'0–0 / 0','zero'],['shrunk to zero',30,0,0,'0–0 / 0','zero'],
  ['past last page',30,1,0,'0–0 / 1','past'],['offset equals total',30,30,0,'0–0 / 30','past'],
  ['top of safe range',Number.MAX_SAFE_INTEGER-1,Number.MAX_SAFE_INTEGER,1,'9007199254740991–9007199254740991 / 9007199254740991','none'],
  ['missing total',0,undefined,0,null,'none'],['null total',0,null,1,null,'none'],
  ['string offset','0',2,2,null,'none'],['negative offset',-1,2,1,null,'none'],
  ['fractional total',0,0.5,0,null,'none'],['unsafe total',0,Number.MAX_SAFE_INTEGER+1,0,null,'none'],
  ['too many rows',0,1,2,null,'none'],['empty inside nonempty range',0,5,0,null,'none'],
  ['would overflow range',Number.MAX_SAFE_INTEGER,Number.MAX_SAFE_INTEGER,1,null,'none'],
];
for(const language of ['zh-CN','en-US'] as const)for(const [name,offset,total,count,range,empty] of cases){
  it(language+' renders '+name+' without changing the catalog rows',()=>{
    const items=Array.from({length:count},(_,i)=>({id:'entry'+i,market_id:source.id,name:'Fixture '+i,source_kind:'directory',manifest:{}}));
    const draft={marketId:source.id,query:'',offset:0,kind:'directory',name:'',location:'',manifestPath:'',remoteEndpoints:{}};
    const c={draft,state:{revision:1,sources:[source]},page:{source,items,offset,total,next_offset:null}} as unknown as MarketsController;
    const {container}=render(<I18nProvider language={language}><MarketsView controller={c}/></I18nProvider>);
    expect(container.querySelector('.market-pagination span')?.textContent).toBe(range??(language==='en-US'?'Page counts unconfirmed':'分页计数未确认'));
    expect(container.querySelectorAll('.market-entries article').length).toBe(count);
    const emptyText=container.querySelector('.market-empty')?.textContent??'';
    const expected=empty==='zero'?(language==='en-US'?'No matching entries in the current cache.':'当前缓存中没有匹配条目。'):
      empty==='past'?(language==='en-US'?'No entries on this page. Return to the first page to see matching entries.First page':'本页没有条目，请返回第一页查看匹配条目。第一页'):'';
    expect(emptyText).toBe(expected);
  });
}
