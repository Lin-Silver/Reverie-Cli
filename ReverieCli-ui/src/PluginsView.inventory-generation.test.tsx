// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {I18nProvider} from './i18n';
import {PluginsView} from './PluginsView';
import {usePlugins} from './plugin-state';

afterEach(cleanup);
const reply=(records:unknown[]=[])=>({type:'plugins',plugins:{records,revision:1,summary:{}}});
const view=(root:string)=><I18nProvider language="en-US"><Harness root={root}/></I18nProvider>;
const publish=()=>{};
function Harness({root}:{root:string}) {return <PluginsView controller={usePlugins(true,root,publish)}/>}
function deferred(){
 let resolve!:(value:unknown)=>void,reject!:(why:Error)=>void;
 const promise=new Promise<unknown>((ok,fail)=>{resolve=ok;reject=fail;});
 return {promise,resolve,reject};
}
it.each(['failure','success'] as const)('ignores a delayed first-A list %s while the newest A is still loading',async(result)=>{
 const old=deferred(),fresh=deferred();
 const request=vi.fn()
  .mockImplementationOnce(()=>old.promise)
  .mockResolvedValueOnce(reply())
  .mockImplementationOnce(()=>fresh.promise)
  .mockRejectedValue(new Error('Unexpected non-inventory operation'));
 window.reverie={request} as unknown as typeof window.reverie;
 const mounted=render(view('fixture-A'));
 await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
 mounted.rerender(view('fixture-B'));
 expect(await screen.findByText('No matching plugins.')).toBeTruthy();
 mounted.rerender(view('fixture-A'));
 await waitFor(()=>expect(request).toHaveBeenCalledTimes(3));
 expect(screen.getByRole('status')).toBeTruthy();
 await act(async()=>{
  if(result==='failure')old.reject(new Error('Old fixture inventory was locked'));
  else old.resolve(reply([{id:'wrong-generation',name:'Wrong-generation plugin',family:'fixture',status:'disabled',version:'1'}]));
 });
 expect(screen.getByRole('status')).toBeTruthy();
 expect(screen.queryByRole('alert')).toBeNull();
 expect(screen.queryByText(/Wrong-generation plugin/)).toBeNull();
 expect(screen.queryByText('No matching plugins.')).toBeNull();
 await act(async()=>fresh.resolve(reply()));
 expect(await screen.findByText('No matching plugins.')).toBeTruthy();
 expect(request.mock.calls).toEqual([
 ['listPlugins',{projectRoot:'fixture-A'}],['listPlugins',{projectRoot:'fixture-B'}],['listPlugins',{projectRoot:'fixture-A'}]
 ]);
});
it('distinguishes a current inventory read failure from a confirmed empty list',async()=>{
 const request=vi.fn().mockRejectedValue(new Error('Current fixture inventory was locked'));
 window.reverie={request} as unknown as typeof window.reverie;
 render(view('fixture-A'));
 expect(await screen.findByRole('alert')).toBeTruthy();
 expect(screen.queryByText('No matching plugins.')).toBeNull();
 expect(request.mock.calls).toEqual([['listPlugins',{projectRoot:'fixture-A'}]]);
});

it('does not publish a first-visit inventory after returning to a hidden panel without a replacement list request',async()=>{
 const pending=deferred(), track=vi.fn();
 const request=vi.fn().mockImplementationOnce(()=>pending.promise);
 window.reverie={request} as unknown as typeof window.reverie;
 function Mounted({root,active}:{root:string;active:boolean}) {
  const state=usePlugins(active,root,track);
  return active?<PluginsView controller={state}/>:null;
 }
 const screen=render(<Mounted root="fixture-A" active/>);
 await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
 screen.rerender(<Mounted root="fixture-B" active={false}/>);
 screen.rerender(<Mounted root="fixture-A" active={false}/>);
 await act(async()=>pending.resolve(reply()));
 expect(track).not.toHaveBeenCalled();
 expect(request.mock.calls).toEqual([['listPlugins',{projectRoot:'fixture-A'}]]);
});

it('retains the last confirmed same-project inventory after a current refetch failure until an explicit equal-revision refetch is accepted',async()=>{
 const request=vi.fn().mockResolvedValueOnce(reply()).mockRejectedValueOnce(new Error('Current refetch was locked')).mockResolvedValueOnce({type:'plugins',plugins:{records:[],summary:{},revision:0}}).mockResolvedValueOnce(reply());
 window.reverie={request} as unknown as typeof window.reverie;
 function ReadAgain(){const controller=usePlugins(true,'fixture-A',publish);return <><button type="button" onClick={()=>void controller.reload()}>Read again</button><PluginsView controller={controller}/></>;}
 render(<I18nProvider language="en-US"><ReadAgain/></I18nProvider>);
 expect(await screen.findByText('No matching plugins.')).toBeTruthy();
 await act(async()=>screen.getByRole('button',{name:'Read again'}).click());
 expect(await screen.findByText('Showing the last confirmed plugin list. The current list could not be verified.')).toBeTruthy();
 expect(screen.queryByText('No matching plugins.')).toBeNull();
 await act(async()=>screen.getByRole('button',{name:'Read again'}).click());
 expect(screen.getByText(/last confirmed plugin list/)).toBeTruthy();
 expect(screen.queryByText('No matching plugins.')).toBeNull();
 await act(async()=>screen.getByRole('button',{name:'Read again'}).click());
 expect(await screen.findByText('No matching plugins.')).toBeTruthy();
 expect(screen.queryByText(/last confirmed plugin list/)).toBeNull();
 expect(request.mock.calls).toEqual(Array.from({length:4},()=>['listPlugins',{projectRoot:'fixture-A'}]));
});
it('only accepts the newest of two overlapping same-project inventory reads',async()=>{
 const older=deferred(),newer=deferred();
 const request=vi.fn().mockImplementationOnce(()=>older.promise).mockImplementationOnce(()=>newer.promise);
 window.reverie={request} as unknown as typeof window.reverie;
 function OverlappingReads(){const controller=usePlugins(true,'fixture-A',publish);return <><button type="button" onClick={()=>void controller.reload()}>Read again</button><PluginsView controller={controller}/></>;}
 render(<I18nProvider language="en-US"><OverlappingReads/></I18nProvider>);
 await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
 screen.getByRole('button',{name:'Read again'}).click();
 await waitFor(()=>expect(request).toHaveBeenCalledTimes(2));
 await act(async()=>newer.resolve(reply()));
 expect(await screen.findByText('No matching plugins.')).toBeTruthy();
 await act(async()=>older.reject(Error('Old read must not affect the confirmed array')));
 expect(screen.queryByRole('alert')).toBeNull();
 expect(screen.getByText('No matching plugins.')).toBeTruthy();
 expect(request.mock.calls).toEqual(Array.from({length:2},()=>['listPlugins',{projectRoot:'fixture-A'}]));
});

it.each(['newer','first','equal','older','wrong project','wrong operation','partial','missing revision'] as const)('only clears inventory failure for a verified current completion: %s',async(kind)=>{
  const root = "fixture-A";
  const publish = vi.fn();
  const request = vi.fn();
  if(kind!=="first")request.mockResolvedValueOnce({type:"plugins",plugins:{records:[],revision:1,summary:{}}});
  request
    .mockRejectedValueOnce(new Error("Current list read failed"))
    .mockRejectedValue(new Error("Unexpected request from a synthetic receipt"));
  window.reverie = {request} as unknown as typeof window.reverie;
  function Panel({events}:{events:Record<string,unknown>[]}) {
    const controller = usePlugins(true,root,publish,events);
    return <><button type="button" onClick={()=>void controller.reload()}>Read again</button><PluginsView controller={controller}/></>;
  }
  const screenWith = (events:Record<string,unknown>[]) => <I18nProvider language="en-US"><Panel events={events}/></I18nProvider>;
  const view = render(screenWith([]));
  if(kind==='first'){
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByText("No matching plugins.")).toBeNull();
  }else{
    await screen.findByText("No matching plugins.");
    await act(async()=>{screen.getByRole("button",{name:"Read again"}).click();});
    expect(screen.getByText(/last confirmed plugin list/)).toBeTruthy();
  }
  const operation = "fixture-startup-1";
  const eventRoot=kind==='wrong project'?'fixture-B':root;
  const newList=kind==='partial'?{revision:2,records:[]}:kind==='missing revision'?{records:[],summary:{}}:{records:[],revision:kind==='older'?0:kind==='equal'?1:2,summary:{}};
  view.rerender(screenWith([
    {type:"extension.progress",automatic:true,project_root:eventRoot,operation_id:operation,phase:"started"},
    {type:"plugin.startup_check",automatic:true,project_root:eventRoot,
      result:{type:"plugins",status:"completed",operation_id:kind==="wrong operation"?"other":operation,plugins:newList,checks:[]}},
  ]));
  if(kind!=='newer'&&kind!=='first'){
    expect(publish).toHaveBeenCalledTimes(kind==='equal'?2:1);
    expect(screen.queryByText(/last confirmed plugin list/)).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeTruthy();
    expect(screen.queryByText("No matching plugins.")).toBeNull();
    expect(request).toHaveBeenCalledTimes(2);
    return;
  }
  expect(publish).toHaveBeenLastCalledWith(newList,undefined,root);
  expect(request.mock.calls).toEqual(Array.from({length:kind==="first"?1:2},()=>["listPlugins",{projectRoot:root}]));
  expect(screen.queryByText(/last confirmed plugin list/)).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText("No matching plugins.")).toBeTruthy();
});

it('reports a search miss only within the stale confirmed list without claiming the current list is empty',async()=>{
 const record={id:'retained-fixture',name:'Retained fixture',family:'extension',status:'disabled',version:'1',candidates:[]};
 let inventoryReads=0;
 const request=vi.fn(async(action:string,_payload:Record<string,unknown>)=>{
   if(action==='inspectPlugin')return {type:'plugin.inspected',record,active:null};
   if(action==='listPlugins'){
     if(++inventoryReads===1)return reply([record]);
     throw new Error('Synthetic refetch failed');
   }
   throw new Error('Unexpected non-inventory request');
 });
 window.reverie={request} as unknown as typeof window.reverie;
 function ReadAgain(){const controller=usePlugins(true,'fixture-A',publish);return <><button type="button" onClick={()=>void controller.reload()}>Read again</button><PluginsView controller={controller}/></>;}
 const {container}=render(<I18nProvider language="en-US"><ReadAgain/></I18nProvider>);
 await screen.findByRole('button',{name:/Retained fixture/});
 fireEvent.click(screen.getByRole('button',{name:'Read again'}));
 await screen.findByText(/Showing the last confirmed plugin list/);
 const input=container.querySelector<HTMLInputElement>('.plugin-search input')!;
 input.focus();
 fireEvent.change(input,{target:{value:'unmatched fixture'}});
 expect(screen.queryByRole('button',{name:/Retained fixture/})).toBeNull();
 expect(screen.queryByText('No matching plugins.')).toBeNull();
 expect(screen.getByText('No matches in the last confirmed plugin list.').getAttribute('role')).toBe('status');
 expect(document.activeElement).toBe(input);
 fireEvent.change(input,{target:{value:''}});
 expect(screen.queryByText('No matches in the last confirmed plugin list.')).toBeNull();
 expect(screen.getByRole('button',{name:/Retained fixture/})).toBeTruthy();
 expect(request.mock.calls).toEqual([['listPlugins',{projectRoot:'fixture-A'}],['inspectPlugin',{projectRoot:'fixture-A',pluginId:'retained-fixture'}],['listPlugins',{projectRoot:'fixture-A'}]]);
});
