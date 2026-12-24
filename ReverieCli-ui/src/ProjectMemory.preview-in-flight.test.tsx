// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);

it.each([
  {language:'zh-CN',start:'预览旧库导入',progress:'正在只读预览旧记忆库…',stop:'停止预览',stopping:'正在停止旧库预览，等待原请求结束…',plan:'旧库导入计划',review:'审阅导入'},
  {language:'en-US',start:'Preview legacy import',progress:'Previewing legacy memory (read-only)…',stop:'Stop preview',stopping:'Stopping the legacy preview; waiting for the original request…',plan:'Legacy import plan',review:'Review import'},
] as const)('identifies a pending and stopping preview as read-only ($language)',async label=>{
  const projectRoot='C:/synthetic-preview';
  let finish!:(response:unknown)=>void;
  const pending=new Promise<unknown>(resolve=>{finish=resolve;});
  const request=vi.fn((action:string,_payload:{projectRoot:string;operationId:string})=>{
    if(action==='previewLegacyMemoryImport')return pending;
    if(action==='stopContextOperation')return Promise.resolve({});
    throw Error('Unexpected request '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={label.language}><ProjectMemory projectRoot={projectRoot}/></I18nProvider>);
  fireEvent.click(screen.getByRole('button',{name:label.start}));
  expect(screen.getByRole('status').textContent).toBe(label.progress);
  const stop=screen.getByRole('button',{name:label.stop});
  await act(async()=>{fireEvent.click(stop);});
  expect((stop as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByRole('status').textContent).toBe(label.stopping);
  const first=request.mock.calls[0][1];
  expect(request.mock.calls).toEqual([
    ['previewLegacyMemoryImport',{projectRoot,operationId:first.operationId}],
    ['stopContextOperation',{projectRoot,operationId:first.operationId}]
  ]);
  const diagnostic={present:false,ownership:'absent',record_count:0,issues:[]};
  await act(async()=>finish({type:'memory.import-plan',operation_id:first.operationId,memory:{
    project_root:projectRoot,native_available:false,write_allowed:false,plan:{can_import:false,diagnostic}
  }}));
  expect(screen.getByLabelText(label.plan)).toBeTruthy();
  expect(screen.queryByRole('button',{name:label.stop})).toBeNull();
  expect(screen.queryByRole('button',{name:label.review})).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['previewLegacyMemoryImport','stopContextOperation']);
});
