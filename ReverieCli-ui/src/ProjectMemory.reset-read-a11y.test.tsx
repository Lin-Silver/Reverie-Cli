// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import {I18nProvider,type UiLanguage} from './i18n';

afterEach(cleanup);
const root='C:/synthetic-memory-a11y';
const id='fixture-before';
const labels={
  'zh-CN':{read:'读取项目记忆',remove:'删除 '+id,review:'审阅删除',confirm:'确认删除',receipt:'记忆操作回执',
    reset:'我已恢复或重置记忆库，重新读取',description:/只会重新读取，不会改动记忆/},
  'en-US':{read:'Read project memory',remove:'Delete '+id,review:'Review deletion',confirm:'Confirm removal',receipt:'Memory operation receipt',
    reset:'I restored or reset the memory store. Read again.',description:/re-reads the store and does not change it/},
} as const;
type Payload={projectRoot:string;operationId:string;confirmed?:boolean;hard?:boolean;expectedNativeRevision?:number;memoryId?:string};
async function ready(language:UiLanguage){
  const names=labels[language];let reads=0;
  let settle:((result:'malformed'|'valid'|'network error')=>void)|undefined;
  const memory=(payload:Payload,revision:number|string)=>({type:'memory.management',operation_id:payload.operationId,memory:{
    project_root:payload.projectRoot,native_available:true,snapshot:{native_revision:revision,legacy:{records:[]},
      native_items:[{id,status:'active',content:'Synthetic content only',version:1,scope:'project',type:'fact',tags:[]}],
    },
  }});
  const request=vi.fn(async(action:string,payload:Payload)=>{
    expect(payload.projectRoot).toBe(root);
    if(action==='getMemoryManagement'){
      reads++;
      if(reads===1)return memory(payload,3);
      if(reads===2)return memory(payload,2);
      return await new Promise((resolve,reject)=>{
        settle=result=>result==='network error'?reject(new Error('Synthetic read network error')):resolve(memory(payload,result==='valid'?2:'unknown'));
      });
    }
    expect(action).toBe('deleteMemory');
    expect(payload).toMatchObject({confirmed:true,hard:false,expectedNativeRevision:3,memoryId:id});
    return {type:'memory.mutation',operation_id:payload.operationId,memory:{project_root:root,native_revision:4,deleted:true,hard:false}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/><input aria-label="Unrelated input"/></I18nProvider>);
  const read=screen.getByRole<HTMLButtonElement>('button',{name:names.read});
  fireEvent.click(read);
  fireEvent.click(await screen.findByRole('button',{name:names.remove}));
  fireEvent.click(screen.getByRole('button',{name:names.review}));
  fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:names.confirm}));
  await screen.findByLabelText(names.receipt);
  fireEvent.click(read);
  const reset=await screen.findByRole<HTMLButtonElement>('button',{name:names.reset});
  const user=userEvent.setup();
  const start=async()=>{
    reset.focus();
    expect(document.activeElement).toBe(reset);
    await user.keyboard('{Enter}');
    await waitFor(()=>expect(settle).toBeDefined());
    expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','deleteMemory','getMemoryManagement','getMemoryManagement']);
  };
  return {names,read,reset,start,finish:async(result:'malformed'|'valid'|'network error')=>act(async()=>{settle!(result);})};
}

it.each(['zh-CN','en-US'] as const)('links the explicit read-only explanation to the reset acknowledgement control (%s)',async language=>{
  const {names,reset,start,finish}=await ready(language);
  expect(screen.getByRole('button',{name:names.reset,description:names.description})).toBe(reset);
  await start();
  await finish('valid');
});

it.each(['malformed','valid'] as const)('returns keyboard focus to the regular read button when %s confirmation removes the reset button',async result=>{
  const {names,read,reset,start,finish}=await ready('zh-CN');
  await start();
  expect(reset.disabled).toBe(true);
  await finish(result);
  expect(screen.queryByRole('button',{name:names.reset})).toBeNull();
  expect(document.activeElement).toBe(read);
});

it('offers direct keyboard retry after a rejected re-read if the busy control lost browser focus',async()=>{
  const {reset,start,finish}=await ready('zh-CN');
  await start();
  // Simulate a user agent dropping focus after disabling the original button.
  document.body.tabIndex=-1;document.body.focus();document.body.removeAttribute('tabindex');
  expect(document.activeElement).toBe(document.body);
  await finish('network error');
  expect(screen.getByRole('alert').textContent).toContain('Synthetic read network error');
  expect(reset.disabled).toBe(false);
  expect(document.activeElement).toBe(reset);
});

it('does not steal focus if the user moved elsewhere while the read was pending',async()=>{
  const {start,finish}=await ready('zh-CN');
  await start();
  const unrelated=screen.getByRole('textbox',{name:'Unrelated input'});
  unrelated.focus();
  await finish('malformed');
  expect(document.activeElement).toBe(unrelated);
});
