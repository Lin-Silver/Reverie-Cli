import {expect,it} from 'vitest';
import {PluginStartupEvents} from './plugin-startup-events';
const packet=(event:Record<string,unknown>)=>({type:'prompt.event',event});
const started={type:'extension.progress',automatic:true,project_root:'project-a',operation_id:'startup-1',phase:'started'};
it('retains native startup state before renderer subscription and scopes snapshots to the project',()=>{
  const replay=new PluginStartupEvents();replay.record(packet(started));
  replay.record(packet({...started,type:'plugin.update_check',plugin_id:'one',phase:'checking'}));
  replay.record(packet({...started,type:'plugin.update_check',plugin_id:'one',phase:'health'}));
  expect(replay.forProject('project-a')).toHaveLength(2);expect(replay.forProject('project-b')).toEqual([]);
  expect(replay.forProject('project-a')[1].event).toMatchObject({phase:'health'});
});
it('does not retain manual operations, questions, approvals or mismatched results',()=>{
  const replay=new PluginStartupEvents();replay.record(packet({...started,automatic:false}));
  replay.record(packet({...started,type:'user.question'}));replay.record(packet({...started,type:'approval.request'}));
  expect(replay.forProject('project-a')).toEqual([]);replay.record(packet(started));
  replay.record(packet({type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'plugins',operation_id:'wrong'}}));
  expect(replay.forProject('project-a')).toHaveLength(1);
});
it('keeps the actual final receipt, ignores late events and clears on native process restart',()=>{
  const replay=new PluginStartupEvents();replay.record(packet(started));
  const final=packet({type:'plugin.startup_check',automatic:true,project_root:'project-a',result:{type:'plugins',operation_id:'startup-1',status:'cancelled',checks:[{plugin_id:'one',status:'activated'}]}});
  replay.record(final);replay.record(packet(started));replay.record(packet({...started,type:'plugin.update_check',plugin_id:'late'}));
  expect(replay.forProject('project-a')).toEqual([packet(started),final]);replay.clear();expect(replay.forProject('project-a')).toEqual([]);
});
