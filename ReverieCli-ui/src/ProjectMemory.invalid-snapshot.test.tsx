// @vitest-environment jsdom
import {Component,type ReactNode} from 'react';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
class CrashWitness extends Component<{children:ReactNode},{crashed:boolean}>{
 state={crashed:false};
 static getDerivedStateFromError(){return {crashed:true};}
 render(){return this.state.crashed?<div data-testid="crash-witness">Synthetic render failed</div>:this.props.children;}
}
const project='C:/fixture-snapshot';
const variants=[
 {language:'zh-CN',invalid:null,read:'读取项目记忆',raw:'原始记忆快照',error:'本次记忆快照格式不正确，请重新读取。',empty:'本次未返回原生记忆条目。'},
 {language:'en-US',invalid:undefined,read:'Read project memory',raw:'Raw memory snapshot',error:'The memory snapshot has an invalid format. Read it again.',empty:'No native memory records were returned.'},
 {language:'zh-CN',invalid:[],read:'读取项目记忆',raw:'原始记忆快照',error:'本次记忆快照格式不正确，请重新读取。',empty:'本次未返回原生记忆条目。'},
] as const;
it.each(variants)('reports a non-object snapshot, preserves the panel and supports explicit retry: %j',async fixture=>{
 let snapshot:unknown=fixture.invalid;
 const request=vi.fn(async(action:string,p:{projectRoot:string;operationId:string})=>{
  if(action!=='getMemoryManagement'||p.projectRoot!==project)throw Error('Unexpected synthetic request');
  return {type:'memory.management',operation_id:p.operationId,memory:{project_root:project,native_available:true,
   ...(snapshot===undefined?{}:{snapshot})}};
 });
 window.reverie={request} as unknown as Window['reverie'];
 render(<I18nProvider language={fixture.language}><CrashWitness><ProjectMemory projectRoot={project}/></CrashWitness></I18nProvider>,{onCaughtError:()=>{}});
 fireEvent.click(screen.getByRole('button',{name:fixture.read}));
 const reason=await screen.findByText(new RegExp('('+fixture.error.replace(/[.*+?^${}()|[\]\\]/g,'\\$&')+'|Synthetic render failed|memory list could not be confirmed|无法确认原生记忆列表)'));
 expect(reason).toBe(screen.queryByRole('alert'));
 expect(reason.textContent).toBe(fixture.error);
 expect(screen.queryByTestId('crash-witness')).toBeNull();
 expect(screen.queryByLabelText(fixture.raw)).toBeNull();
 expect(screen.queryByText(fixture.empty)).toBeNull();
 snapshot={native_items:[],native_revision:0};
 fireEvent.click(screen.getByRole('button',{name:fixture.read}));
 const raw=await screen.findByLabelText(fixture.raw);
 expect(JSON.parse(raw.textContent!)).toEqual(snapshot);
 expect(screen.queryByRole('alert')).toBeNull();
 expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement','getMemoryManagement']);
});
