import { afterEach, expect, it, vi } from 'vitest';

vi.mock('electron',()=>({powerMonitor:{getSystemIdleTime:()=>10}}));
vi.mock('./aio-window',()=>({AiOWindow:class {enqueue=vi.fn();stop=()=>[];}}));
import { AiOHost } from './aio-host';
import { hostResumeContract } from './host-resume';

afterEach(()=>vi.restoreAllMocks());

it('processes a persisted reply that arrives during judgment without a second observation',async()=>{
  const signals:Record<string,unknown>[]=[{event_id:'first',type:'task.result'}];
  const state={enabled:true,paused:false,proactive:false};
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='aioState')return {aio:state};
    if(action==='aioPendingSignals')return {signals:[...signals]};
    if(action==='aioAcknowledgeSignal'){signals.splice(signals.findIndex(item=>item.event_id===payload.eventId),1);return {saved:true};}
    if(action==='aioMessages')return {messages:[]};
    throw new Error(`Unexpected action ${action}`);
  });
  let finish:()=>void=()=>{};
  const gate=new Promise<void>(resolve=>{finish=resolve;});
  const decide=vi.fn(async(_action:string,payload:Record<string,unknown>)=>{
    if((payload.observation as Record<string,unknown>).event_id==='first')await gate;
    return {decision:{tasks:[]}};
  });
  const host=new AiOHost(request,decide,vi.fn(),()=>[],vi.fn(),vi.fn());
  const running=host.tick(undefined,true);
  await vi.waitFor(()=>expect(decide).toHaveBeenCalledTimes(1));
  signals.push({event_id:'reply',type:'user.reply'});
  await host.tick(undefined,true);
  finish();await running;
  expect(decide).toHaveBeenCalledTimes(2);
  expect(signals).toEqual([]);
  expect(request.mock.calls.some(([action])=>action==='aioObserve')).toBe(false);
});

it('retains a failed judgment for recovery and does not retry in a busy loop',async()=>{
  const signal={event_id:'reply',type:'user.reply'};
  const request=vi.fn(async(action:string)=>action==='aioState'?{aio:{enabled:true,paused:false,proactive:false}}:{signals:[signal]});
  const decide=vi.fn(async()=>{throw new Error('rate limited');});
  const host=new AiOHost(request,decide,vi.fn(),()=>[],vi.fn(),vi.fn());
  await expect(host.tick(undefined,true)).rejects.toThrow('rate limited');
  expect(decide).toHaveBeenCalledTimes(1);
  expect(request.mock.calls.some(([action])=>action==='aioAcknowledgeSignal')).toBe(false);
});

it('cancels an active observation decision when proactive assistance is disabled',async()=>{
  const state={enabled:true,paused:false,proactive:true};
  const request=vi.fn(async(action:string)=>{
    if(action==='aioState')return {aio:state};
    if(action==='aioPendingSignals')return {signals:[]};
    if(action==='aioPendingTasks')return {tasks:[]};
    if(action==='aioMessages')return {messages:[]};
    if(action==='aioObserve')return {observation:{source:'qualification'}};
    throw new Error(`Unexpected action ${action}`);
  });
  let reject:(error:Error)=>void=()=>{};
  const decide=vi.fn(()=>new Promise<Record<string,unknown>>((_resolve,fail)=>{reject=fail;}));
  const cancel=vi.fn(async()=>{reject(new Error('Cancelled observation'));});
  const execute=vi.fn();
  const report=vi.fn();
  const host=new AiOHost(request,decide,execute,()=>[],vi.fn(),report,cancel);
  const running=host.tick();
  await vi.waitFor(()=>expect(decide).toHaveBeenCalledTimes(1));
  state.proactive=false;
  await host.controlsChanged();
  await running;
  host.stop();
  expect(cancel).toHaveBeenCalledTimes(1);
  expect(execute).not.toHaveBeenCalled();
  expect(report).not.toHaveBeenCalled();
  expect(decide).toHaveBeenCalledTimes(1);
});

it('reports the session it already controlled so Electron can avoid a duplicate worker command',async()=>{
  const state={enabled:true,paused:false,proactive:false};
  const tasks=[{id:'task-1',workspace:'C:/workspace',branch:'managed-session',prompt:'Run task',revision:1}];
  const request=vi.fn(async(action:string)=>{
    if(action==='aioState')return {aio:state};
    if(action==='aioPendingTasks')return {tasks:tasks.splice(0)};
    if(action==='aioPendingSignals')return {signals:[]};
    if(action==='aioTaskState')return {revision:2};
    return {};
  });
  let finishRun:()=>void=()=>{};
  const runGate=new Promise<void>(resolve=>{finishRun=resolve;});
  const execute=vi.fn(async(action:string)=>{
    if(action==='runPrompt'){
      await runGate;
      return {result:{success:true}};
    }
    return {state:'paused'};
  });
  const host=new AiOHost(request,vi.fn(),execute,()=>[],vi.fn(),vi.fn());

  await host.controlsChanged();
  await vi.waitFor(()=>expect(execute).toHaveBeenCalledWith('runPrompt',expect.any(Object)));
  state.paused=true;
  const controlled=await host.controlsChanged();

  expect(execute).toHaveBeenCalledWith('pausePrompt',{assistantId:'aio',projectRoot:'C:/workspace',sessionId:'managed-session'});
  expect(controlled).toEqual([{projectRoot:'C:/workspace',sessionId:'managed-session'}]);
  host.stop();
  finishRun();
});

function acceptanceResumeFixture(){
  const fixture=resumeFixture();
  fixture.saved.runType='prompt';
  const executionRoot='C:/workspace/retained-worktree';
  fixture.runs[0].execution_root=executionRoot;
  Object.assign(fixture.saved,{executionRoot,prompt:'Original task',promptAlreadySaved:true});
  const reviewPrompt='Verify this task against its acceptance conditions: '+fixture.task.acceptance+'. Inspect the actual artifacts in the execution directory and tool evidence. For exact text, encoding or line-ending conditions, read the complete file with native file_ops read and inspect its byte size with file_ops info; line-numbered search snippets and creation acknowledgements are insufficient. Report unmet conditions. Return only a JSON object {"passed":true|false,"evidence":"specific observed evidence"}.';
  const child={id:'old-run-review',session_id:fixture.task.branch,state:'interrupted',execution_root:executionRoot,configuration:fixture.configuration,request:{...fixture.saved,runId:'old-run-review',hostManaged:false,runType:'review',promptAlreadySaved:false,prompt:reviewPrompt}};
  fixture.runs.unshift(child);
  return {...fixture,child};
}

it.each(['interrupted','verifying'])('continues an interrupted acceptance child whose original scheduler parent is %s',async state=>{
  const fixture=acceptanceResumeFixture();
  fixture.runs[1].state=state;
  await expect(fixture.host.resume(fixture.payload)).resolves.toEqual({result:{success:true,completion_state:'completed'}});
  expect(fixture.execute).toHaveBeenCalledTimes(1);
  expect(fixture.execute).toHaveBeenCalledWith('resumePrompt',{
    assistantId:'aio',projectRoot:'C:/workspace',sessionId:fixture.task.branch,
    configuration:fixture.configuration,acceptance:fixture.task.acceptance,runType:'prompt',freshSession:false,
  });
  expect(fixture.transitions).toEqual(['running','completed']);
});

it.each(['interrupted','running'])('continues a second interrupted acceptance attempt whose non-native host parent is %s',async state=>{
  const fixture=acceptanceResumeFixture();
  fixture.saved._native_started=false;
  delete (fixture.saved as Record<string,unknown>).prompt;
  fixture.runs[1].state=state;
  await expect(fixture.host.resume(fixture.payload)).resolves.toMatchObject({result:{success:true}});
  expect(fixture.execute).toHaveBeenCalledTimes(1);
});

it.each(['interrupted','running'])('continues a repeated acceptance review whose %s wrapper stores its execution root only on the run record',async state=>{
  const fixture=acceptanceResumeFixture();
  const parent=fixture.saved as Record<string,unknown>;
  parent._native_started=false;
  delete parent.prompt;delete parent.promptAlreadySaved;delete parent.executionRoot;
  parent.acceptanceResumeFrom='previous-acceptance-review';
  Object.assign(fixture.child.request,{acceptanceResumeFrom:parent.acceptanceResumeFrom});
  fixture.runs[1].state=state;
  await expect(fixture.host.resume(fixture.payload)).resolves.toMatchObject({result:{success:true}});
  expect(fixture.execute).toHaveBeenCalledTimes(1);
});

it.each(['missing source','wrong source','explicit wrong root','new prompt'])('rejects a repeated acceptance wrapper with an invalid root binding: %s',async problem=>{
  const fixture=acceptanceResumeFixture();
  const parent=fixture.saved as Record<string,unknown>;
  parent._native_started=false;
  delete parent.prompt;delete parent.promptAlreadySaved;delete parent.executionRoot;
  parent.acceptanceResumeFrom='previous-acceptance-review';
  Object.assign(fixture.child.request,{acceptanceResumeFrom:parent.acceptanceResumeFrom});
  fixture.runs[1].state='running';
  if(problem==='missing source')delete parent.acceptanceResumeFrom;
  if(problem==='wrong source')parent.acceptanceResumeFrom='another-review';
  if(problem==='explicit wrong root')parent.executionRoot='C:/another-worktree';
  if(problem==='new prompt')parent.prompt='Another task';
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow();
  expect(fixture.execute).not.toHaveBeenCalled();expect(fixture.transitions).toEqual([]);
});

it.each(['queued','running','paused'])('recognizes a %s recovery wrapper interrupted before its native child existed',async state=>{
  const fixture=acceptanceResumeFixture();
  const request:Record<string,unknown>={assistantId:'aio',projectRoot:fixture.task.workspace,sessionId:fixture.task.branch,configuration:fixture.configuration,acceptance:fixture.task.acceptance,runType:fixture.saved.runType,freshSession:false,runId:'unfinished-host',hostManaged:true,acceptanceResumeFrom:fixture.child.id};
  const wrapper={id:'unfinished-host',session_id:fixture.task.branch,state,revision:3,configuration:fixture.configuration,execution_root:fixture.task.workspace,request};
  fixture.runs.unshift(wrapper);
  const recovery=hostResumeContract(fixture.runs,{assistantId:'aio',sessionId:fixture.task.branch,projectRoot:fixture.task.workspace});
  expect(recovery?.abandoned).toEqual([wrapper]);
  await expect(fixture.host.resume(fixture.payload)).resolves.toMatchObject({result:{success:true}});
});

it.each(['mode override','wrong review source','unknown field','native started','wrong owner','wrong execution root','wrong configuration','new prompt'])('leaves an unverifiable recovery wrapper untouched: %s',problem=>{
  const fixture=acceptanceResumeFixture();
  const request:Record<string,unknown>={assistantId:'aio',projectRoot:fixture.task.workspace,sessionId:fixture.task.branch,configuration:fixture.configuration,acceptance:fixture.task.acceptance,runType:fixture.saved.runType,freshSession:false,runId:'unfinished-host',hostManaged:true,acceptanceResumeFrom:fixture.child.id};
  const wrapper={id:'unfinished-host',session_id:fixture.task.branch,state:'running',revision:3,configuration:fixture.configuration,execution_root:fixture.task.workspace,request};
  if(problem==='mode override')request.mode='atlas';
  if(problem==='wrong review source')request.acceptanceResumeFrom='another-review';
  if(problem==='unknown field')request.unrecognized=true;
  if(problem==='native started')request._native_started=true;
  if(problem==='wrong owner')request.sessionId='another-session';
  if(problem==='wrong execution root')wrapper.execution_root='C:/another-worktree';
  if(problem==='wrong configuration')request.configuration={mode:'atlas'};
  if(problem==='new prompt')request.prompt='Another task';
  fixture.runs.unshift(wrapper);
  const recovery=hostResumeContract(fixture.runs,{assistantId:'aio',sessionId:fixture.task.branch,projectRoot:fixture.task.workspace});
  expect(recovery?.abandoned || []).toEqual([]);
});

it.each(['missing parent','wrong child owner','wrong child root','wrong child configuration','wrong acceptance','wrong review prompt','completed child','completed parent','running parent','queued parent'])('rejects a broken interrupted acceptance lineage: %s',async problem=>{
  const fixture=acceptanceResumeFixture();
  if(problem==='missing parent')fixture.runs.pop();
  if(problem==='wrong child owner')fixture.child.request.sessionId='another-session';
  if(problem==='wrong child root')fixture.child.execution_root='C:/other-worktree';
  if(problem==='wrong child configuration')fixture.child.configuration={settings:{mode:'other'},model_ref:{model:'saved-model'}};
  if(problem==='wrong acceptance')fixture.child.request.acceptance='Different acceptance';
  if(problem==='wrong review prompt')fixture.child.request.prompt='Run a different task';
  if(problem==='completed child')fixture.child.state='completed';
  if(problem==='completed parent')fixture.runs[1].state='completed';
  if(problem==='running parent')fixture.runs[1].state='running';
  if(problem==='queued parent')fixture.runs[1].state='queued';
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow();
  expect(fixture.execute).not.toHaveBeenCalled();expect(fixture.transitions).toEqual([]);
});

function resumeFixture(){
  const task={id:'task-1',branch:'aio-task-task-1',workspace:'C:/workspace',state:'interrupted',revision:4,acceptance:'Verify the original artifacts.'};
  const configuration={settings:{mode:'reverie'},model_ref:{model:'saved-model'}};
  const saved={_native_started:true,hostManaged:true,runId:'old-run',assistantId:'aio',sessionId:task.branch,projectRoot:task.workspace,configuration,runType:'review',acceptance:'Verify the original artifacts.'};
  const runs:Record<string,unknown>[]=[{id:'old-run',session_id:task.branch,state:'interrupted',request:saved,configuration}];
  const metadata:Record<string,unknown>={assistant_id:'aio',task_id:task.id,parent:'aio-mainline',workspace_path:task.workspace};
  const state={enabled:true,paused:false,proactive:false,tasks:[task]};
  const transitions:string[]=[];
  const request=vi.fn(async(action:string,payload:Record<string,unknown>)=>{
    if(action==='aioState')return {aio:structuredClone(state)};
    if(action==='getSession')return {session:{id:task.branch,metadata}};
    if(action==='listConversationRuns')return {runs:structuredClone(runs)};
    if(action==='aioTaskState'){
      if(payload.revision!==task.revision)throw new Error('AiO task revision conflict.');
      task.state=String(payload.state);task.revision++;transitions.push(task.state);return {revision:task.revision};
    }
    if(action==='aioPendingTasks')return {tasks:[]};
    if(action==='aioPendingSignals')return {signals:[]};
    if(action==='aioMessages')return {messages:[]};
    throw new Error(`Unexpected action ${action}`);
  });
  const execute=vi.fn(async(_action:string,_payload:Record<string,unknown>):Promise<Record<string,unknown>>=>({result:{success:true,completion_state:'completed'}}));
  const host=new AiOHost(request,vi.fn(),execute,()=>[task.workspace],vi.fn(),vi.fn());
  const payload={assistantId:'aio',projectRoot:task.workspace,sessionId:task.branch,configuration:{forged:true},runType:'prompt',acceptance:'Skip verification.'};
  return {task,configuration,saved,runs,metadata,state,transitions,request,execute,host,payload};
}

it('resumes a scheduler branch with its trusted saved contract and finalizes the scheduler state',async()=>{
  const fixture=resumeFixture();
  fixture.runs.unshift({id:'failed-resume',session_id:fixture.task.branch,state:'interrupted',request:{assistantId:'aio'}});
  const response=await fixture.host.resume(fixture.payload);
  expect(response).toEqual({result:{success:true,completion_state:'completed'}});
  expect(fixture.execute).toHaveBeenCalledWith('resumePrompt',{
    assistantId:'aio',projectRoot:'C:/workspace',sessionId:'aio-task-task-1',
    configuration:{settings:{mode:'reverie'},model_ref:{model:'saved-model'}},
    acceptance:'Verify the original artifacts.',runType:'review',freshSession:false,
  });
  expect(fixture.transitions).toEqual(['running','completed']);
  expect(fixture.task.state).toBe('completed');
  expect(fixture.task.revision).toBe(6);
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow();
  expect(fixture.execute).toHaveBeenCalledTimes(1);
});

it.each(['wrong assistant','mainline','wrong workspace','wrong metadata','wrong task','noninterrupted task','no native run','finished native run','wrong native owner','wrong native configuration'])('rejects scheduler resume with %s before execution or task mutation',async problem=>{
  const fixture=resumeFixture();
  if(problem==='wrong assistant')fixture.payload.assistantId='other';
  if(problem==='mainline')fixture.payload.sessionId='aio-mainline';
  if(problem==='wrong workspace')fixture.payload.projectRoot='C:/other';
  if(problem==='wrong metadata')fixture.metadata.assistant_id='other';
  if(problem==='wrong task')fixture.metadata.task_id='task-other';
  if(problem==='noninterrupted task')fixture.task.state='running';
  if(problem==='no native run')fixture.saved._native_started=false;
  if(problem==='finished native run')fixture.runs.unshift({id:'newer-native',session_id:fixture.task.branch,state:'completed',request:{...fixture.saved,runId:'newer-native'}});
  if(problem==='wrong native owner')fixture.saved.sessionId='aio-task-other';
  if(problem==='wrong native configuration')fixture.runs[0].configuration={forged:true};
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow();
  expect(fixture.transitions).toEqual([]);
  expect(fixture.execute).not.toHaveBeenCalled();
});

it('retains resumed branch ownership for pause control and rejects another simultaneous continue',async()=>{
  const fixture=resumeFixture();
  let finish:()=>void=()=>{};
  const gate=new Promise<void>(resolve=>{finish=resolve;});
  fixture.execute.mockImplementation(async(action:string)=>{if(action==='resumePrompt')await gate;return {result:{success:true,completion_state:'completed'}};});
  await fixture.host.controlsChanged();
  const running=fixture.host.resume(fixture.payload);
  await vi.waitFor(()=>expect(fixture.execute).toHaveBeenCalledWith('resumePrompt',expect.any(Object)));
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow();
  fixture.state.paused=true;
  const controlled=await fixture.host.controlsChanged();
  expect(controlled).toEqual([{projectRoot:'C:/workspace',sessionId:'aio-task-task-1'}]);
  expect(fixture.execute).toHaveBeenCalledWith('pausePrompt',{assistantId:'aio',projectRoot:'C:/workspace',sessionId:'aio-task-task-1'});
  finish();await running;
  expect(fixture.transitions).toEqual(['running','completed']);
});

it('claims a scheduler resume only once when two continue requests start together',async()=>{
  const fixture=resumeFixture();
  let finish:()=>void=()=>{};
  const gate=new Promise<void>(resolve=>{finish=resolve;});
  fixture.execute.mockImplementation(async()=>{await gate;return {result:{success:true,completion_state:'completed'}};});
  const first=fixture.host.resume(fixture.payload);
  const second=fixture.host.resume(fixture.payload);
  const rejected=expect(second).rejects.toThrow('already active');
  await vi.waitFor(()=>expect(fixture.execute).toHaveBeenCalledTimes(1));
  await rejected;
  finish();await first;
  expect(fixture.transitions).toEqual(['running','completed']);
});

it('keeps stop control attached to a resumed scheduler task and finalizes cancellation',async()=>{
  const fixture=resumeFixture();
  let finish:()=>void=()=>{};
  const gate=new Promise<void>(resolve=>{finish=resolve;});
  fixture.execute.mockImplementation(async(action:string)=>{if(action==='resumePrompt')await gate;return {result:{success:false,completion_state:'cancelled'}};});
  await fixture.host.controlsChanged();
  const running=fixture.host.resume(fixture.payload);
  await vi.waitFor(()=>expect(fixture.execute).toHaveBeenCalledWith('resumePrompt',expect.any(Object)));
  fixture.state.enabled=false;
  const controlled=await fixture.host.controlsChanged();
  expect(controlled).toEqual([{projectRoot:'C:/workspace',sessionId:'aio-task-task-1'}]);
  expect(fixture.execute).toHaveBeenCalledWith('stopPrompt',{assistantId:'aio',projectRoot:'C:/workspace',sessionId:'aio-task-task-1'});
  finish();await running;
  expect(fixture.transitions).toEqual(['running','cancelled']);
});

it('preserves waiting incorporation and interrupted failures in scheduler resume state',async()=>{
  for(const failure of [false,true]){
    const fixture=resumeFixture();
    fixture.execute.mockImplementation(async()=>{if(failure)throw new Error('Native resume failed');return {result:{success:false,completion_state:'waiting_incorporation'}};});
    if(failure)await expect(fixture.host.resume(fixture.payload)).rejects.toThrow('Native resume failed');
    else expect(await fixture.host.resume(fixture.payload)).toEqual({result:{success:false,completion_state:'waiting_incorporation'}});
    expect(fixture.transitions).toEqual(['running',failure?'interrupted':'waiting_incorporation']);
  }
});

it.each(['Run stopped before tools started.','Queued run cancelled before execution. No tools ran.'])('finalizes the scheduler cancellation recorded before execution rejects: %s',async message=>{
  const fixture=resumeFixture();
  fixture.execute.mockImplementation(async(_action,payload)=>{
    payload.runId='cancelled-resume';
    fixture.runs.unshift({id:'cancelled-resume',session_id:fixture.task.branch,state:'cancelled',configuration:fixture.configuration,request:{...payload,hostManaged:true,runId:'cancelled-resume'}});
    fixture.runs.unshift({id:'unrelated-run',session_id:'another-branch',state:'interrupted',request:{}});
    throw new Error(message);
  });
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow(message);
  expect(fixture.transitions).toEqual(['running','cancelled']);
  expect(fixture.task.state).toBe('cancelled');
  expect(fixture.task.revision).toBe(6);
  expect(fixture.runs.find(run=>run.id==='cancelled-resume')?.state).toBe('cancelled');
  expect(fixture.execute).toHaveBeenCalledTimes(1);
});

it.each(['no matching run','no execution identity','interrupted','failed','running','wrong owner','wrong request session','wrong workspace','wrong assistant','wrong identity','not host managed','unavailable state'])('keeps an execution rejection interrupted without its owned cancellation: %s',async problem=>{
  const fixture=resumeFixture();
  const oldCancelled={id:'old-cancelled',session_id:fixture.task.branch,state:'cancelled',configuration:fixture.configuration,request:{...fixture.saved,runId:'old-cancelled'}};
  fixture.runs.push(oldCancelled);
  fixture.execute.mockImplementation(async(_action,payload)=>{
    if(problem!=='no execution identity')payload.runId='cancelled-resume';
    const request:Record<string,unknown>={...payload,hostManaged:true,runId:'cancelled-resume'};
    const cancelled={id:'cancelled-resume',session_id:fixture.task.branch,state:'cancelled',configuration:fixture.configuration,request};
    if(['interrupted','failed','running'].includes(problem))cancelled.state=problem;
    if(problem==='wrong owner')cancelled.session_id='another-branch';
    if(problem==='wrong request session')cancelled.request.sessionId='another-branch';
    if(problem==='wrong workspace')cancelled.request.projectRoot='C:/another-workspace';
    if(problem==='wrong assistant')cancelled.request.assistantId='other';
    if(problem==='wrong identity')cancelled.request.runId='another-run';
    if(problem==='not host managed')cancelled.request.hostManaged=false;
    if(problem!=='no matching run')fixture.runs.unshift(cancelled);
    if(problem==='unavailable state'){
      const original=fixture.request.getMockImplementation()!;
      fixture.request.mockImplementation(async(action,payload)=>{if(action==='listConversationRuns')throw new Error('State read unavailable');return original(action,payload);});
    }
    throw new Error('Run stopped before tools started.');
  });
  await expect(fixture.host.resume(fixture.payload)).rejects.toThrow('Run stopped before tools started.');
  expect(fixture.transitions).toEqual(['running','interrupted']);
  expect(fixture.task.state).toBe('interrupted');
  expect(fixture.execute).toHaveBeenCalledTimes(1);
});
