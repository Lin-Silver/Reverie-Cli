// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {ProjectMemory} from './ProjectMemory';
import fixture from './fixtures/native-c08-memory-management.json';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
const projectRoot='C:/memory-client',item={...fixture.native.memory.snapshot.native_items[0],tags:['stable','原标签']},revision=fixture.native.memory.snapshot.native_revision;
const plan={diagnostic:{source_digest:'a'.repeat(64),ownership:'owned',issues:[]},can_import:true,would_import:1,would_preserve_history:1,destination_conflicts:[],automatic_import:false};
let currentRender: ReturnType<typeof render>|undefined;
function setup() {
  const request=vi.fn(async(action:string,payload?:Record<string,unknown>):Promise<Record<string,unknown>>=>{
    const base={operation_id:payload?.operationId,memory:{project_root:projectRoot,native_revision:revision+1}};
    if(action==='getMemoryManagement')return {...structuredClone(fixture.native),operation_id:payload?.operationId,memory:{...structuredClone(fixture.native.memory),project_root:projectRoot,snapshot:{...structuredClone(fixture.native.memory.snapshot),native_items:[structuredClone(item)]}}};
    if(action==='previewLegacyMemoryImport')return {type:'memory.import-plan',operation_id:payload?.operationId,memory:{project_root:projectRoot,native_available:true,write_allowed:true,plan:structuredClone(plan)}};
    if(action==='correctMemory')return {...base,type:'memory.mutation',memory:{...base.memory,changed:true,item:{...item,id:'corrected',content:payload?.content}}};
    if(action==='deleteMemory')return {...base,type:'memory.mutation',memory:{...base.memory,deleted:true,hard:payload?.hard??false}};
    if(action==='importLegacyMemory')return {...base,type:'memory.mutation',memory:{...base.memory,receipt:{source_digest:payload?.sourceDigest,imported:1,revision:revision+1,backup:{complete:true,sha256:'b'.repeat(64)}}}};
    if(action==='stopContextOperation')return {type:'context.control',state:'stopping',operation_id:payload?.operationId};
    throw Error('Unexpected action '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  currentRender=render(<ProjectMemory projectRoot={projectRoot}/>);return request;
}
async function read(){fireEvent.click(screen.getByRole('button',{name:'读取项目记忆'}));await screen.findByLabelText('原始记忆快照');}
async function edit(){await read();fireEvent.click(screen.getByRole('button',{name:'修正 '+item.id}));}
const calls=(request:ReturnType<typeof setup>,action:string)=>request.mock.calls.filter(r=>r[0]===action);


const body='  \ufeffsynthetic revised draft\r\n精确文本  ';
const rawTags='[ "alpha", "beta" ]';
function setText(){
 const field=screen.getByLabelText('替换正文') as HTMLTextAreaElement;
 field.setSelectionRange(0,field.value.length);
 fireEvent.paste(field,{clipboardData:{types:['text/plain'],getData:()=>body}});
 fireEvent.change(screen.getByLabelText('标签 JSON'),{target:{value:rawTags}});
}
async function confirmDraft(){
 fireEvent.click(screen.getByRole('button',{name:'审阅修正'}));
 fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button',{name:'确认修正'}));
}
const draft=()=>screen.getByRole('region',{name:'未确认保存的草稿'});
it('keeps exact replacement and tags as copy-only after uncertain reply; requires explicit fresh reads and never replays',async()=>{
 const request=setup(), original=request.getMockImplementation()!;
 Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:vi.fn(async(_text:string)=>{})}});
 request.mockImplementation((action,payload)=>{
  if(action==='correctMemory')return Promise.reject(Error('Synthetic reply lost'));
  if(action==='getMemoryManagement'&&calls(request,'getMemoryManagement').length>1){
   const fresh={...item,id:'new-native-version',status:'active',content:'Other already committed record',version:2};
   return original(action,payload).then(envelope=>({...envelope,memory:{...(envelope.memory as object),snapshot:{...fixture.native.memory.snapshot,native_revision:revision+1,native_items:[fresh]}}}));
  }
  return original(action,payload);
 });
 await edit();setText();await confirmDraft();
 expect((await screen.findByRole('alert')).textContent).toMatch(/Synthetic reply lost/);
 expect(draft().textContent).toContain('synthetic revised draft');
 expect(draft().textContent).toContain(rawTags);
 expect(screen.queryByRole('button',{name:'修正 '+item.id})).toBeNull();
 expect(calls(request,'correctMemory')).toHaveLength(1);
 fireEvent.click(within(draft()).getByRole('button',{name:'复制 · 替换正文'}));
 fireEvent.click(within(draft()).getByRole('button',{name:'复制 · 标签 JSON'}));
 expect(vi.mocked(navigator.clipboard.writeText).mock.calls).toEqual([[body],[rawTags]]);
 expect(await within(draft()).findByText('已复制')).toBeTruthy();
 expect(screen.getByRole('alert').textContent).toBe('Synthetic reply lost');
 vi.mocked(navigator.clipboard.writeText).mockRejectedValueOnce(Error('Synthetic clipboard rejection'));
 fireEvent.click(within(draft()).getByRole('button',{name:'复制 · 替换正文'}));
 expect(await within(draft()).findByText('无法复制草稿，请选择文本后手动复制。')).toBeTruthy();
 expect(screen.getByRole('alert').textContent).toBe('Synthetic reply lost');
 const replacement=within(draft()).getByRole('region',{name:'替换正文'});
 const tags=within(draft()).getByRole('region',{name:'标签 JSON'});
 expect(replacement.tabIndex).toBe(0);expect(tags.tabIndex).toBe(0);
 expect(document.activeElement).not.toBe(replacement);
 expect(document.getElementById(replacement.getAttribute('aria-describedby')!)?.textContent).toBe('按 Tab 聚焦正文或标签，再按 Ctrl（Mac 上为 ⌘）+A 选中。');
 expect(tags.getAttribute('aria-describedby')).toBe(replacement.getAttribute('aria-describedby'));
 replacement.focus();
 const selection=window.getSelection()!;selection.removeAllRanges();
 fireEvent.keyDown(replacement,{key:'a',ctrlKey:true,isComposing:true});
 expect(selection.toString()).toBe('');
 fireEvent.keyDown(replacement,{key:'a',ctrlKey:true});
 expect(window.getSelection()?.toString()).toBe(body);
 tags.focus();fireEvent.keyDown(tags,{key:'a',metaKey:true});
 expect(window.getSelection()?.toString()).toBe(rawTags);
 expect(vi.mocked(navigator.clipboard.writeText)).toHaveBeenCalledTimes(3);
 await read();expect(await screen.findByRole('button',{name:'修正 new-native-version'})).toBeTruthy();
 expect(draft().textContent).toContain('synthetic revised draft');
 expect(within(draft()).getByText('仅可复制，不会自动提交。')).toBeTruthy();
 expect(screen.queryByLabelText('替换正文',{selector:'textarea'})).toBeNull();
 expect(screen.queryByRole('dialog')).toBeNull();expect(calls(request,'correctMemory')).toHaveLength(1);
 fireEvent.click(within(draft()).getByRole('button',{name:'关闭'}));
 expect(screen.queryByRole('region',{name:'未确认保存的草稿'})).toBeNull();
});
it('does not expose a retry draft after a known successful correction',async()=>{
 const request=setup();await edit();setText();await confirmDraft();
 expect(await screen.findByText('记忆修正已提交。')).toBeTruthy();
 expect(screen.queryByRole('region',{name:'未确认保存的草稿'})).toBeNull();
 expect(calls(request,'correctMemory')).toHaveLength(1);
});


it('drops an uncertain correction draft when switching the project scope',async()=>{
 const request=setup(), original=request.getMockImplementation()!;
 request.mockImplementation((action,payload)=>action==='correctMemory'?Promise.reject(Error('Synthetic reply lost')):original(action,payload));
 await edit();setText();await confirmDraft();await screen.findByRole('alert');
 expect(draft().textContent).toContain('synthetic revised draft');
 currentRender?.rerender(<ProjectMemory projectRoot="C:/other-synthetic-project"/>);
 expect(screen.queryByRole('region',{name:'未确认保存的草稿'})).toBeNull();
 expect(document.body.textContent).not.toContain('synthetic revised draft');
 expect(calls(request,'correctMemory')).toHaveLength(1);
});
