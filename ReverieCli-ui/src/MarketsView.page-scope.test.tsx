// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {MarketsView} from './MarketsView';
import {useMarkets} from './market-state';
import type {MarketEntry,MarketSource,MarketsState} from './generated/core-types';
afterEach(cleanup);

const source:MarketSource={id:'fixture',name:'Fixture',kind:'directory',location:'fixture/catalog',manifest_path:'fixture.json',builtin:false,enabled:true,status:'cached',error:'',content_sha256:'a'.repeat(64),source_commit:'',entry_count:40,next_cursor:''};
const state:MarketsState={revision:1,sources:[source]};
const entry=(name:string):MarketEntry=>({id:'fixture:'+name,market_id:source.id,name,description:'',version:'',source_kind:'relative',manifest:{},catalog_sha256:'a'.repeat(64)});
function result(items:MarketEntry[],offset:number,total:number,next_offset:number|null){
  return {type:'market.entries',source,items,total,offset,next_offset,markets:state};
}
function setup(){
  let finish:((value:ReturnType<typeof result>)=>void)|undefined, fail:((reason:Error)=>void)|undefined;
  const initial=result([entry('Initial row')],0,40,30);
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='listMarkets')return {type:'markets',markets:state};
    if(action==='queryMarket'){
      if(payload.query==='next'&&payload.offset===0)return result([entry('Fresh filtered row')],0,1,null);
      if(payload.query===''&&payload.offset===0)return initial;
      return new Promise<ReturnType<typeof result>>((resolve,reject)=>{finish=resolve;fail=reject;});
    }
    throw Error('Nonlocal or unexpected command '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function Harness(){return <MarketsView controller={useMarkets(true)}/>;}
  const view=render(<Harness/>);
  const query=()=>view.container.querySelector<HTMLInputElement>('.market-search input')!;
  const count=()=>view.container.querySelector('.market-pagination span')?.textContent;
  const rows=()=>view.container.querySelectorAll('.market-entries article');
  const pageButtons=()=>view.container.querySelectorAll<HTMLButtonElement>('.market-pagination button');
  return {request,query,count,rows,pageButtons,hasPending:()=>typeof finish==='function',resolve:(items:MarketEntry[],offset:number,total:number,next:number|null)=>finish!(result(items,offset,total,next)),reject:()=>fail!(Error('Synthetic catalogue request rejected'))};
}

it('does not attribute earlier rows or pagination count to a different query while waiting or after failure',async()=>{
  const f=setup();
  await screen.findByRole('heading',{name:'Initial row'});
  expect(f.count()).toBe('1\u20131 / 40');
  fireEvent.change(f.query(),{target:{value:'failed'}});
  await waitFor(()=>expect(f.hasPending()).toBe(true));
  expect.soft(f.rows()).toHaveLength(0);
  expect.soft(f.count()).toBe('\u2014');
  await act(async()=>f.reject());
  expect((await screen.findByRole('alert')).textContent).toBe('Synthetic catalogue request rejected');
  expect.soft(f.rows()).toHaveLength(0);
  expect.soft(f.count()).toBe('\u2014');
  fireEvent.change(f.query(),{target:{value:'next'}});
  await screen.findByRole('heading',{name:'Fresh filtered row'});
  expect(f.count()).toBe('1\u20131 / 1');
  expect(screen.queryByRole('heading',{name:'Initial row'})).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('does not show previous-offset rows as the new page, then renders the returned offset',async()=>{
  const f=setup();
  await screen.findByRole('heading',{name:'Initial row'});
  expect(f.count()).toBe('1\u20131 / 40');
  fireEvent.click(f.pageButtons()[1]);
  await waitFor(()=>expect(f.hasPending()).toBe(true));
  expect.soft(f.rows()).toHaveLength(0);
  expect.soft(f.count()).toBe('\u2014');
  await act(async()=>f.resolve([entry('Second page row')],30,40,null));
  await screen.findByRole('heading',{name:'Second page row'});
  expect(f.count()).toBe('31\u201331 / 40');
  expect(screen.queryByRole('heading',{name:'Initial row'})).toBeNull();
  expect(f.pageButtons()[1].disabled).toBe(true);
  fireEvent.click(f.pageButtons()[0]);
  await screen.findByRole('heading',{name:'Initial row'});
  expect(f.count()).toBe('1\u20131 / 40');
});
