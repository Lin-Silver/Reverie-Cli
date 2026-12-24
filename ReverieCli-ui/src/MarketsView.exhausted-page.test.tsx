// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {MarketsView} from './MarketsView';
import {useMarkets} from './market-state';
import type {MarketEntry,MarketSource,MarketsState} from './generated/core-types';

const initial:MarketSource={id:'fixture',name:'Fixture',kind:'directory',location:'fixture/catalog',manifest_path:'fixture.json',builtin:false,enabled:true,status:'cached',error:'',content_sha256:'a'.repeat(64),source_commit:'',entry_count:40,next_cursor:''};
afterEach(()=>{cleanup();Reflect.deleteProperty(window,'reverie');});
function setup() {
  let source=initial;
  let count=40;
  let revision=1;
  const state=():MarketsState=>({revision,sources:[source]});
  const entry=(index:number):MarketEntry=>({id:'fixture:'+index,market_id:source.id,name:'Matching entry '+index,description:'Synthetic cache',version:'',source_kind:'relative',manifest:{},catalog_sha256:source.content_sha256});
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listMarkets')return {type:'markets',markets:state()};
    if(action==='queryMarket'){
      const offset=Number(payload.offset);
      const items=Array.from({length:count},(_,index)=>entry(index)).slice(offset,offset+30);
      return {type:'market.entries',source,items,total:count,offset,next_offset:offset+30<count?offset+30:null,markets:state()};
    }
    throw new Error('Only local passive reads are permitted in this fixture: '+action);
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{request}});
  function Harness(){return <I18nProvider language="en-US"><MarketsView controller={useMarkets(true)}/></I18nProvider>;}
  const view=render(<Harness/>);
  const query=()=>view.container.querySelector<HTMLInputElement>('.market-search input')!;
  return {request,query,shrink:(n:number)=>{count=n;revision++;source={...initial,entry_count:n,content_sha256:'b'.repeat(64)};}};
}
async function goSecond(f:ReturnType<typeof setup>) {
  await screen.findByRole('heading',{name:'Matching entry 0'});
  fireEvent.change(f.query(),{target:{value:'Matching'}});
  await waitFor(()=>expect(f.request).toHaveBeenCalledWith('queryMarket',{market_id:'fixture',query:'Matching',offset:0,limit:30}));
  await screen.findByRole('heading',{name:'Matching entry 0'});
  fireEvent.click(screen.getByRole('button',{name:'Next page'}));
  await screen.findByRole('heading',{name:'Matching entry 30'});
}
it('reports a shrunken cache on an out-of-range page without falsely reporting no matches, and waits for explicit navigation',async()=>{
  const f=setup();await goSecond(f);
  f.shrink(1);
  fireEvent.click(screen.getByRole('button',{name:'Refresh sources'}));
  expect(await screen.findByText('0–0 / 1')).toBeTruthy();
  expect(screen.queryByText('No matching entries in the current cache.')).toBeNull();
  expect(screen.getByText('No entries on this page. Return to the first page to see matching entries.')).toBeTruthy();
  expect(f.query().value).toBe('Matching');
  expect(f.request.mock.calls.at(-1)).toEqual(['queryMarket',{market_id:'fixture',query:'Matching',offset:30,limit:30}]);
  const prior=f.request.mock.calls.length;
  await act(async()=>{await new Promise(resolve=>setTimeout(resolve,250));});
  expect(f.request).toHaveBeenCalledTimes(prior);
  fireEvent.click(screen.getByRole('button',{name:'First page'}));
  await screen.findByRole('heading',{name:'Matching entry 0'});
  expect(screen.getByText('1–1 / 1')).toBeTruthy();
  expect(f.query().value).toBe('Matching');
  expect(f.request.mock.calls.at(-1)).toEqual(['queryMarket',{market_id:'fixture',query:'Matching',offset:0,limit:30}]);
});
it('preserves the true empty-cache message when total really becomes zero',async()=>{
  const f=setup();await goSecond(f);
  f.shrink(0);
  fireEvent.click(screen.getByRole('button',{name:'Refresh sources'}));
  expect(await screen.findByText('0–0 / 0')).toBeTruthy();
  expect(screen.getByText('No matching entries in the current cache.')).toBeTruthy();
  expect(screen.queryByText('No entries on this page. Return to the first page to see matching entries.')).toBeNull();
  expect(f.query().value).toBe('Matching');
});