import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {expect,it,vi} from 'vitest';

const source=readFileSync(new URL('./main.ts',import.meta.url),'utf8');
const start=source.indexOf('ipcMain.handle("core:request",');
const end=source.indexOf('ipcMain.handle("desktop:browser-panel",',start);
if(start<0 || end<0)throw new Error('Trusted core IPC handler could not be located.');
const body=stripTypeScriptTypes(source.slice(start,end));
function fixture(){
  const handlers=new Map<string,(event:unknown,action:string,payload:Record<string,unknown>)=>Promise<unknown>>();
  const executeCoreRequest=vi.fn(async()=>({type:'prompt.result'}));
  const resume=vi.fn(async()=>({type:'prompt.result',resumed:true}));
  const webContents={mainFrame:{}};
  new Function('ipcMain','bridge','mainWindow','assertCoreAction','normalizeCorePayload','executeCoreRequest','aioHost',body)(
    {handle:(name:string,handler:(event:unknown,action:string,payload:Record<string,unknown>)=>Promise<unknown>)=>handlers.set(name,handler)},
    {},{webContents},(action:string)=>action,(payload:unknown)=>payload,executeCoreRequest,{resume});
  return {call:(payload:Record<string,unknown>,event={sender:webContents,senderFrame:webContents.mainFrame})=>handlers.get('core:request')!(event,'resumePrompt',payload),resume,executeCoreRequest};
}
it('routes explicit AiO branch continuation through its scheduler wrapper at trusted IPC only',async()=>{
  const {call,resume,executeCoreRequest}=fixture();const payload={assistantId:'aio',sessionId:'aio-task-original',projectRoot:'owner'};
  await expect(call(payload)).resolves.toEqual({type:'prompt.result',resumed:true});
  expect(resume).toHaveBeenCalledWith(payload);expect(executeCoreRequest).not.toHaveBeenCalled();
});
it.each([{assistantId:'aio',sessionId:'aio-mainline'},{sessionId:'ordinary'}])('retains the generic continuation path for %j',async payload=>{
  const {call,resume,executeCoreRequest}=fixture();await call(payload);
  expect(resume).not.toHaveBeenCalled();expect(executeCoreRequest).toHaveBeenCalledWith('resumePrompt',payload);
});
it('rejects an untrusted frame before either continuation path',async()=>{
  const {call,resume,executeCoreRequest}=fixture();await expect(call({assistantId:'aio',sessionId:'aio-task-original'},{sender:{mainFrame:{}},senderFrame:{}})).rejects.toThrow(/trusted/);
  expect(resume).not.toHaveBeenCalled();expect(executeCoreRequest).not.toHaveBeenCalled();
});
