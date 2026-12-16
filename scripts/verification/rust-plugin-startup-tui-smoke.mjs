import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {pluginUpdateFixture,fileSha} from './rust-plugin-update-fixture.mjs';
import {observeTerminal} from './rust-connectors-tui-output.mjs';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination]=process.argv.slice(2);assert(binary&&destination,'Supply frozen EXE and a new output directory.');
const fixture=await pluginUpdateFixture(destination,binary),require=createRequire(import.meta.url),checks=[],processes=[];
const pty=require(path.resolve('ReverieCli-ui/node_modules/node-pty')),{Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
let terminal,display,rendered,replies,exit,output='',bridge;
const save=(name,value)=>fs.writeFileSync(path.join(fixture.root,name),JSON.stringify(value,null,2)+'\n');
async function wait(predicate,label){const deadline=Date.now()+15000;while(Date.now()<deadline){if(await predicate())return;await delay(25);}throw Error(`Timed out: ${label}; exit=${JSON.stringify(exit)}`);}
async function command(text,expected){await wait(rendered.settled,'Settled input');terminal.write('\x15');await delay(50);const checkpoint=rendered.checkpoint();terminal.write(text+'\r');if(expected)await wait(()=>rendered.freshText(checkpoint).includes(expected),expected);}
async function launch(){
  output='';exit=undefined;display=new Terminal({allowProposedApi:true,cols:110,rows:30,scrollback:12000});rendered=observeTerminal(display);
  replies=display.onData(bytes=>terminal?.write(bytes));
  terminal=pty.spawn(fixture.executable,['--project',fixture.projectRoot,'--no-index'],{cwd:fixture.projectRoot,name:'xterm-256color',cols:110,rows:30,useConptyDll:true,env:{...process.env,...fixture.environment,REVERIE_APP_ROOT:fixture.appRoot}});
  processes.push({pid:terminal.pid,started_at:new Date().toISOString()});terminal.onData(bytes=>{output+=bytes;rendered.write(bytes);});terminal.onExit(value=>{exit=value;Object.assign(processes.at(-1),{exit,ended_at:new Date().toISOString()});});
  await wait(()=>rendered.screen().includes('Use /help for commands'),'Native terminal startup');
}
async function close(name){await command('/quit');await wait(()=>exit,'Natural terminal exit');assert.equal(exit.exitCode,0);save(name+'-screen.json',{screen:rendered.screen(),viewport:rendered.viewport()});fs.writeFileSync(path.join(fixture.root,name+'-terminal.txt'),output);replies.dispose();display.dispose();terminal=undefined;}
try{
  bridge=startBridge(fixture.executable,fixture.projectRoot,fixture.appRoot,fixture.environment);await bridge.ready;
  const enabled=await bridge.request('setPluginAutoUpdate',{pluginId:fixture.pluginId,auto_update:true});assert.notEqual(enabled.type,'error',JSON.stringify(enabled));
  await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;
  const activation=path.join(fixture.appRoot,'.reverie/extensions/installations/active.json'),original=fs.readFileSync(activation);
  fixture.commit('two');fixture.setHold(true);await launch();
  await wait(()=>fixture.heldCount()>0,'Automatic startup reaches actual held Git request without /plugins refresh');
  await wait(()=>rendered.screen().includes('/plugins stop'),'Automatic startup cancellation entry is rendered');
  assert(rendered.screen().includes('/plugins stop'));checks.push('Native TUI startup starts the real Host update job and presents its cancellation entry without a manual refresh.');
  await command('/plugins stop','Plugin update checks cancelled');assert(fs.readFileSync(activation).equals(original));checks.push('Stop waits for the actual automatic terminal result; cancelled startup preserves exact activation bytes.');
  fixture.setHold(false);await command('/plugins refresh','Plugin update checks completed');
  const updated=JSON.parse(fs.readFileSync(activation)),second=updated.plugins[fixture.pluginId].current;assert.notEqual(second,fixture.beforeSha);assert.equal(updated.plugins[fixture.pluginId].previous,fixture.beforeSha);
  checks.push('Manual refresh after automatic cancellation commits the new revision and keeps its prior revision.');await close('cancelled-then-manual');
  fixture.commit('three');await launch();await wait(()=>rendered.screen().includes('Plugin update checks completed'),'Cold TUI automatic terminal result');
  const third=JSON.parse(fs.readFileSync(activation));assert.notEqual(third.plugins[fixture.pluginId].current,second);assert.equal(third.plugins[fixture.pluginId].previous,second);assert(rendered.screen().includes('activated'));
  const requestCount=fixture.audit.requests.length;await command('/plugins list','Plugins:');await delay(250);assert.equal(fixture.audit.requests.length,requestCount);checks.push('Cold TUI startup checks once, renders the real activated result, and ordinary list does not trigger another check.');
  await command('/plugins refresh','Plugin update checks completed');assert(rendered.screen().includes('unchanged'));await close('cold-start');
  checks.push('Explicit refresh remains available after startup, reports unchanged, and both TUI processes exit naturally.');
  save('report.json',{passed:true,checks,executable:fixture.executable,sha256:fileSha(fixture.executable),processes,scope:'Actual Windows ConPTY and loopback Git/Host jobs; no real OS input/IME/DPI or final release claim.'});console.log(JSON.stringify({passed:true,checks:checks.length,root:fixture.root}));
}catch(error){save('failed.json',{passed:false,error:String(error.stack||error),checks,processes});console.error(error);process.exitCode=1;}
finally{fixture.setHold(false);if(rendered){save('last-screen.json',{screen:rendered.screen(),viewport:rendered.viewport()});fs.writeFileSync(path.join(fixture.root,'last-terminal.txt'),output);}replies?.dispose();display?.dispose();if(terminal&&!exit)terminal.kill();if(bridge&&bridge.child.exitCode===null)bridge.child.kill();await fixture.close();}
