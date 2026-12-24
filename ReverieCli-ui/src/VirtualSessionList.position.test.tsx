// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it} from 'vitest';
import {VirtualSessionList} from './VirtualSessionList';
import type {SessionInfo} from './types';

afterEach(cleanup);
const sessions=(n:number)=>Array.from({length:n},(_,i)=>({id:'id-'+i,name:'Session '+i} as SessionInfo));
const page=(items:SessionInfo[],label='Current sessions')=><VirtualSessionList items={items} activeId="" regionLabel={label}
  renderItem={s=><button key={s.id} type="button">{s.name}</button>}/>;
function rows(regionLabel:string){
  const region=screen.getByRole('region',{name:regionLabel});
  return within(within(region).getByRole('list')).getAllByRole('listitem');
}
function check(items:SessionInfo[],label:string){
  const window=rows(label);
  expect(window.length>0&&window.length<items.length).toBe(true);
  for(const row of window){
    const name=within(row).getByRole('button').textContent;
    const position=items.findIndex(s=>s.name===name)+1;
    expect(position>0).toBe(true);
    expect(row.getAttribute('aria-posinset')).toBe(String(position));
    expect(row.getAttribute('aria-setsize')).toBe(String(items.length));
  }
  return window;
}
it('exposes positions in the logical set, not merely the mounted rows',()=>{
  const items=sessions(1000);render(page(items));
  expect(check(items,'Current sessions')[0].getAttribute('aria-posinset')).toBe('1');
  fireEvent.scroll(screen.getByRole('region',{name:'Current sessions'}),{target:{scrollTop:990*72}});
  const tail=check(items,'Current sessions');
  expect(Number(tail[0].getAttribute('aria-posinset'))>900).toBe(true);
  expect(tail[tail.length-1].getAttribute('aria-posinset')).toBe('1000');
});
it('uses the supplied filtered group and its new ordering, not a global inventory total or a numeric ID',()=>{
  const all=sessions(360),filtered=all.filter((_,i)=>i%3===0).reverse();
  const view=render(page(all,'Archived sessions'));
  view.rerender(page(filtered,'Archived sessions'));
  const filteredRows=check(filtered,'Archived sessions');
  expect(within(filteredRows[0]).getByRole('button').textContent).toBe('Session 357');
  expect(filteredRows[0].getAttribute('aria-posinset')).toBe('1');
  expect(filteredRows[0].getAttribute('aria-setsize')).toBe('120');
});
it('preserves the existing nonvirtual contents at and below the threshold',()=>{
  render(page(sessions(80)));
  expect(screen.queryByRole('region')).toBeNull();
  expect(screen.queryByRole('listitem')).toBeNull();
  expect(screen.getAllByRole('button').length).toBe(80);
});
it('keeps active and archived groups independent and drops virtual metadata when a group becomes small',()=>{
  const active=sessions(95),archived=sessions(125).reverse();
  const groups=(a:SessionInfo[])=><>{page(a,'Active')}{page(archived,'Archive')}</>;
  const view=render(groups(active));
  check(active,'Active');
  check(archived,'Archive');
  const shortened=[active[90],active[8]];
  view.rerender(groups(shortened));
  expect(screen.queryByRole('region',{name:'Active'})).toBeNull();
  expect(screen.getAllByRole('button').slice(0,2).map(row=>row.textContent)).toEqual(shortened.map(row=>row.name));
  check(archived,'Archive');
  expect(screen.getAllByRole('list').length).toBe(1);
});
