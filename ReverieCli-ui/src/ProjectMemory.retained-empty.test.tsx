// @vitest-environment jsdom
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
const root='C:/synthetic-memory-empty-links';
const labels={
  'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',empty:'本次未返回原生记忆条目。',retained:'本次未返回原生记忆条目。快照中的保留事件关联列表非空，但仅凭该列表不能确认历史内容。'},
  'en-US':{read:'Read project memory',raw:'Raw memory snapshot',empty:'No native memory records were returned.',retained:'No native memory records were returned. The retained event-link list in the snapshot is not empty; that alone does not confirm any historical content.'},
} as const;

async function read(language:UiLanguage,retained:unknown,items:unknown[]=[],available=true) {
  const l=labels[language],snapshot={native_revision:available?7:0,native_items:items,retained_event_links:retained};
  const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
    if(action!=='getMemoryManagement'||p.projectRoot!==root)throw Error('Only a synthetic read is permitted');
    return {type:'memory.management',operation_id:p.operationId,memory:{project_root:root,native_available:available,snapshot}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><ProjectMemory projectRoot={root}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:l.read}));
  const raw=await screen.findByLabelText(l.raw);
  expect(JSON.parse(raw.textContent!)).toEqual(JSON.parse(JSON.stringify(snapshot)));
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
  return l;
}
const retained=[{event_id:'synthetic-event',memory_id:'synthetic-memory',memory_type:'fact',scope:'project'}];

for(const language of ['en-US','zh-CN'] as const){
  it(language+' distinguishes an empty native inventory from its returned event-link field',async()=>{
    const l=await read(language,retained);
    expect(screen.getByText(l.retained).getAttribute('role')).toBe('status');
    expect(screen.queryByText(l.empty)).toBeNull();
    expect(screen.queryByRole('article')).toBeNull();
  });
  it(language+' does not manufacture retained links from an empty list',async()=>{
    const l=await read(language,[]);
    expect(screen.getByText(l.empty)).toBeTruthy();
    expect(screen.queryByText(l.retained)).toBeNull();
  });
}
it.each([undefined,null,{length:1}])('does not infer a returned list from %j',async invalid=>{
  const l=await read('en-US',invalid);
  expect(screen.getByText(l.empty)).toBeTruthy();
  expect(screen.queryByText(l.retained)).toBeNull();
});
it('does not show an empty native inventory summary beside an actual row',async()=>{
  const l=await read('en-US',retained,[{id:'row',scope:'project',version:1,status:'active'}]);
  expect(screen.getByRole('article')).toBeTruthy();
  expect(screen.queryByText(l.retained)).toBeNull();
  expect(screen.queryByText(l.empty)).toBeNull();
});
