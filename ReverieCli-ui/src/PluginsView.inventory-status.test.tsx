// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { I18nProvider } from './i18n';
import { PluginsView } from './PluginsView';
import { usePlugins } from './plugin-state';
import type { PluginRecord, PluginsState } from './types';

afterEach(cleanup);
const base:PluginRecord={id:'synthetic-plugin',name:'Read-only status fixture',family:'extension',
  version:'2', status:'ready',status_label:'已启用',enabled:true,trusted:true,
  protocol_status:'compatible',protocol_label:'compatible',command_count:0,tool_count:0,skill_count:0,
  install_dir:'fixture/package',entry_path:'',active_sha256:'a'.repeat(64),candidates:[]};
const publish=()=>{};
async function setup(patch:Partial<PluginRecord>){
  const record={...base,...patch};
  const state:PluginsState={revision:1,summary:{},records:[record]};
  const request=vi.fn(async(action:string)=>{
    if(action==='listPlugins')return {type:'plugins',plugins:state};
    if(action==='inspectPlugin')return {type:'plugin.inspect',record,active:null,revision:1};
    throw Error('Unexpected non-read-only fixture action '+action);
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function View(){return <PluginsView controller={usePlugins(true,'fixture/project',publish)}/>;}
  render(<I18nProvider language="en-US"><View/></I18nProvider>);
  const title=await screen.findByRole('heading',{name:base.name});
  await waitFor(()=>expect(request).toHaveBeenCalledTimes(2));
  return {request,record,row:within(screen.getByRole('button',{name:new RegExp(base.name)})),
    header:within(title.closest('header')!)};
}

it.each([
  [{enabled:false},'Result unconfirmed'],
  [{trusted:false},'Result unconfirmed'],
  [{trusted:undefined},'Result unconfirmed'],
  [{active_sha256:''},'Result unconfirmed'],
  [{status:'future-state'},'Unknown (future-state)'],
  [{status:''},'Result unconfirmed'],
] satisfies Array<[Partial<PluginRecord>,string]>)('does not render an unconfirmed or unknown native label as enabled (%s)',async(patch,label)=>{
  const {request,record,row,header}=await setup(patch);
  expect(row.getByText('2 · '+label)).toBeTruthy();
  expect(header.getByText('extension · '+label)).toBeTruthy();
  expect(row.queryByText('2 · Enabled')).toBeNull();
  expect((screen.getByRole('checkbox',{name:'Enable in this project'}) as HTMLInputElement).checked).toBe(record.enabled===true);
  expect((screen.getByRole('checkbox',{name:'Trust execution profile'}) as HTMLInputElement).checked).toBe(record.trusted===true);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listPlugins','inspectPlugin']);
});

it.each([
  [{},'Enabled'],
  [{active_sha256:undefined},'Enabled'],
  [{status:'disabled',enabled:false,trusted:false},'Disabled'],
] satisfies Array<[Partial<PluginRecord>,string]>)('preserves current and recognizable legacy status projection (%s)',async(patch,label)=>{
  const {row,header,request}=await setup(patch);
  expect(row.getByText('2 · '+label)).toBeTruthy();
  expect(header.getByText('extension · '+label)).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(['listPlugins','inspectPlugin']);
});
