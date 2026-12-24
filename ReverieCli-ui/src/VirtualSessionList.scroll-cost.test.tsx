// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it} from 'vitest';
import {VirtualSessionList} from './VirtualSessionList';
import type {SessionInfo} from './types';

afterEach(cleanup);
function inventory(n:number){
  const reads={value:0};
  const items=Array.from({length:n},(_,i)=>({get id(){reads.value++;return 'id-'+i;},name:'Session '+i} as SessionInfo));
  return {items,reads};
}
function page(items:SessionInfo[],activeId:string){
  return <VirtualSessionList items={items} regionLabel="Active sessions" activeId={activeId}
    renderItem={s=><button type="button">{s.name}</button>}/>;
}
const box=()=>screen.getByRole('region',{name:'Active sessions'});
const scroll=(index:number)=>fireEvent.scroll(box(),{target:{scrollTop:index*72}});

it('limits ID reads to the mounted window when only scrolling changes, not to all 10000 sessions',()=>{
  const {items,reads}=inventory(10000);
  // A selected session can be absent from the filtered group.
  render(page(items,'absent'));
  reads.value=0;
  scroll(5500);
  expect(screen.getByRole('button',{name:'Session 5500'})).toBeTruthy();
  expect(reads.value).toBeLessThan(100);
});
it('does not rebuild ordered IDs when only selection changes, and uses that new selection while scrolling',()=>{
  const {items,reads}=inventory(10000);
  const view=render(page(items,'absent'));reads.value=0;
  view.rerender(page(items,'id-2'));
  expect(reads.value).toBeLessThan(100);
  reads.value=0;scroll(3000);
  expect(screen.getByRole('button',{name:'Session 3000'})).toBeTruthy();
  expect(reads.value).toBeLessThan(100);
});
it('recomputes the logical identities and selected index for a replaced, reordered group',()=>{
  const {items,reads}=inventory(120);
  const view=render(page(items,'id-2'));
  const reordered=[...items].reverse();reads.value=0;
  view.rerender(page(reordered,'id-2'));
  expect(reads.value>=items.length).toBe(true);
  scroll(119);
  const rows=within(box()).getAllByRole('listitem');
  const last=rows[rows.length-1];
  expect(last.getAttribute('aria-posinset')).toBe('120');
  expect(within(last).getByRole('button').textContent).toBe('Session 0');
});
it('still reveals the newly selected ID and follows its new position when a parent reorders the entire array',()=>{
  const {items}=inventory(1000);
  const view=render(page(items,'absent'));
  view.rerender(page(items,'id-600'));
  expect(screen.getByRole('button',{name:'Session 600'})).toBeTruthy();
  expect(box().scrollTop>500*72).toBe(true);
  view.rerender(page([...items].reverse(),'id-600'));
  expect(screen.getByRole('button',{name:'Session 600'})).toBeTruthy();
  expect(box().scrollTop<=399*72).toBe(true);
  expect(box().scrollTop>390*72).toBe(true);
});
it('detects a changed ID when a new same-length array introduces the previously absent selection',()=>{
  const {items}=inventory(500);
  const view=render(page(items,'replacement'));
  expect(screen.queryByRole('button',{name:'Replacement'})).toBeNull();
  const next=items.slice();
  next[400]={id:'replacement',name:'Replacement'} as SessionInfo;
  view.rerender(page(next,'replacement'));
  expect(screen.getByRole('button',{name:'Replacement'})).toBeTruthy();
  expect(box().scrollTop>390*72).toBe(true);
});
