// @vitest-environment jsdom
import {Component,type ReactNode} from 'react';
import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {I18nProvider,type UiLanguage} from './i18n';
import {ProjectMemory} from './ProjectMemory';

afterEach(cleanup);
class CrashWitness extends Component<{children:ReactNode},{crashed:boolean}> {
 state={crashed:false};
 static getDerivedStateFromError(){return {crashed:true};}
 render(){return this.state.crashed?<div data-testid="crash-witness">Synthetic render failed</div>:this.props.children;}
}
const root='C:/synthetic-memory-row-display';
const labels={'zh-CN':{read:'读取项目记忆',raw:'原始记忆快照',unknown:'未知'},'en-US':{read:'Read project memory',raw:'Raw memory snapshot',unknown:'Unknown'}} as const;
const variants=[
 {status:{toString:0},version:1,wantStatus:null,wantVersion:'1'},
 {status:'active',version:{toString:0},wantStatus:'active',wantVersion:null},
 {status:'active',version:0,wantStatus:'active',wantVersion:null},
 {status:'deleted',version:'2',wantStatus:'deleted',wantVersion:null},
 {status:'superseded',version:Number.MAX_SAFE_INTEGER+1,wantStatus:'superseded',wantVersion:null},
 {status:'unknown-future',version:4,wantStatus:null,wantVersion:'4'},
 {status:null,version:undefined,wantStatus:null,wantVersion:null},
 {status:'active',version:1,wantStatus:'active',wantVersion:'1'},
 {status:'deleted',version:2,wantStatus:'deleted',wantVersion:'2'},
 {status:'superseded',version:3,wantStatus:'superseded',wantVersion:'3'},
] as const;
for(const language of ['zh-CN','en-US'] as const satisfies readonly UiLanguage[]) {
 it.each(variants)(language+' keeps the raw row and displays only recognized lifecycle/positive safe version: %j',async fixture=>{
  const row={id:'synthetic-row',status:fixture.status,...(fixture.version===undefined?{}:{version:fixture.version})};
  const snapshot={native_items:[row],native_revision:8};
  const request=vi.fn(async(action:string,payload:{projectRoot:string;operationId:string})=>{
   if(action!=='getMemoryManagement'||payload.projectRoot!==root)throw Error('Only a synthetic read is permitted');
   return {type:'memory.management',operation_id:payload.operationId,memory:{project_root:root,native_available:true,snapshot}};
  });
  window.reverie={request} as unknown as typeof window.reverie;
  render(<I18nProvider language={language}><CrashWitness><ProjectMemory projectRoot={root}/></CrashWitness></I18nProvider>,{onCaughtError:()=>{}});
  fireEvent.click(screen.getByRole('button',{name:labels[language].read}));
  await screen.findByText(/synthetic-row ·|Synthetic render failed/,{selector:'article summary,[data-testid="crash-witness"]'});
  expect(screen.queryByTestId('crash-witness')).toBeNull();
  expect(screen.getByText('synthetic-row · '+(fixture.wantStatus??labels[language].unknown)+' · '+(fixture.wantVersion??labels[language].unknown),{selector:'article summary'})).toBeTruthy();
  expect(JSON.parse(screen.getByLabelText(labels[language].raw).textContent!)).toEqual(snapshot);
  expect(request.mock.calls.map(([action])=>action)).toEqual(['getMemoryManagement']);
 });
}
