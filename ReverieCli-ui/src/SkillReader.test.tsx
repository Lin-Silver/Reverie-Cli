// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {afterEach,describe,expect,it,vi} from 'vitest';
import {SkillReader} from './SkillReader';
import type {SkillRecord} from './types';

const skill:SkillRecord={key:'native-skill',name:'native-skill',description:'Fixture',summary:'Fixture',path:'C:/fixture/SKILL.md',scope:'Plugin',root:'C:/fixture',plugin_id:'native-plugin',allow_implicit_invocation:true,pinned:false,shadowed:false};
const owner={projectRoot:'C:/project',sessionId:'native-session'};
function page(body:string,offset=0,total=Array.from(body).length,next:number|null=null,hash='a'.repeat(64)) {
  return {type:'skill.lookup',data:{...skill,operation:'inspect',content_hash:hash,body,body_offset:offset,total_body_chars:total,complete:next===null,next_body_offset:next}};
}
function setup(implementation:()=>Promise<unknown>) {
  const request=vi.fn(implementation);window.reverie={request} as unknown as typeof window.reverie;
  const close=vi.fn();const view=render(<SkillReader skill={skill} owner={owner} close={close}/>);
  return {...view,request,close};
}
afterEach(()=>{cleanup();vi.restoreAllMocks();});

describe('SkillReader source-bound pages',()=>{
  it('renders native text literally and shows file identity without executing markup',async()=>{
    const body='\ufeff甲😀\r\n<script>window.compromised=true</script>0~';
    const {request}=setup(async()=>page(body));
    const dialog=await screen.findByRole('dialog',{name:'技能正文 · native-skill'});
    await waitFor(()=>expect(dialog.querySelector('pre')?.textContent).toBe(body));
    expect(dialog.querySelector('script')).toBeNull();expect(dialog.textContent).toContain(skill.path);
    expect(dialog.textContent).toContain('a'.repeat(64));expect(dialog.textContent).toContain(skill.plugin_id);
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('clears a partial body on native rejection and retries only from explicit read-again',async()=>{
    let count=0;const {request}=setup(async()=>{if(++count===1)return page('旧文',0,4,2);if(count===2)throw Error('Plugin lease retired.');return page('新正文');});
    await screen.findByText('旧文');
    fireEvent.click(screen.getByRole('button',{name:'继续读取'}));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent','Plugin lease retired.');
    expect(document.querySelector('.skill-reader pre')).toBeNull();expect(request).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('button',{name:'重新读取'}));await screen.findByText('新正文');
    expect(request).toHaveBeenLastCalledWith('lookupSkill',expect.objectContaining({body_offset:0}));
  });

  it('rejects a changed content hash between pages without joining two versions',async()=>{
    let count=0;const {request}=setup(async()=>++count===1?page('甲😀',0,4,2):page('乙丁',2,4,null,'b'.repeat(64)));
    await screen.findByText('甲😀');fireEvent.click(screen.getByRole('button',{name:'继续读取'}));
    expect((await screen.findByRole('alert')).textContent).toContain('技能来源或内容已变化');
    expect(document.querySelector('.skill-reader pre')).toBeNull();expect(request).toHaveBeenCalledTimes(2);
  });

  it('uses native Unicode scalar offsets and rejects a UTF-16 next offset',async()=>{
    const {request}=setup(async()=>page('甲😀',0,4,3));
    expect((await screen.findByRole('alert')).textContent).toContain('技能正文返回格式无效');
    expect(document.querySelector('.skill-reader pre')).toBeNull();expect(request).toHaveBeenCalledTimes(1);
  });

  it('does not publish a late page after the visible project changes',async()=>{
    let resolveOld!:(value:unknown)=>void;
    const request=vi.fn().mockImplementationOnce(()=>new Promise(resolve=>{resolveOld=resolve;})).mockResolvedValue(page('当前项目'));
    window.reverie={request} as unknown as typeof window.reverie;
    const close=vi.fn(),view=render(<SkillReader skill={skill} owner={owner} close={close}/>);
    await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
    view.rerender(<SkillReader skill={skill} owner={{...owner,projectRoot:'C:/next'}} close={close}/>);
    await screen.findByText('当前项目');await act(async()=>resolveOld(page('旧项目')));
    expect(document.querySelector('.skill-reader pre')?.textContent).toBe('当前项目');
    expect(request).toHaveBeenLastCalledWith('lookupSkill',expect.objectContaining({projectRoot:'C:/next'}));
  });

  it('allows Escape while a read is pending and never turns close into a mutation',async()=>{
    let resolve!:(value:unknown)=>void;const {request,close,unmount}=setup(()=>new Promise(done=>{resolve=done;}));
    const dialog=screen.getByRole('dialog');
    fireEvent.keyDown(dialog,{key:'Escape',isComposing:true});expect(close).not.toHaveBeenCalled();
    fireEvent.keyDown(dialog,{key:'Escape'});expect(close).toHaveBeenCalledTimes(1);
    unmount();await act(async()=>resolve(page('晚到正文')));
    expect(screen.queryByRole('dialog')).toBeNull();expect(request).toHaveBeenCalledTimes(1);
  });

  it('suppresses a duplicate next-page request until the original settles',async()=>{
    let resolve!:(value:unknown)=>void,count=0;
    const {request}=setup(async()=>++count===1?page('前',0,2,1):new Promise(done=>{resolve=done;}));
    await screen.findByText('前');const next=screen.getByRole('button',{name:'继续读取'});
    fireEvent.click(next);fireEvent.click(next);expect(request).toHaveBeenCalledTimes(2);
    expect((next as HTMLButtonElement).disabled).toBe(true);
    await act(async()=>resolve(page('后',1,2)));await screen.findByText('前后');
    expect(within(screen.getByRole('dialog')).queryByRole('button',{name:'继续读取'})).toBeNull();
  });


  it('returns a lost keyboard focus directly to read again after the next page fails',async()=>{
    const user=userEvent.setup();
    let fail!:(reason:Error)=>void,count=0;
    const {request}=setup(async()=>++count===1?page('Owned first page',0,20,16):count===2?new Promise((_resolve,reject)=>{fail=reject;}):page('Owned replacement'));
    await screen.findByText('Owned first page');
    const next=screen.getByRole('button',{name:'\u7ee7\u7eed\u8bfb\u53d6'});
    next.focus();
    await user.keyboard('{Enter}');
    expect(request).toHaveBeenCalledTimes(2);
    await act(async()=>{fail(Error('Synthetic read failed'));});
    expect(screen.getByRole('alert').textContent).toBe('Synthetic read failed');
    expect(screen.queryByRole('button',{name:'\u7ee7\u7eed\u8bfb\u53d6'})).toBeNull();
    const retry=screen.getByRole('button',{name:'\u91cd\u65b0\u8bfb\u53d6'});
    expect(document.activeElement).toBe(retry);

    await user.keyboard('{Enter}');
    expect(await screen.findByText('Owned replacement')).toBeTruthy();
    expect(request).toHaveBeenCalledTimes(3);
    for(const [index,offset] of [0,16,0].entries())expect(request).toHaveBeenNthCalledWith(index+1,'lookupSkill',expect.objectContaining({body_offset:offset}));
  });

  it.each([false,true])('preserves another focus target after rejection (outside reader: %s)',async(outside)=>{
    const user=userEvent.setup();
    let fail!:(reason:Error)=>void,count=0;
    const {request}=setup(async()=>++count===1?page('Owned first page',0,20,16):new Promise((_resolve,reject)=>{fail=reject;}));
    await screen.findByText('Owned first page');
    const next=screen.getByRole('button',{name:'\u7ee7\u7eed\u8bfb\u53d6'});
    const close=screen.getByRole('button',{name:'\u5173\u95ed'});
    next.focus();
    await user.keyboard('{Enter}');
    if(outside)render(<button type="button">Another owned control</button>);
    const target=outside?screen.getByRole('button',{name:'Another owned control'}):close;
    target.focus();
    await act(async()=>{fail(Error('Synthetic read failed'));});
    expect(screen.getByRole('alert').textContent).toBe('Synthetic read failed');
    expect(document.activeElement).toBe(target);
    expect(request).toHaveBeenCalledTimes(2);
  });
});
