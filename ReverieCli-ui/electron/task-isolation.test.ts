import { mkdtemp, readFile, writeFile, mkdir, unlink, realpath } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { expect,it } from 'vitest';
import { isolateTask,incorporateTask } from './task-isolation';
import { ExecutionCoordinator } from './execution-coordinator';
const exec=promisify(execFile);
async function fixture(parent=tmpdir()){
  const root=await mkdtemp(path.join(parent,'aio-isolation-'));
  const git=async(...args:string[])=>(await exec('git',['-C',root,...args],{windowsHide:true})).stdout;
  await git('init','-b','main');await writeFile(path.join(root,'a.txt'),'base\n');await writeFile(path.join(root,'b.txt'),'base\n');
  await git('add','.');await git('-c','user.name=Test','-c','user.email=test@local.invalid','commit','-m','base');
  return {root,git};
}
it('incorporates only task changes and retains dirty bytes, untracked files and staging',async()=>{
  const {root,git}=await fixture();await writeFile(path.join(root,'a.txt'),'user staged\n');await git('add','a.txt');
  await writeFile(path.join(root,'a.txt'),'user unstaged\n');await writeFile(path.join(root,'new.txt'),'user file\n');
  const index=await git('diff','--cached','--binary');const id=randomUUID();const task=await isolateTask(root,id);
  expect(await readFile(path.join(task.path,'a.txt'),'utf8')).toBe('user unstaged\n');expect(await readFile(path.join(task.path,'new.txt'),'utf8')).toBe('user file\n');
  await writeFile(path.join(task.path,'b.txt'),'task change\n');await writeFile(path.join(root,'new.txt'),'later user file\n');
  const result=await incorporateTask(root,task,id);expect(result.conflicts).toEqual([]);
  expect(await readFile(path.join(root,'b.txt'),'utf8')).toBe('task change\n');expect(await readFile(path.join(root,'a.txt'),'utf8')).toBe('user unstaged\n');
  expect(await readFile(path.join(root,'new.txt'),'utf8')).toBe('later user file\n');expect(await git('diff','--cached','--binary')).toBe(index);
},30000);
it('retains conflicting task results without incorporating other files',async()=>{
  const {root}=await fixture();const id=randomUUID();const task=await isolateTask(root,id);
  await writeFile(path.join(root,'a.txt'),'user change\n');await writeFile(path.join(task.path,'a.txt'),'task change\n');await writeFile(path.join(task.path,'b.txt'),'another task change\n');
  expect((await incorporateTask(root,task,id)).conflicts).toEqual(['a.txt']);
  expect(await readFile(path.join(root,'a.txt'),'utf8')).toBe('user change\n');expect(await readFile(path.join(root,'b.txt'),'utf8')).toBe('base\n');
  expect(await readFile(path.join(task.path,'a.txt'),'utf8')).toBe('task change\n');
},30000);
it('continues the registered interrupted worktree and incorporates from its original byte base',async()=>{
  const {root,git}=await fixture();const originalId=randomUUID();const task=await isolateTask(root,originalId);
  await writeFile(path.join(task.path,'b.txt'),'completed before the question\r\n');
  await writeFile(path.join(task.path,'effect.txt'),'once\n');
  const originalRef=await git('rev-parse',`refs/reverie/runs/${originalId}/before`);
  const prior={id:originalId,projectRoot:root,executionRoot:task.path,taskWorkspaceId:task.id};
  const resumedId=randomUUID();
  const resumed=await isolateTask(root,resumedId,prior);
  expect(resumed.path).toBe(task.path);
  expect(await readFile(path.join(resumed.path,'effect.txt'),'utf8')).toBe('once\n');
  const result=await incorporateTask(root,resumed,resumedId);
  expect(result.conflicts).toEqual([]);
  expect(await readFile(path.join(root,'b.txt'),'utf8')).toBe('completed before the question\r\n');
  expect(await readFile(path.join(root,'effect.txt'),'utf8')).toBe('once\n');
  expect(await readFile(path.join(root,'.reverie','desktop','task-bases',originalId,'b.txt'),'utf8')).toBe('base\n');
  expect(await git('rev-parse',`refs/reverie/runs/${originalId}/before`)).toBe(originalRef);
},30000);
it('refuses a missing registered continuation instead of replacing completed work with a clean tree',async()=>{
  const {root}=await fixture();
  await expect(isolateTask(root,randomUUID(),{id:randomUUID(),projectRoot:root,executionRoot:path.join(root,'missing'),taskWorkspaceId:'missing'})).rejects.toThrow(/registered|recover|worktree/i);
},30000);
it('refuses an incomplete retained byte base and preserves the worktree, registry, original ref and staging',async()=>{
  const {root,git}=await fixture();const id=randomUUID();const task=await isolateTask(root,id);
  await writeFile(path.join(task.path,'effect.txt'),'already committed effect\r\n');
  const base=path.join(root,'.reverie','desktop','task-bases',id);
  const registry=path.join(root,'.reverie','desktop','worktrees.json');
  const registryBefore=await readFile(registry);const index=await git('diff','--cached','--binary');
  const ref=await git('rev-parse',`refs/reverie/runs/${id}/before`);
  await unlink(path.join(base,'b.txt'));
  await expect(isolateTask(root,id,{id,projectRoot:root,executionRoot:task.path,taskWorkspaceId:task.id})).rejects.toThrow('The original task byte base is incomplete');
  expect(await readFile(path.join(task.path,'effect.txt'),'utf8')).toBe('already committed effect\r\n');
  await expect(readFile(path.join(base,'b.txt'))).rejects.toMatchObject({code:'ENOENT'});
  expect(await readFile(registry)).toEqual(registryBefore);
  expect(await git('diff','--cached','--binary')).toBe(index);
  expect(await git('rev-parse',`refs/reverie/runs/${id}/before`)).toBe(ref);
},30000);
it('refuses a changed retained before ref instead of overwriting it during restoration',async()=>{
  const {root,git}=await fixture();const id=randomUUID();const task=await isolateTask(root,id);
  const ref=`refs/reverie/runs/${id}/before`;const replacement=(await git('rev-parse','HEAD')).trim();
  expect(replacement).not.toBe(task.head);await git('update-ref',ref,replacement);
  const base=await readFile(path.join(root,'.reverie','desktop','task-bases',id,'a.txt'));
  await expect(isolateTask(root,id,{id,projectRoot:root,executionRoot:task.path,taskWorkspaceId:task.id})).rejects.toThrow('The retained task before reference no longer matches');
  expect((await git('rev-parse',ref)).trim()).toBe(replacement);
  expect(await readFile(path.join(root,'.reverie','desktop','task-bases',id,'a.txt'))).toEqual(base);
},30000);
it.each(['worktree','byte base','before ref'])('retains incomplete prior %s preparation without making a second worktree or overwriting recovery bytes',async kind=>{
  const {root,git}=await fixture();const id=randomUUID();const ref=`refs/reverie/runs/${id}/before`;
  let marker:string|undefined;
  if(kind==='before ref')await git('update-ref',ref,'HEAD');
  else{
    const retained=kind==='worktree'?path.join(root,'.reverie','worktrees',`task-${id}`):path.join(root,'.reverie','desktop','task-bases',id);
    await mkdir(retained,{recursive:true});marker=path.join(retained,'retained.bin');await writeFile(marker,Buffer.from([0,255,13,10,42]));
  }
  const refs=await git('for-each-ref','--format=%(refname) %(objectname)',ref);
  const worktrees=await git('worktree','list','--porcelain');const index=await git('diff','--cached','--binary');
  await expect(isolateTask(root,id)).rejects.toThrow(/original recovery identity|original task preparation/);
  if(marker)expect(await readFile(marker)).toEqual(Buffer.from([0,255,13,10,42]));
  expect(await git('for-each-ref','--format=%(refname) %(objectname)',ref)).toBe(refs);
  expect(await git('worktree','list','--porcelain')).toBe(worktrees);
  expect(await git('diff','--cached','--binary')).toBe(index);
},30000);
it('shares four slots between isolated writers in the same repository',async()=>{
  const {root}=await fixture();const coordinator=new ExecutionCoordinator(()=>{});
  const entries=await Promise.all([0,1,2,3].map(i=>coordinator.acquire(root,String(i),false,true,true)));
  expect(entries.every(entry=>entry.state==='running')).toBe(true);
  const fifth=coordinator.acquire(root,'5',false,true,true);coordinator.release(entries[0].id);const granted=await fifth;
  for(const entry of [...entries.slice(1),granted])coordinator.release(entry.id);
});

it.skipIf(process.platform !== 'win32')('snapshots and incorporates a task when the private index.lock path is 273 UTF-16 units',async()=>{
  const expectedRootLength=137;
  const physicalTemp=await realpath(tmpdir());
  const uniqueParent=path.join(physicalTemp,randomUUID());
  const rootPadding=expectedRootLength-uniqueParent.length-2*path.sep.length-'aio-isolation-'.length-6;
  expect(rootPadding).toBeGreaterThan(0);
  const parent=path.join(uniqueParent,'p'.repeat(rootPadding));
  await mkdir(parent,{recursive:true});
  const {root,git}=await fixture(parent);
  const physicalRoot=await realpath(root);
  expect(physicalRoot.length).toBe(expectedRootLength);
  await git('config','core.longpaths','false');
  expect((await git('config','--get','core.longpaths')).trim()).toBe('false');

  const id=randomUUID();
  const sourceIndex=await readFile(path.join(root,'.git','index'));
  const sourceHead=(await git('rev-parse','HEAD')).trim();
  const task=await isolateTask(root,id);
  const taskIndexLock=path.join(task.path,'.reverie','desktop','snapshots',randomUUID()+'.index.lock');
  const rootIndexLock=path.join(physicalRoot,'.reverie','desktop','snapshots',randomUUID()+'.index.lock');
  expect(rootIndexLock.length).toBeLessThan(260);
  expect(taskIndexLock.length).toBe(273);

  await writeFile(path.join(task.path,'b.txt'),'task long-path result\n');
  const result=await incorporateTask(root,task,id);
  expect(result.conflicts).toEqual([]);
  expect(result.files).toContain('b.txt');
  expect((await readFile(path.join(root,'b.txt'),'utf8'))).toBe('task long-path result\n');
  expect(await readFile(path.join(root,'.git','index'))).toEqual(sourceIndex);
  expect((await git('rev-parse','HEAD')).trim()).toBe(sourceHead);
  expect((await git('config','--get','core.longpaths')).trim()).toBe('false');
  expect((await git('rev-parse','--verify',result.afterRef)).trim()).toBe(result.afterRef);
},30000);

it('isolates a workspace below the Git root and preserves byte-only task changes',async()=>{
  const {root,git}=await fixture();await mkdir(path.join(root,'nested'));
  await writeFile(path.join(root,'nested','file.txt'),'first\r\nsecond\r\n');
  await git('add','.');await git('-c','user.name=Test','-c','user.email=test@local.invalid','commit','-m','nested');
  const id=randomUUID();const task=await isolateTask(path.join(root,'nested'),id);
  expect(await readFile(path.join(task.path,'nested','file.txt'),'utf8')).toBe('first\r\nsecond\r\n');
  await writeFile(path.join(task.path,'nested','file.txt'),'first\nsecond\n');
  const result=await incorporateTask(path.join(root,'nested'),task,id);
  expect(result.conflicts).toEqual([]);
  expect(result.files).toContain('nested/file.txt');
  expect(await readFile(path.join(root,'nested','file.txt'),'utf8')).toBe('first\nsecond\n');
},30000);

it('incorporates a linked-checkout task into its selected owner and preserves both indexes',async()=>{
  const {root,git}=await fixture();await mkdir(path.join(root,'nested'));
  await writeFile(path.join(root,'nested','file.txt'),'base\n');
  await git('add','.');await git('-c','user.name=Test','-c','user.email=test@local.invalid','commit','-m','nested');
  const linked=`${root}-linked`;await git('worktree','add','--detach',linked,'HEAD');
  const linkedGit=async(...args:string[])=>(await exec('git',['-C',linked,...args],{windowsHide:true})).stdout;
  await writeFile(path.join(root,'nested','file.txt'),'primary staged\n');await git('add','nested/file.txt');
  await writeFile(path.join(root,'nested','file.txt'),'primary unstaged\n');
  await writeFile(path.join(linked,'nested','file.txt'),'linked staged\n');await linkedGit('add','nested/file.txt');
  await writeFile(path.join(linked,'nested','file.txt'),'linked unstaged\n');
  const primaryIndex=await git('diff','--cached','--binary');const linkedIndex=await linkedGit('diff','--cached','--binary');
  const workspace=path.join(linked,'nested');const id=randomUUID();const task=await isolateTask(workspace,id);
  expect(await readFile(path.join(task.path,'nested','file.txt'),'utf8')).toBe('linked unstaged\n');
  await writeFile(path.join(task.path,'nested','file.txt'),'linked task result\n');
  const result=await incorporateTask(workspace,task,id);
  expect(result.conflicts).toEqual([]);
  expect(await readFile(path.join(linked,'nested','file.txt'),'utf8')).toBe('linked task result\n');
  expect(await readFile(path.join(root,'nested','file.txt'),'utf8')).toBe('primary unstaged\n');
  expect(await git('diff','--cached','--binary')).toBe(primaryIndex);
  expect(await linkedGit('diff','--cached','--binary')).toBe(linkedIndex);
},30000);
