// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {PluginsView} from './PluginsView';
import {usePlugins} from './plugin-state';

afterEach(cleanup);
const publish=()=>{};
const record=(id:string)=>({id,name:'Fixture '+id,family:'ordinary',status:'disabled',version:'1',enabled:false,trusted:false,install_dir:'fixture',candidates:[]});
const reply=(revision=1)=>({type:'plugins',plugins:{records:['A','B'].map(record),revision,summary:{}}});
const details=(id:string)=>({type:'plugin.inspect',record:record(id),active:null});
function deferred(){
 let resolve!:(value:unknown)=>void,reject!:(reason:Error)=>void;
 const promise=new Promise<unknown>((ok,fail)=>{resolve=ok;reject=fail;});
 return {promise,resolve,reject};
}
function Panel({root='fixture-project'}:{root?:string}) {
 const controller=usePlugins(true,root,publish);
 return <I18nProvider language="en-US">
   <button onClick={()=>void controller.reload()}>Read inventory again</button>
   <PluginsView controller={controller}/>
 </I18nProvider>;
}

it.each(['pending','success'] as const)('does not attribute a prior inspection failure to the newly selected plugin: %s',async phase=>{
 const next=deferred();
 const request=vi.fn(async(action:string,payload:{pluginId:string})=>{
   if(action==='listPlugins')return reply();
   if(action==='inspectPlugin'){
     if(payload.pluginId==='A')throw new Error('Only fixture A inspection failed');
     return next.promise;
   }
   throw new Error('Unexpected non-inventory action');
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const {container}=render(<Panel/>);
 const prior=await screen.findByRole('alert');
 expect(prior.textContent).toBe('Plugin details could not be loaded.');
 expect(container.querySelector('.plugin-inspection-error pre')?.textContent).toBe('Only fixture A inspection failed');
 expect(container.querySelector('.plugin-inspection-error details')?.hasAttribute('open')).toBe(false);
 expect(prior.closest('.plugin-detail')?.getAttribute('data-plugin-id')).toBe('A');
 fireEvent.click(screen.getByRole('button',{name:/Fixture B/}));
 expect(screen.getByRole('heading',{name:'Fixture B'})).toBeTruthy();
 if(phase==='success')await act(async()=>next.resolve(details('B')));
 expect(screen.queryByText(/Only fixture A/)).toBeNull();
 expect(screen.queryByRole('alert')).toBeNull();
 expect(container.querySelector('.plugin-operation-error')).toBeNull();
 expect(request.mock.calls).toEqual([
   ['listPlugins',{projectRoot:'fixture-project'}],
   ['inspectPlugin',{pluginId:'A',projectRoot:'fixture-project'}],
   ['inspectPlugin',{pluginId:'B',projectRoot:'fixture-project'}],
 ]);
 if(phase==='pending')await act(async()=>next.resolve(details('B')));
});

it('keeps a retained inventory error independent of the selected detail failure',async()=>{
 let reads=0;
 const request=vi.fn(async(action:string,payload:{pluginId:string})=>{
   if(action==='listPlugins'){if(++reads===1)return reply();throw new Error('Fixture inventory temporarily unavailable');}
   if(action==='inspectPlugin'){
     if(payload.pluginId==='B')throw new Error('Fixture B details unavailable');
     return details('A');
   }
   throw new Error('Unexpected non-inventory action');
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const {container}=render(<Panel/>);
 await screen.findByRole('heading',{name:'Fixture A'});
 await act(async()=>{fireEvent.click(screen.getByRole('button',{name:'Read inventory again'}));});
 fireEvent.click(screen.getByRole('button',{name:/Fixture B/}));
 const detail=container.querySelector<HTMLElement>('.plugin-detail')!;
 const alert=await within(detail).findByRole('alert');
 expect(alert.textContent).toBe('Plugin details could not be loaded.');
 expect(detail.querySelector('.plugin-inspection-error pre')?.textContent).toBe('Fixture B details unavailable');
 expect(container.querySelector('.plugin-operation-error pre')?.textContent).toBe('Fixture inventory temporarily unavailable');
 expect(screen.getByText(/Showing the last confirmed plugin list/)).toBeTruthy();
});

it('ignores a delayed rejection from a selection replaced by a current detail error',async()=>{
 const previous=deferred();
 const request=vi.fn(async(action:string,payload:{pluginId:string})=>{
   if(action==='listPlugins')return reply();
   if(action==='inspectPlugin'){
     if(payload.pluginId==='A')return previous.promise;
     throw new Error('Current fixture B error');
   }
   throw new Error('Unexpected non-inventory action');
 });
 window.reverie={request} as unknown as typeof window.reverie;
 const {container}=render(<Panel/>);
 fireEvent.click(await screen.findByRole('button',{name:/Fixture B/}));
 expect((await screen.findByRole('alert')).textContent).toBe('Plugin details could not be loaded.');
 await act(async()=>previous.reject(Error('Superseded fixture A error')));
 expect(screen.queryByText(/Superseded fixture A error/)).toBeNull();
 expect(container.querySelector('.plugin-inspection-error pre')?.textContent).toBe('Current fixture B error');
});