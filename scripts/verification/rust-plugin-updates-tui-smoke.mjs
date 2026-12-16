import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {pluginUpdateFixture,fileSha} from './rust-plugin-update-fixture.mjs';
import {observeTerminal} from './rust-connectors-tui-output.mjs';
import {startBridge} from './rust-bridge-client.mjs';

const [binary,destination]=process.argv.slice(2);assert(binary&&destination,'Supply frozen EXE and a new output directory.');
const fixture=await pluginUpdateFixture(destination,binary),require=createRequire(import.meta.url),checks=[];
const pty=require(path.resolve('ReverieCli-ui/node_modules/node-pty')),{Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display=new Terminal({allowProposedApi:true,cols:110,rows:30,scrollback:12000}),rendered=observeTerminal(display);let terminal,exit,output='',bridge;
const replies=display.onData(bytes=>terminal?.write(bytes));const save=(name,value)=>fs.writeFileSync(path.join(fixture.root,name),JSON.stringify(value,null,2)+'\n');
async function wait(predicate,label){const deadline=Date.now()+15000;while(Date.now()<deadline){if(await predicate())return;await delay(25);}throw Error(`Timed out: ${label}; exit=${JSON.stringify(exit)}`);}
async function command(text,expected){await wait(rendered.settled,'Settled input');terminal.write('\x15');await delay(50);const checkpoint=rendered.checkpoint();terminal.write(text+'\r');if(expected)await wait(()=>rendered.freshText(checkpoint).includes(expected),expected);return checkpoint;}
try{
  terminal=pty.spawn(fixture.executable,['--project',fixture.projectRoot,'--no-index'],{cwd:fixture.projectRoot,name:'xterm-256color',cols:110,rows:30,useConptyDll:true,env:{...process.env,...fixture.environment,REVERIE_APP_ROOT:fixture.appRoot}});
  terminal.onData(bytes=>{output+=bytes;rendered.write(bytes);});terminal.onExit(value=>{exit=value;});await wait(()=>rendered.screen().includes('Use /help for commands'),'Native terminal startup');
  await command(`/plugins auto-update ${fixture.pluginId} on`,'Plugin state updated:');
  fixture.commit('two');fixture.setHold(true);const activationPath=path.join(fixture.appRoot,'.reverie/extensions/installations/active.json'),beforeCancel=fs.readFileSync(activationPath);await command('/plugins refresh');await wait(()=>fixture.heldCount()>0,'Actual Git request waits at the loopback source');
  await command('/plugins stop','Plugin update checks cancelled');assert(fs.readFileSync(activationPath).equals(beforeCancel));checks.push('A real blocked Git refresh remains interactive; /plugins stop requests cancellation, the native final reply is rendered and activation bytes remain unchanged.');
  fixture.setHold(false);await command('/plugins refresh','Plugin update checks completed');await wait(()=>rendered.screen().includes('activated'),'Actual activated result');
  const activation=path.join(fixture.appRoot,'.reverie/extensions/installations/active.json'),committed=fs.readFileSync(activation),active=JSON.parse(committed).plugins[fixture.pluginId];fs.writeFileSync(path.join(fixture.root,'activation-after-activated.json'),committed);assert.notEqual(active.current,fixture.beforeSha);assert.equal(active.previous,fixture.beforeSha);checks.push('Explicit refresh activates the actual new Git revision, retains its prior version and preserves per-plugin status in scrollback.');
  await command('/plugins refresh','Plugin update checks completed');assert(rendered.screen().includes('unchanged'));const beforeInvalid=fs.readFileSync(activation),unchanged=JSON.parse(beforeInvalid);fs.writeFileSync(path.join(fixture.root,'activation-after-unchanged.json'),beforeInvalid);assert.deepEqual(unchanged.plugins,JSON.parse(committed).plugins);assert.deepEqual(unchanged.projects,JSON.parse(committed).projects);checks.push('The next real refresh reports unchanged and preserves all plugin and project activation state.');
  fixture.commit('invalid');await command('/plugins refresh','Plugin update checks completed');assert(rendered.screen().includes('failed'));fs.copyFileSync(activation,path.join(fixture.root,'activation-after-failed.json'));assert(fs.readFileSync(activation).equals(beforeInvalid));checks.push('A real malformed update reports failure while independent activation-file bytes retain the committed version.');
  await command(`/plugins auto-update ${fixture.pluginId} off`,'Plugin state updated:');const retained=fs.readFileSync(activation);assert.equal(JSON.parse(retained).plugins[fixture.pluginId].auto_update,false);await command('/quit');await wait(()=>exit,'Natural TUI exit');assert.equal(exit.exitCode,0);
  bridge=startBridge(fixture.executable,fixture.projectRoot,fixture.appRoot,fixture.environment);await bridge.ready;const inspected=await bridge.request('inspectPlugin',{pluginId:fixture.pluginId,projectRoot:fixture.projectRoot});assert.equal(inspected.type,'plugin.inspect');assert.equal(inspected.record.active_sha256,active.current);save('cold-inspection.json',inspected);await bridge.request('shutdown');bridge.child.stdin.end();assert.equal((await bridge.closed).code,0);bridge=undefined;assert(fs.readFileSync(activation).equals(retained));checks.push('Native restart retains the actual committed version and explicit auto-update preference without replay; TUI and SDK both exit naturally.');
  save('report.json',{passed:true,checks,executable:fixture.executable,sha256:fileSha(fixture.executable),exit,scope:'Actual Windows ConPTY and Git/Host update jobs; no OS keyboard/IME/DPI or final-release claim.'});console.log(JSON.stringify({passed:true,checks:checks.length,root:fixture.root}));
}catch(error){save('failed.json',{passed:false,error:String(error.stack||error),checks,exit});console.error(error);process.exitCode=1;}
finally{fixture.setHold(false);save('screen.json',{screen:rendered.screen(),viewport:rendered.viewport()});fs.writeFileSync(path.join(fixture.root,'terminal.txt'),output);replies.dispose();display.dispose();if(terminal&&!exit)terminal.kill();if(bridge&&bridge.child.exitCode===null)bridge.child.kill();await fixture.close();}
