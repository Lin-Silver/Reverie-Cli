// @vitest-environment jsdom
import {cleanup, render, screen, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {MarketsView} from './MarketsView';
import {useMarkets} from './market-state';
import {I18nProvider} from './i18n';
import type {MarketEntry, MarketSource, MarketsState} from './generated/core-types';

afterEach(cleanup);
const source:MarketSource={id:'local',name:'Fixture directory',kind:'directory',location:'fixture/catalog',
  manifest_path:'marketplace.json',builtin:false,enabled:true,status:'cached',error:'',
  content_sha256:'a'.repeat(64),source_commit:'',entry_count:1,next_cursor:''};

async function setup(kind:unknown, lang:'zh-CN'|'en-US') {
  const state:MarketsState={revision:1,sources:[source]};
  const entry:MarketEntry={id:'local:fixture',market_id:'local',name:'Synthetic fixture',
    description:'Public fixture description',version:'1.0',source_kind:kind as string,
    manifest:{source:{source:'generic-fixture'}},catalog_sha256:'a'.repeat(64)};
  const request=vi.fn(async(action:string,_payload:Record<string,unknown>)=>{
    if(action==='listMarkets')return {type:'markets',markets:state};
    if(action==='queryMarket')return {type:'market.entries',source,items:[entry],total:1,offset:0,next_offset:null,markets:state};
    throw Error('Unexpected mock action '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function Harness(){return <MarketsView controller={useMarkets(true)}/>;}
  render(<I18nProvider language={lang}><Harness/></I18nProvider>);
  const heading=await screen.findByRole('heading',{name:/^Synthetic fixture/});
  return {card:within(heading.closest('article')!),request};
}

it.each([
  ['relative','relative'],
  ['git-subdir','git-subdir'],
  ['future-format','future-format'],
  ['', 'Unknown'],
  ['   ', 'Unknown'],
  [null, 'Unknown'],
] as const)('reports only the returned entry source type (%s)',async(kind,label)=>{
  const {card,request}=await setup(kind,'en-US');
  expect(card.getByText('Source type: '+label)).toBeTruthy();
  expect(card.getByText('Public fixture description')).toBeTruthy();
  expect(card.getByText('1.0')).toBeTruthy();
  expect(card.queryByRole('button',{name:/Prepare/})).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});

it('does not infer the individual entry source from the enclosing market source or raw manifest',async()=>{
  const {card,request}=await setup(undefined,'zh-CN');
  expect(card.getByText('来源类型: 未知')).toBeTruthy();
  expect(card.queryByText('来源类型: directory')).toBeNull();
  expect(card.queryByText('来源类型: generic-fixture')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});
