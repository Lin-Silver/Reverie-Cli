// @vitest-environment jsdom
import {cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {AttachmentCards, InputContext, type InputControls} from './ComposerExtras';
import type {ComposerAttachment} from '../electron/attachments';

afterEach(cleanup);
const original='original-digest', current='new-report-digest';
const item:ComposerAttachment={id:'fixture-photo',name:'fixture.png',relativePath:'fixture.png',
  status:'ready',kind:'reference',size:16,version:original,thumbnail:'data:image/png;base64,AA=='};
const controls:InputControls={projectRoot:'C:/fixture',sessionId:'fixture-session',behavior:'queue',
  setBehavior:vi.fn(),streaming:true,streamReady:true,streamSettingBusy:false,streamRequired:false,
  toggleStreaming:vi.fn(),paste:vi.fn(),moveAttachment:vi.fn(),retryAttachment:vi.fn(),closeMentions:vi.fn(),
  error:'',status:'',queue:[],queuePaused:false,editQueue:vi.fn(),moveQueue:vi.fn(),deleteQueue:vi.fn(),
  resumeQueue:vi.fn(),forceStop:vi.fn(),vision:true,running:false,approval:false,sessionStates:{},steer:vi.fn()};
function mount(response:unknown,attachment:ComposerAttachment=item){
  const workbench=vi.fn(async(operation:string,payload:unknown)=>{
    if(operation!=='preview')throw Error('Unexpected non-preview fixture action');
    return response;
  });
  Object.defineProperty(window,'reverie',{configurable:true,value:{workbench}});
  render(<InputContext.Provider value={controls}><AttachmentCards items={[attachment]} remove={vi.fn()}/></InputContext.Provider>);
  fireEvent.click(screen.getByRole('button',{name:/^fixture.png/}));
  return {workbench,dialog:within(screen.getByRole('dialog'))};
}
function expectExistingRead(workbench:ReturnType<typeof vi.fn>){
  expect(workbench.mock.calls).toEqual([['preview',{projectRoot:controls.projectRoot,file:item.relativePath}]]);
}
it.each([
  {kind:'text',version:current},
  {kind:'unsupported',version:current,url:'data:image/png;base64,AA=='},
  {kind:'image',version:current},
  {kind:'image',version:current,url:''},
  {kind:'image',version:current,url:'data:image/png;base64,'},
  {kind:'image',version:current,url:'data:application/pdf;base64,AA=='},
  {kind:'image',version:current,url:'data:image/svg+xml;base64,AA=='},
  {kind:'image',url:'data:image/png;base64,AA=='},
  {kind:'image',version:' ',url:'data:image/png;base64,AA=='},
])('does not relabel an old thumbnail as a returned original (%s)',async(response)=>{
  const {workbench,dialog}=mount(response);
  expect((await dialog.findByRole('alert')).textContent).toContain('图片无法显示');
  expect(dialog.queryByRole('img')).toBeNull();
  expect(dialog.queryByText('SHA256 '+current)).toBeNull();
  expectExistingRead(workbench);
});
it('keeps the existing ordinary valid reference preview, with the returned image and version',async()=>{
  const url='data:image/webp;base64,AAE=';
  const {workbench,dialog}=mount({kind:'image',version:current,url});
  await waitFor(()=>expect(dialog.getByRole('img').getAttribute('src')).toBe(url));
  expect(dialog.getByText('SHA256 '+current)).toBeTruthy();
  expect(dialog.queryByRole('alert')).toBeNull();
  expectExistingRead(workbench);
});
it('does not show the fallback thumbnail as a successfully returned copy even with matching reported version',async()=>{
  const {workbench,dialog}=mount({kind:'image',version:original},{...item,kind:'copy'});
  expect((await dialog.findByRole('alert')).textContent).toContain('图片无法显示');
  expect(dialog.queryByRole('img')).toBeNull();
  expectExistingRead(workbench);
});
it('preserves the existing copy mismatch rejection',async()=>{
  const url='data:image/png;base64,AAE=';
  const {workbench,dialog}=mount({kind:'image',version:current,url},{...item,kind:'copy'});
  expect((await dialog.findByRole('alert')).textContent).toContain('请重新导入附件');
  expect(dialog.queryByRole('img')).toBeNull();
  expectExistingRead(workbench);
});

it('keeps an existing matching copy preview without additional reads',async()=>{
  const url='data:image/png;base64,AAE=';
  const {workbench,dialog}=mount({kind:'image',version:original,url},{...item,kind:'copy'});
  await waitFor(()=>expect(dialog.getByRole('img').getAttribute('src')).toBe(url));
  expect(dialog.getByText('SHA256 '+original)).toBeTruthy();
  expect(dialog.queryByRole('alert')).toBeNull();
  expectExistingRead(workbench);
});