// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {SkillReader} from './SkillReader';
import type {SkillRecord} from './types';

const skill:SkillRecord={key:'fixture',name:'fixture',description:'Synthetic',summary:'Synthetic',path:'C:/synthetic/SKILL.md',
  scope:'Plugin',root:'Fixture source',plugin_id:'fixture-plugin',allow_implicit_invocation:false,pinned:false,shadowed:false};
const owner={projectRoot:'C:/synthetic-project',sessionId:'fixture-session'};
const close=()=>{};
const view=(language:UiLanguage='en-US')=><I18nProvider language={language}><SkillReader skill={skill} owner={owner} close={close}/></I18nProvider>;
const page=(body:string,record:SkillRecord=skill)=>({type:'skill.lookup',data:{...record,operation:'inspect',body,body_offset:0,total_body_chars:Array.from(body).length,complete:true,next_body_offset:null,content_hash:'a'.repeat(64)}});
const invalid='Invalid skill-body response. Read it again.';
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it.each([
  ['tagged null data',{type:'skill.lookup',data:null}],
  ['missing renderer data',{type:'skill.lookup'}],
  ['null renderer envelope',null],
  ['undefined renderer envelope',undefined],
  ['non-record renderer data',{type:'skill.lookup',data:[]}],
  ['invalid body',{type:'skill.lookup',data:{...page('Unused').data,body:null}}],
] as const)('localizes malformed skill reply: %s',async(_label,response)=>{
  const request=vi.fn().mockResolvedValue(response);
  vi.stubGlobal('reverie',{request});
  render(view());
  expect((await screen.findByRole('alert')).textContent).toBe(invalid);
  expect(screen.getByRole('dialog').querySelector('pre')).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.getByRole('button',{name:'Read again'})).toHaveProperty('disabled',false);
});

it('keeps wrong source different from malformed data and still withholds the body',async()=>{
  const request=vi.fn().mockResolvedValue(page('Unconfirmed hidden body',{...skill,plugin_id:'another-fixture'}));
  vi.stubGlobal('reverie',{request});
  render(view());
  expect((await screen.findByRole('alert')).textContent).toBe('The skill source or content has changed. Read it again.');
  expect(screen.queryByText('Unconfirmed hidden body')).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
});

it('translates the malformed reply and recovers only on explicit retry against offset zero',async()=>{
  const request=vi.fn().mockResolvedValueOnce({type:'skill.lookup',data:null}).mockResolvedValueOnce(page('Verified text'));
  vi.stubGlobal('reverie',{request});
  const mounted=render(view());
  expect((await screen.findByRole('alert')).textContent).toBe(invalid);
  mounted.rerender(view('zh-CN'));
  expect(screen.getByRole('alert').textContent).toBe('技能正文返回格式无效。请重新读取。');
  expect(request).toHaveBeenCalledTimes(1);
  mounted.rerender(view());
  await act(async()=>{fireEvent.click(screen.getByRole('button',{name:'Read again'}));});
  expect(await screen.findByText('Verified text')).toBeTruthy();
  expect(screen.queryByRole('alert')).toBeNull();
  expect(request.mock.calls.map(([action,payload])=>[action,payload.body_offset])).toEqual([['lookupSkill',0],['lookupSkill',0]]);
});