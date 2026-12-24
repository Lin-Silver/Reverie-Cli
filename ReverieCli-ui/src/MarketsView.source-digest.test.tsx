// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {MarketsView} from './MarketsView';
import {useMarkets} from './market-state';
import type {MarketEntry,MarketSource,MarketsState} from './generated/core-types';

afterEach(()=>{cleanup();Reflect.deleteProperty(window,'reverie');});
const oldHash='a'.repeat(64),newHash='b'.repeat(64);
const warning='Showing results from before the source content changed.';
const source=(hash:string,kind:MarketSource['kind']='directory'): MarketSource=>({id:'fixture',name:'Fixture catalog',kind,location:'fixture/catalog',manifest_path:'fixture.json',builtin:false,enabled:true,status:'cached',error:'',content_sha256:hash,source_commit:'',entry_count:1,next_cursor:''});
const entry=(name:string,hash:string,market:MarketSource):MarketEntry=>({id:market.id+':'+name,market_id:market.id,name,description:'Synthetic catalogue',version:'1',source_kind:market.kind==='mcp_registry'?'mcp_registry':'relative',manifest:{},catalog_sha256:hash});
function setup(kind:MarketSource['kind']='directory',initial=oldHash){
 let active=source(initial,kind),revision=1,hold=false,resolve:((x:unknown)=>void)|undefined,reject:((e:Error)=>void)|undefined;
 const state=():MarketsState=>({revision,sources:[active]});
 const result=()=>({type:'market.entries',source:active,items:kind==='mcp_registry'?[entry('Old page entry',oldHash,active),entry('New page entry',active.content_sha256,active)]:[entry(revision===1?'Initial row':'Current row',active.content_sha256,active)],total:kind==='mcp_registry'?2:1,offset:0,next_offset:null,markets:state()});
 const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
  if(action==='listMarkets')return {type:'markets',markets:state()};
  if(action==='queryMarket') {
   expect(payload).toEqual({market_id:'fixture',query:'',offset:0,limit:30});
   if(hold)return new Promise<unknown>((yes,no)=>{resolve=yes;reject=no;});
   return result();
  }
  throw Error('Unexpected synthetic request '+action);
 });
 Object.defineProperty(window,'reverie',{configurable:true,value:{request}});
 function Harness(){return <I18nProvider language="en-US"><MarketsView controller={useMarkets(true)}/></I18nProvider>;}
 const view=render(<Harness/>);
 return {request,view,update:(hash:string)=>{revision++;active=source(hash,kind);hold=true;fireEvent.click(screen.getByRole('button',{name:'Refresh sources'}));},pending:()=>Boolean(resolve),finish:()=>resolve!(result()),fail:()=>reject!(Error('Synthetic query failed'))};
}

it('identifies a returned page whose known old source digest differs, while retaining normal local read behavior',async()=>{
 const f=setup();await screen.findByRole('heading',{name:/Initial row/});
 expect(screen.queryByText(warning,{exact:false})).toBeNull();
 f.update(newHash);await waitFor(()=>expect(f.pending()).toBe(true));
 expect(screen.getByRole('heading',{name:/Initial row/})).toBeTruthy();
 const status=screen.getByText(warning,{exact:false});expect(status.textContent).toContain(oldHash);expect(status.textContent).toContain(newHash);
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket','listMarkets','queryMarket']);
 await act(async()=>f.finish());await screen.findByRole('heading',{name:/Current row/});
 expect(screen.queryByText(warning,{exact:false})).toBeNull();expect(screen.queryByRole('heading',{name:/Initial row/})).toBeNull();
 expect(f.request.mock.calls).toHaveLength(4);
});

it('preserves a truthful old-page notice after a newer catalogue read fails, without retries',async()=>{
 const f=setup();await screen.findByRole('heading',{name:/Initial row/});f.update(newHash);await waitFor(()=>expect(f.pending()).toBe(true));
 const old=f.request.mock.calls.length;
 await act(async()=>f.fail());expect((await screen.findByRole('alert')).textContent).toBe('Synthetic query failed');
 expect(screen.getByText(warning,{exact:false})).toBeTruthy();expect(screen.getByRole('heading',{name:/Initial row/})).toBeTruthy();
 expect(f.request.mock.calls).toHaveLength(old);
});

it.each([[oldHash,oldHash],['',newHash],[oldHash,'not-a-digest']])('does not infer a changed source from unchanged or unconfirmed digests (%s, %s)',async(initial,next)=>{
 const f=setup('directory',initial);await screen.findByRole('heading',{name:/Initial row/});f.update(next);await waitFor(()=>expect(f.pending()).toBe(true));
 expect(screen.queryByText(warning,{exact:false})).toBeNull();await act(async()=>f.finish());
 expect(screen.getByRole('heading',{name:/Current row/})).toBeTruthy();
});

it('does not mistake individual registry page digests for a changed source receipt',async()=>{
 const f=setup('mcp_registry',newHash);await screen.findByRole('heading',{name:/Old page entry/});
 expect(screen.getByRole('heading',{name:/New page entry/})).toBeTruthy();expect(screen.queryByText(warning,{exact:false})).toBeNull();
 expect(f.request.mock.calls.map(([action])=>action)).toEqual(['listMarkets','queryMarket']);
});
