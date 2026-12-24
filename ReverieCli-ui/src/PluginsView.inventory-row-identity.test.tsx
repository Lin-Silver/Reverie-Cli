// @vitest-environment jsdom
import {cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {I18nProvider} from './i18n';
import {PluginsView} from './PluginsView';
import {pluginInventoryRowIdentities} from './plugin-inventory-row-identity';
import {usePlugins} from './plugin-state';
import type {PluginRecord, PluginsState} from './types';

afterEach(cleanup);
const idA='a'.repeat(63)+'1',idB='a'.repeat(63)+'2',idC='c'.repeat(64);
function item(id:string,name:string):PluginRecord {
  return {id,name,family:'extension',version:'1',status:'disabled',status_label:'disabled',
    enabled:false,trusted:false,protocol_status:'compatible',protocol_label:'compatible',
    command_count:0,tool_count:0,skill_count:0,install_dir:'fixture/package',entry_path:'',candidates:[]};
}
const publish=()=>{};

it('identifies same-name rows before selection, even when filtering to just one result',async()=>{
  const rows=[item(idA,'Atlas Reader'),item(idB,'Atlas Reader'),item(idC,'Other fixture')];
  const state:PluginsState={revision:1,summary:{},records:rows};
  const request=vi.fn(async(action:string,payload?:Record<string,unknown>)=>{
    if(action==='listPlugins')return {type:'plugins',plugins:state};
    if(action==='inspectPlugin')return {type:'plugin.inspect',record:rows.find(row=>row.id===payload?.pluginId),active:null,revision:1};
    throw new Error('Unexpected non-read-only fixture action');
  });
  window.reverie={request} as unknown as typeof window.reverie;
  function View(){return <PluginsView controller={usePlugins(true,'fixture/project',publish)}/>;}
  render(<I18nProvider language="en-US"><View/></I18nProvider>);
  const list=(await screen.findByRole('button',{name:new RegExp(idA)})).closest('section')!;
  const names=within(list);
  expect(names.getByRole('button',{name:new RegExp('Atlas Reader.*'+idA)})).toBeTruthy();
  expect(names.getByRole('button',{name:new RegExp('Atlas Reader.*'+idB)})).toBeTruthy();
  expect(names.getByRole('button',{name:/Other fixture/}).textContent).not.toContain(idC);
  fireEvent.change(names.getByRole('textbox'),{target:{value:idB}});
  expect(names.queryByRole('button',{name:new RegExp(idA)})).toBeNull();
  const only=names.getByRole('button',{name:new RegExp(idB)});
  fireEvent.click(only);
  await waitFor(()=>expect(request).toHaveBeenCalledWith('inspectPlugin',{pluginId:idB,projectRoot:'fixture/project'}));
  expect(only.getAttribute('aria-pressed')).toBe('true');
  expect(request.mock.calls.every(([action])=>action==='listPlugins'||action==='inspectPlugin')).toBe(true);
});

it('uses a list position rather than echoing an unsupported legacy identifier into ambiguous rows',()=>{
  const first=item(idA,'  Café'),legacy=item('C:/fixture/private','Cafe\u0301'),blank=item('fixture:test','   ');
  const labels=pluginInventoryRowIdentities([first,legacy,blank]);
  expect(labels.get(first)).toBe(idA);
  expect(labels.get(legacy)).toBe(2);
  expect(labels.get(blank)).toBe(3);
});
