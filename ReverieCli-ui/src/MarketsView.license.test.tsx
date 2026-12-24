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

async function setup(manifest:MarketEntry['manifest'], lang:'zh-CN'|'en-US', registry=false) {
  const actualSource:MarketSource=registry?{...source,kind:'mcp_registry'}:source;
  const state:MarketsState={revision:1,sources:[actualSource]};
  const entry:MarketEntry={id:'local:fixture',market_id:'local',name:'Synthetic extension',
    description:'Public fixture description',version:'1.0',source_kind:registry?'mcp_registry':'relative',
    manifest,catalog_sha256:'a'.repeat(64)};
  const request=vi.fn(async(action:string,_payload:Record<string,unknown>)=>{
    if(action==='listMarkets')return {type:'markets',markets:state};
    if(action==='queryMarket')return {type:'market.entries',source:actualSource,items:[entry],total:1,offset:0,next_offset:null,markets:state};
    throw Error('Unexpected mock action '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function Harness(){return <MarketsView controller={useMarkets(true)}/>;}
  render(<I18nProvider language={lang}><Harness/></I18nProvider>);
  const heading=await screen.findByRole('heading',{name:/^Synthetic extension/});
  return {card:within(heading.closest('article')!),request};
}

it.each([
  [{license:'MIT'},'MIT'],
  [{license:'Apache-2.0 OR MIT'},'Apache-2.0 OR MIT'],
  [{},'Not declared'],
  [{license:'  '},'Not declared'],
  [{license:{type:'MIT'}},'Unknown'],
  [{license:null},'Unknown'],
  [null,'Unknown'],
] satisfies Array<[MarketEntry['manifest'],string]>)('displays the catalog license declaration without claiming package validation (%s)',async(manifest,label)=>{
  const {card,request}=await setup(manifest,'en-US');
  expect(card.getByText('Catalog-declared license (unverified): '+label)).toBeTruthy();
  expect(card.getByText('Public fixture description')).toBeTruthy();
  expect(card.getByText('1.0')).toBeTruthy();
  expect(card.getByText((_text,element)=>element?.tagName==="PRE"&&element.textContent===JSON.stringify(manifest,null,2))).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});

it('does not guess a license from nested fields and labels absence distinctly in Chinese',async()=>{
  const {card,request}=await setup({metadata:{license:'MIT'}},'zh-CN');
  expect(card.getByText('目录声明的许可证（未核验）: 未声明')).toBeTruthy();
  expect(card.queryByText('目录声明的许可证（未核验）: MIT')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});

it('does not interpret MCP Registry entry license metadata as an ordinary plugin catalog declaration',async()=>{
  const {card,request}=await setup({license:'MIT'},'en-US',true);
  expect(card.queryByText(/Catalog-declared license/)).toBeNull();
  expect(card.getByText('Public fixture description')).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});
