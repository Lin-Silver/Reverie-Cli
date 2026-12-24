// @vitest-environment jsdom
import {cleanup, render, screen, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {I18nProvider} from './i18n';
import {LspManager} from './LspManager';

afterEach(cleanup);
const root='fixture/project',canonical='C:/fixture/project',id='manual:fixture';
const base={
  project_root:canonical,server_id:id,configuration_sha256:'c'.repeat(64),executable:'fixture-never-start.exe',
  executable_sha256:'e'.repeat(64),argument_files:[],identity_sha256:'a'.repeat(64),authorization_revision:1,
  trusted:true,enabled:true,status:'approved',command:'fixture-never-start.exe',args:[],cwd:canonical,env_keys:[]
};
async function setup(runtime:Record<string,unknown>[],manual:Record<string,unknown>={}){
  const status={type:'lsp.status',project_root:canonical,servers:[{...base,...manual}],runtime:{project_root:canonical,servers:runtime}};
  const request=vi.fn(async(action:string)=>{
    if(action==='getLspStatus')return status;
    throw Error('Unexpected non-read-only fixture action '+action);
  });
  window.reverie={request,onEvent:()=>()=>{}} as unknown as typeof window.reverie;
  render(<I18nProvider language="en-US"><LspManager projectRoot={root}/></I18nProvider>);
  const row=within(await screen.findByRole('article',{name:id}));
  return {row,request};
}

it.each([
  [{id,status:'ready',trusted:false,enabled:true}, {},'Result unconfirmed'],
  [{id,status:'ready',trusted:true,enabled:false}, {},'Result unconfirmed'],
  [{id,status:'ready',enabled:'true'}, {},'Result unconfirmed'],
  [{id,status:'ready'}, {trusted:false,enabled:false,status:'untrusted'},'Result unconfirmed'],
  [{id,status:'ready'}, {trusted:true,enabled:true,status:'approval_invalidated'},'Result unconfirmed'],
  [{id,status:''}, {},'Result unconfirmed'],
  [{id,status:null}, {},'Result unconfirmed'],
  [{id,status:'future-runtime-status'}, {},'Unknown (future-runtime-status)'],
  [{id,status:'已就绪'}, {},'Unknown (已就绪)'],
] satisfies Array<[Record<string,unknown>,Record<string,unknown>,string]>)('reports runtime contradictions and unknown statuses as unconfirmed (%s)',async(runtime,manual,label)=>{
  const {row,request}=await setup([runtime],manual);
  expect(row.getByText('Runtime status · '+label)).toBeTruthy();
  expect(row.queryByText('Runtime status · Ready')).toBeNull();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getLspStatus']);
});

it('does not report a missing runtime row as a known state',async()=>{
  const {row,request}=await setup([]);
  expect(row.getByText('Runtime status · Result unconfirmed')).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getLspStatus']);
});

it('preserves a legitimate ready state from an old response without optional runtime flags',async()=>{
  const {row,request}=await setup([{id,status:'ready'}]);
  expect(row.getByText('Runtime status · Ready')).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getLspStatus']);
});

it('keeps independent plugin runtime errors and distinguishes conflicted and confirmed plugin statuses',async()=>{
  const {row,request}=await setup([{id,status:'ready',enabled:true,trusted:true},
    {id:'plugin:bad',name:'Plugin bad',origin:'plugin',status:'ready',enabled:false,trusted:true,error:'Synthetic independent error'},
    {id:'plugin:good',name:'Plugin good',origin:'plugin',status:'ready',enabled:true,trusted:true}]);
  expect(row.getByText('Runtime status · Ready')).toBeTruthy();
  const bad=within(screen.getByRole('article',{name:'Plugin bad'}));
  expect(bad.getByText('Runtime status · Result unconfirmed')).toBeTruthy();
  expect(bad.getByRole('alert').textContent).toBe('Synthetic independent error');
  expect(within(screen.getByRole('article',{name:'Plugin good'})).getByText('Runtime status · Ready')).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getLspStatus']);
});
