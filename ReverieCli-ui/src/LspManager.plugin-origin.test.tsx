// @vitest-environment jsdom
import {cleanup, render, screen, waitFor, within} from '@testing-library/react';
import {afterEach, expect, it} from 'vitest';
import {LspManager} from './LspManager';

const root='synthetic/project';
const empty='未配置本地语言服务。';
const originA='plugin/'+'a'.repeat(64),originB='plugin/'+'b'.repeat(64);
function plugin(origin:string,name:string,status:string,error:string|null=null){
  return {id:origin+':'+name,name,origin,status,trusted:true,enabled:true,error};
}
async function show(servers:unknown[],reviews:unknown[]=[]){
  const reads:string[]=[];
  window.reverie={
    request:async(action:string)=>{
      reads.push(action);
      if(action!=='getLspStatus')throw new Error('Only synthetic status reads are permitted');
      return {type:'lsp.status',project_root:root,servers:reviews,runtime:{project_root:root,servers}};
    },
    onEvent:()=>()=>{},
  } as unknown as typeof window.reverie;
  render(<LspManager projectRoot={root}/>);
  await waitFor(()=>expect(screen.queryByRole('status')).toBeNull());
  expect(reads).toEqual(['getLspStatus']);
}
afterEach(cleanup);

it('shows native plugin-only runtime receipts and preserves each service’s own status and error',async()=>{
  await show([plugin(originA,'rust','failed','Synthetic disconnect'),plugin(originB,'json','ready')]);
  const rust=within(screen.getByRole('article',{name:'rust'}));
  const json=within(screen.getByRole('article',{name:'json'}));
  expect(rust.getByText('运行状态 · 启动或连接失败')).toBeTruthy();
  expect(rust.getByRole('alert').textContent).toBe('Synthetic disconnect');
  expect(json.getByText('运行状态 · 已就绪')).toBeTruthy();
  expect(json.queryByRole('alert')).toBeNull();
  expect(rust.queryByRole('button')).toBeNull();
  expect(json.queryByRole('button')).toBeNull();
  expect(screen.queryByText(empty)).toBeNull();
});

it('does not report a configured plugin as an empty project, including the older bare-origin shape',async()=>{
  await show([plugin('plugin','legacy','configured')]);
  expect(within(screen.getByRole('article',{name:'legacy'})).getByText('运行状态 · 等待首次查询')).toBeTruthy();
  expect(screen.queryByText(empty)).toBeNull();
});

it('does not mistake unrelated, missing, or empty-owner origins for plugin services',async()=>{
  await show([plugin('plugins/not-native','other','ready'),plugin('plugin/','ownerless','ready'),
    plugin('plugin/ ','blank','ready'),plugin('plugin/a/b','nested','ready'),plugin('builtin','builtin-only','configured'),
    {id:'opaque',name:'unknown',status:'failed'},{id:'number',name:'number',origin:3,status:'ready'}]);
  expect(screen.queryByRole('article')).toBeNull();
});

it('keeps duplicate service names separate and a built-in review outside the plugin group',async()=>{
  const builtin='builtin:typescript';
  await show([plugin(originA,'typescript','failed','Error in first plugin'),plugin(originB,'typescript','closed'),
    {id:builtin,origin:'builtin',name:'typescript',status:'disabled'}],[
    {server_id:builtin,project_root:root,command:'synthetic',args:[],env_keys:[],argument_files:[],cwd:root,
      configuration_sha256:'fixture',identity_sha256:'fixture',authorization_revision:0,trusted:false,enabled:false,status:'untrusted'}
  ]);
  const [first,second]=screen.getAllByRole('article',{name:'typescript'});
  expect(within(first).getByRole('alert').textContent).toBe('Error in first plugin');
  expect(within(second).getByText('运行状态 · 已关闭')).toBeTruthy();
  expect(within(second).queryByRole('alert')).toBeNull();
  const builtinRow=within(screen.getByRole('article',{name:builtin}));
  expect(builtinRow.getByText('运行状态 · 已停用')).toBeTruthy();
  expect(builtinRow.getByRole('button',{name:'审阅并信任'})).toBeTruthy();
  expect(screen.queryByText(originA)).toBeNull();
  expect(screen.queryByText(originB)).toBeNull();
});

it('still shows the empty notice for a successful read with no manual or plugin servers',async()=>{
  await show([]);
  expect(screen.getByText(empty)).toBeTruthy();
  expect(screen.queryByRole('article')).toBeNull();
});
