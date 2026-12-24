// @vitest-environment jsdom
import {act, cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {SkillReader} from './SkillReader';
import type {SkillRecord} from './types';

afterEach(cleanup);
const skill:SkillRecord={key:'fixture',name:'fixture',description:'Synthetic',summary:'Synthetic',
  path:'C:/synthetic/SKILL.md',scope:'Plugin',root:'Fixture root',plugin_id:'plugin-a',
  allow_implicit_invocation:false,pinned:false,shadowed:false};
const owner={projectRoot:'C:/synthetic-project',sessionId:'fixture-session'};
const close=()=>{};
const view=(selection:SkillRecord=skill)=><SkillReader skill={selection} owner={owner} close={close}/>;
function page(source:Partial<SkillRecord>, body:string, offset=0,total=Array.from(body).length,next:number|null=null){
  return {type:'skill.lookup',data:{...source,operation:'inspect',body,body_offset:offset,
    total_body_chars:total,complete:next===null,next_body_offset:next,content_hash:'a'.repeat(64)}};
}
function install(request:ReturnType<typeof vi.fn>){
  window.reverie={request} as unknown as typeof window.reverie;
}
const sourceError='技能来源或内容已变化。请重新读取。';

it.each([
  ['scope','Global'],
  ['root','Different root'],
  ['plugin_id','plugin-b'],
  ['key','different-key'],
  ['plugin_id',undefined],
] as const)('withholds body when %s is different or absent even when name/path/hash match',async(field,value)=>{
  const source={...skill,[field]:value};
  const request=vi.fn().mockResolvedValue(page(source,'Unconfirmed body'));install(request);
  render(view());
  expect((await screen.findByRole('alert')).textContent).toBe(sourceError);
  expect(screen.queryByText('Unconfirmed body')).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
  expect(request).toHaveBeenCalledWith('lookupSkill',expect.objectContaining({operation:'inspect',skill_name:skill.name,body_offset:0}));
});

it('clears a previously read chunk when the next reply has different public origin metadata',async()=>{
  const request=vi.fn().mockResolvedValueOnce(page(skill,'甲',0,2,1))
    .mockResolvedValueOnce(page({...skill,plugin_id:'plugin-b'},'乙',1,2));install(request);
  render(view());await screen.findByText('甲');
  fireEvent.click(screen.getByRole('button',{name:'继续读取'}));
  expect((await screen.findByRole('alert')).textContent).toBe(sourceError);
  expect(document.querySelector('.skill-reader pre')).toBeNull();
  expect(request).toHaveBeenCalledTimes(2);
});

it('does not relabel a stored body under a different selected origin or issue an automatic read',async()=>{
  const other={...skill,root:'Fixture root B',plugin_id:'plugin-b'};
  const request=vi.fn().mockResolvedValueOnce(page(skill,'Old body'))
    .mockResolvedValueOnce(page(other,'Explicit read of new source'));install(request);
  const mounted=render(view());await screen.findByText('Old body');
  mounted.rerender(view(other));
  expect(screen.queryByText('Old body')).toBeNull();
  expect(screen.getByRole('alert').textContent).toBe(sourceError);
  expect(request).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole('button',{name:'重新读取'}));
  expect(await screen.findByText('Explicit read of new source')).toBeTruthy();
  expect(request).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole('alert')).toBeNull();
});

it('does not publish a late read of an old origin under same name/path and a new selection',async()=>{
  const other={...skill,scope:'Global',plugin_id:'',root:'Global fixture'};
  let finish!:(value:unknown)=>void;
  const request=vi.fn(()=>new Promise(resolve=>{finish=resolve;}));install(request);
  const mounted=render(view());await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
  mounted.rerender(view(other));expect(request).toHaveBeenCalledTimes(1);
  await act(async()=>finish(page(skill,'Late previous origin')));
  expect(screen.getByRole('alert').textContent).toBe(sourceError);
  expect(screen.queryByText('Late previous origin')).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
});

it('accepts a complete current public inspect reply without changing the existing read action',async()=>{
  const request=vi.fn().mockResolvedValue(page({...skill,pinned:true,description:'Updated public description'},'Same origin'));install(request);
  render(view());expect(await screen.findByText('Same origin')).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['lookupSkill']);
});
