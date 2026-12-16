import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {fixture,digest} from './opencode-frequency-fixture.mjs';
import {observeTerminal} from './rust-connectors-tui-output.mjs';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination]=process.argv.slice(2);assert(binary&&destination,'Supply a frozen EXE and a new evidence directory.');assert(!fs.existsSync(destination));
const executable=path.resolve(binary),f=await fixture(path.resolve(destination)),require=createRequire(import.meta.url),checks=[],secrets=['HEADERS_CANCEL_SECRET','HEADERS_SAVED_SECRET','HEADERS_FORBIDDEN_SECRET','HEADERS_INLINE_SECRET','HEADERS_ORIGINAL_SECRET'];
const config=JSON.parse(fs.readFileSync(f.configPath));config.opencode.custom_headers={'X-Stored':'HEADERS_ORIGINAL_SECRET'};config.codex={auth_mode:'none',custom_headers:{}};
config.models=[{model:'fresh-chat',profile_id:'headers-standard',model_display_name:'Headers Standard',provider:'openai-chat',base_url:f.origin+'/native/openai',api_key:'SYNTHETIC_STANDARD_KEY'}];
fs.writeFileSync(f.configPath,JSON.stringify(config,null,2));
const pty=require(path.resolve('ReverieCli-ui/node_modules/node-pty')),{Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display=new Terminal({allowProposedApi:true,cols:110,rows:30,scrollback:10000}),rendered=observeTerminal(display);let terminal,exit,output='',bridge;
const replies=display.onData(bytes=>terminal?.write(bytes)),save=(name,value)=>fs.writeFileSync(path.join(f.root,name),JSON.stringify(value,null,2)+'\n');
async function wait(predicate,label){const end=Date.now()+15000;while(Date.now()<end){if(f.state.failure)throw f.state.failure;if(await predicate())return;await delay(25);}throw Error(`Timed out: ${label}; exit=${JSON.stringify(exit)}`);}
async function command(text,expected){await wait(rendered.settled,'Settled input');terminal.write('\x15');await delay(50);const before=rendered.checkpoint();terminal.write(text+'\r');if(expected)await wait(()=>rendered.freshText(before).includes(expected),expected);return before;}
async function open(commandText){await command(commandText,'Custom request headers');await wait(()=>rendered.viewport().includes('Header-Name=value'),'Masked header input');}
async function review(text){terminal.write('\x1b[200~'+text+'\x1b[201~');await wait(rendered.settled,'Pasted secret input');for(const secret of secrets)assert(!output.includes(secret));terminal.write('\x1b[B\r');await wait(()=>rendered.viewport().includes('Review request headers'),'Explicit review');}
try{
  bridge=startBridge(executable,f.project,f.app,f.environment);await bridge.ready;
  const refreshed=await bridge.request('refreshModelSources',{source:'opencode'});assert.notEqual(refreshed.type,'error',JSON.stringify(refreshed));
  await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;
  terminal=pty.spawn(executable,['--project',f.project,'--no-index'],{cwd:f.project,name:'xterm-256color',cols:110,rows:30,useConptyDll:true,env:{...process.env,...f.environment,REVERIE_APP_ROOT:f.app}});
  terminal.onData(bytes=>{output+=bytes;rendered.write(bytes);});terminal.onExit(value=>{exit=value;});await wait(()=>rendered.screen().includes('Use /help for commands'),'TUI startup');
  const rawBeforeInline=fs.readFileSync(f.configPath);
  await command('/opencode headers X-Key=HEADERS_INLINE_SECRET','Use /opencode');assert(!output.includes('HEADERS_INLINE_SECRET'));assert(fs.readFileSync(f.configPath).equals(rawBeforeInline));checks.push('Misplaced inline values are masked before submission, rejected without writing, and never echoed by command errors.');
  await open('/opencode headers');const original=fs.readFileSync(f.configPath);terminal.write('\r');await wait(()=>!rendered.viewport().includes('Header-Name=value'),'Empty Enter cancels');assert(fs.readFileSync(f.configPath).equals(original));
  await open('/opencode headers');await review('X-Private=HEADERS_CANCEL_SECRET');terminal.write('\r');await wait(()=>!rendered.viewport().includes('Review request headers'),'Default review cancels');assert(fs.readFileSync(f.configPath).equals(original));checks.push('Secret header entry and its separate review both default to cancellation without changing raw configuration.');
  await open('/opencode headers');await review('Authorization=HEADERS_FORBIDDEN_SECRET');terminal.write('\x1b[B\r');await wait(()=>rendered.screen().includes('Invalid OpenCode setting: custom_headers'),'Actual protected-header rejection');assert(fs.readFileSync(f.configPath).equals(original));
  await open('/opencode headers');await review('X-Gui-Header=HEADERS_SAVED_SECRET\nX-Equal=a=b:c');terminal.write('\x1b[B\r');await wait(()=>rendered.screen().includes('Custom request headers saved.'),'Actual save');checks.push('Explicit confirmation reaches the native source validator; rejection preserves bytes and a valid object is saved.');
  const postsBeforeRefresh=f.traffic.filter(row=>row.method==='POST').length;await command('VERIFY_HEADERS_TUI_STALE','Refresh the OpenCode API catalog before using this source.');assert.equal(f.traffic.filter(row=>row.method==='POST').length,postsBeforeRefresh);
  await command('/opencode refresh','Choose model');assert(f.traffic.some(row=>row.method==='GET'&&row.headers['x-gui-header']==='HEADERS_SAVED_SECRET'&&row.headers['x-equal']==='a=b:c'));terminal.write('\x1b');await wait(()=>!rendered.viewport().includes('Choose model'),'Close model list without changing selection');checks.push('Changed header identity truthfully blocks stale-catalog execution without POST; explicit TUI refresh uses the saved headers before the next run.');
  await command('VERIFY_HEADERS_TUI_WIRE','VERIFIED_OK');assert(f.traffic.some(row=>row.method==='POST'&&row.headers['x-gui-header']==='HEADERS_SAVED_SECRET'&&row.headers['x-equal']==='a=b:c'));checks.push('A real TUI prompt sends the saved header to the actual loopback HTTP receiver.');
  await open('/model headers 1');await review('Authorization=HEADERS_SAVED_SECRET');terminal.write('\x1b[B\r');await wait(()=>JSON.parse(fs.readFileSync(f.configPath)).models[0].custom_headers?.Authorization==='HEADERS_SAVED_SECRET','Standard header save');
  await open('/codex headers');await review('X-Gui-Header=HEADERS_SAVED_SECRET');terminal.write('\x1b[B\r');await wait(()=>JSON.parse(fs.readFileSync(f.configPath)).codex.custom_headers?.['X-Gui-Header']==='HEADERS_SAVED_SECRET','Codex header save');
  await open('/codex headers');await review('{}');terminal.write('\x1b[B\r');await wait(()=>Object.keys(JSON.parse(fs.readFileSync(f.configPath)).codex.custom_headers).length===0,'Explicit Codex clear');checks.push('Stable-profile Standard editing uses its native contract; Codex object replacement and explicit clearing persist without applying named-source rules to Standard.');
  await command('/quit');await wait(()=>exit,'Natural terminal exit');assert.equal(exit.exitCode,0);
  bridge=startBridge(executable,f.project,f.app,f.environment);await bridge.ready;const listed=await bridge.request('listSessions',{}),sessions=listed.sessions.items;save('sessions.json',listed);assert(Array.isArray(sessions)&&sessions.length===1,JSON.stringify(listed));const sessionId=sessions[0].id;
  const session=(await bridge.request('getSession',{sessionId})).session;save('cold-session.json',session);for(const secret of secrets)assert(!JSON.stringify(session.messages).includes(secret));
  const result=await bridge.request('runPrompt',{sessionId,runId:'headers-cold-run',prompt:'VERIFY_HEADERS_TUI_COLD',noIndex:true});assert.notEqual(result.type,'error',JSON.stringify(result));assert.equal(f.traffic.filter(row=>row.method==='POST'&&row.headers['x-gui-header']==='HEADERS_SAVED_SECRET').length,2);
  await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;for(const secret of secrets)assert(!output.includes(secret));checks.push('A new SDK process restores the exact conversation header; values are absent from native message history and terminal scrollback, and both processes exit naturally.');
  save('report.json',{passed:true,checks,executable,executable_sha256:digest(fs.readFileSync(executable)),exit,scope:'Real Windows ConPTY/native SDK/configuration/loopback HTTP and restart only; no GUI, OS IME/DPI or final package claim.'});console.log(JSON.stringify({passed:true,checks:checks.length,root:f.root}));
}catch(error){save('failed.json',{passed:false,error:String(error.stack||error),checks,exit});console.error(error);process.exitCode=1;}
finally{save('screen.json',{screen:rendered.screen(),viewport:rendered.viewport()});fs.writeFileSync(path.join(f.root,'terminal.txt'),output);replies.dispose();display.dispose();if(terminal&&!exit)terminal.kill();if(bridge&&bridge.child.exitCode===null)bridge.child.kill();f.save();await f.close();}
