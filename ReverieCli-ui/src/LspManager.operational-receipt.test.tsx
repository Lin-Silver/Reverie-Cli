// @vitest-environment jsdom
import {cleanup,render,screen,waitFor,within} from '@testing-library/react';
import {afterEach,expect,it} from 'vitest';
import {I18nProvider} from './i18n';
import {LspManager} from './LspManager';

afterEach(cleanup);
const id='manual:fixture',root='synthetic/project';
const review={project_root:root,server_id:id,identity_sha256:'fixture',configuration_sha256:'fixture',authorization_revision:0,
  trusted:true,enabled:true,status:'approved',command:'not-started',args:[],cwd:'',env_keys:[],executable:'not-started',executable_sha256:'fixture',argument_files:[]};
const unsure=['结果未确认','Result unconfirmed'] as const,waiting=['等待首次查询','Waiting for the first query'] as const,
  starting=['正在启动','Starting'] as const,ready=['已就绪','Ready'] as const;
type Case=[string,string,Record<string,unknown>,Record<string,unknown>,readonly [string,string]];
const cases:Case[]=[
  ['disabled runtime','starting',{enabled:false},{},unsure],['untrusted runtime','starting',{trusted:false},{},unsure],
  ['unconfirmed manual status','starting',{}, {status:'untrusted',trusted:false,enabled:false},unsure],
  ['waiting with disabled runtime','configured',{enabled:false},{},unsure],
  ['stated missing executable','ready',{executable:null},{},unsure],
  ['empty executable label','starting',{executable:' '},{},unsure],
  ['empty language mapping','starting',{extensionToLanguage:{}},{},unsure],
  ['wrong mapping shape','ready',{extensionToLanguage:[]},{},unsure],
  ['blank language ID','configured',{extensionToLanguage:{'.test':'  '}},{},unsure],
  ['nonstring language ID','ready',{extensionToLanguage:{'.test':3}},{},unsure],
  ['current coherent starting','starting',{enabled:true,trusted:true,executable:'not-started',extensionToLanguage:{'.test':'test'}},{},starting],
  ['legacy starting without extra fields','starting',{},{},starting],['legacy waiting without extra fields','configured',{},{},waiting],
  ['unknown runtime state','future-state',{enabled:false},{},['未知 (future-state)','Unknown (future-state)']],
  ['actual failure remains visible','failed',{enabled:false},{},['启动或连接失败','Startup or connection failed']],
  ['legacy ready without extra fields','ready',{},{},ready],
];
for(const language of ['zh-CN','en-US'] as const){
  for(const [name,status,fields,manual,labels] of cases)it(language+' displays '+name+' from the status receipt only',async()=>{
    const reads:string[]=[];
    window.reverie={request:async(action:string)=>{
      reads.push(action);
      if(action!=='getLspStatus')throw Error('Only a synthetic inventory read is allowed');
      return {type:'lsp.status',project_root:root,servers:[{...review,...manual}],runtime:{project_root:root,servers:[
        {id,name:'fixture',origin:'manual',status,...fields,error:'Synthetic independent diagnostic'}
      ]}};
    },onEvent:()=>()=>{}} as unknown as typeof window.reverie;
    render(<I18nProvider language={language}><LspManager projectRoot={root}/></I18nProvider>);
    await waitFor(()=>expect(screen.queryByRole('status')).toBeNull());
    const row=within(screen.getByRole('article',{name:id})),en=language==='en-US';
    expect(row.getByText((en?'Runtime status':'运行状态')+' · '+labels[en?1:0])).toBeTruthy();
    expect(row.getByRole('alert').textContent).toBe('Synthetic independent diagnostic');
    expect(reads).toEqual(['getLspStatus']);
  });
}
