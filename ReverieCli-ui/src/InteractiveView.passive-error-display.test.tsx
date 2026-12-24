// @vitest-environment jsdom
import {cleanup,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {InteractiveView} from './InteractiveView';
import {I18nProvider,type UiLanguage} from './i18n';
import type {ViewSegment} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();localStorage.clear();});
const base:ViewSegment={sessionId:'synthetic-diagnostic',viewId:'synthetic-view',revision:1,status:'ready',title:'Synthetic view',summary:'Already returned summary.'};
const labels={
 'zh-CN':{load:'视图加载失败，未收到错误详情，请重试。',kernel:'视图生成失败。',missing:'无法加载视图：缺少视图引用。',retry:'重试加载视图'},
 'en-US':{load:'The view could not be loaded. No error details were returned. Try again.',kernel:'The view could not be generated.',missing:'The view cannot be loaded: no view reference is available.',retry:'Retry loading the view'}
} as const;
function show(language:UiLanguage,segment:ViewSegment,request=vi.fn()) {
 window.reverie={request} as unknown as typeof window.reverie;
 vi.stubGlobal('IntersectionObserver',undefined);
 const view=render(<I18nProvider language={language}><InteractiveView segment={segment}/></I18nProvider>);
 return {view,request};
}
for(const language of ['zh-CN','en-US'] as const) {
 it.each(['',' \t\n',' '.repeat(190)])(language+' newer-schema card does not promise an absent summary: %j',summary=>{
  const {view,request}=show(language,{...base,schemaVersion:2,summary});
  const label=language==='zh-CN'?'此视图由更新版本的 Reverie 生成，未提供摘要。':'This view was created by a newer version of Reverie. No summary was provided.';
  expect(screen.getByText(label,{exact:true})).toBeTruthy();
  expect(view.container.querySelector('.interactive-view-summary')).toBeNull();
  expect(request).not.toHaveBeenCalled();
 });
 it(language+' keeps the original readable newer-schema summary and its fallback notice',()=>{
  const summary='  Synthetic summary.  ',{view,request}=show(language,{...base,schemaVersion:2,summary});
  expect(view.container.querySelector('.interactive-view-summary p')?.textContent).toBe(summary);
  const label=language==='zh-CN'?'此视图由更新版本的 Reverie 生成，暂以摘要显示。':'This view was created by a newer version of Reverie; showing its summary for now.';
  expect(screen.getByText(label,{exact:true})).toBeTruthy();
  expect(request).not.toHaveBeenCalled();
 });
 it(language+' keeps a blank kernel error visible with a localized fallback, and never reads the host',()=>{
  const {view,request}=show(language,{...base,status:'error',error:'   \t',viewId:''});
  expect(screen.getByRole('alert').textContent).toBe(labels[language].kernel);
  expect(screen.getByText(base.summary)).toBeTruthy();
  expect(view.container.querySelector('iframe')).toBeNull();
  expect(request).not.toHaveBeenCalled();
 });
 it(language+' keeps a blank load error readable and explicitly retryable',async()=>{
  const request=vi.fn(async(action:string)=>{
   if(action!=='getView')throw Error('Unexpected synthetic action');
   throw Error('   ');
  });
  const {view}=show(language,base,request);
  const alert=await screen.findByRole('alert');
  expect(alert.textContent).toBe(labels[language].load);
  expect(screen.getByRole('button',{name:labels[language].retry})).toBeTruthy();
  expect(screen.getByText(base.summary)).toBeTruthy();
  expect(request.mock.calls).toEqual([['getView',{sessionId:base.sessionId,viewId:base.viewId,revision:base.revision}]]);
  expect(view.container.querySelector('iframe')).toBeNull();
 });
 it(language+' labels a missing view reference instead of silently displaying a stuck empty card',()=>{
  const {view,request}=show(language,{...base,viewId:''});
  expect(screen.getByRole('status').textContent).toBe(labels[language].missing);
  expect(screen.getByText(base.summary)).toBeTruthy();
  expect(screen.queryByRole('button',{name:labels[language].retry})).toBeNull();
  expect(view.container.querySelector('iframe')).toBeNull();
  expect(request).not.toHaveBeenCalled();
 });
}
it.each([
 new Error('Synthetic specific reason.'),
 'Synthetic specific reason.',
 {message:'Synthetic specific reason.',code:'fixture'},
])('shows the actual returned nonblank message without extra requests: %j',async error=>{
 const request=vi.fn(async(action:string)=>{
  if(action!=='getView')throw Error('Unexpected synthetic action');
  throw error;
 });
 const {view}=show('en-US',base,request);
 expect((await screen.findByRole('alert')).textContent).toBe('Synthetic specific reason.');
 expect(request).toHaveBeenCalledTimes(1);
 expect(view.container.querySelector('iframe')).toBeNull();
});
it('keeps a nonblank kernel detail and does not read a failed segment',()=>{
 const {request}=show('en-US',{...base,status:'error',error:'Synthetic kernel detail.'});
 expect(screen.getByRole('alert').textContent).toBe('Synthetic kernel detail.');
 expect(request).not.toHaveBeenCalled();
});

it('uses a readable fallback for structured rejection without a message rather than coercing it',async()=>{
 const request=vi.fn(async(action:string)=>{
  if(action!=='getView')throw Error('Unexpected synthetic action');
  throw {toString:0,code:'synthetic-error'};
 });
 const {view}=show('en-US',base,request);
 expect((await screen.findByRole('alert')).textContent).toBe(labels['en-US'].load);
 expect(request).toHaveBeenCalledTimes(1);
 expect(view.container.querySelector('iframe')).toBeNull();
});
it('does not evaluate an error message accessor when choosing a passive display fallback',async()=>{
 const message=vi.fn(()=>{throw Error('Unexpected accessor');});
 const error=Object.defineProperty({},'message',{get:message});
 const request=vi.fn().mockRejectedValue(error);
 show('en-US',base,request);
 expect((await screen.findByRole('alert')).textContent).toBe(labels['en-US'].load);
 expect(message).not.toHaveBeenCalled();
 expect(request).toHaveBeenCalledTimes(1);
});
it('keeps a numeric reported reason visible',async()=>{
 const request=vi.fn().mockRejectedValue(404);
 show('en-US',base,request);
 expect((await screen.findByRole('alert')).textContent).toBe('404');
 expect(request).toHaveBeenCalledTimes(1);
});
it('changes a missing-detail fallback language on an existing failed read without a further request',async()=>{
 const request=vi.fn().mockRejectedValue(new Error(''));
 const {view}=show('zh-CN',base,request);
 expect((await screen.findByRole('alert')).textContent).toBe(labels['zh-CN'].load);
 view.rerender(<I18nProvider language="en-US"><InteractiveView segment={base}/></I18nProvider>);
 expect(screen.getByRole('alert').textContent).toBe(labels['en-US'].load);
 expect(request).toHaveBeenCalledTimes(1);
});
