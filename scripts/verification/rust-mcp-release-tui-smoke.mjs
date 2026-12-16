import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import {createRequire} from 'node:module';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';
import {createConnectorFixture} from './rust-connector-fixture.mjs';
import {observeTerminal} from './rust-connectors-tui-output.mjs';

const repository=process.cwd(),require=createRequire(import.meta.url);
const pty=require(path.join(repository,'ReverieCli-ui/node_modules/node-pty')),{Terminal}=require(path.join(repository,'ReverieCli-ui/node_modules/@xterm/headless'));
const [exeArg,outputArg]=process.argv.slice(2);assert(exeArg&&outputArg);
const executable=path.resolve(exeArg),directory=path.resolve(outputArg);assert(!fs.existsSync(directory),'Preserve earlier evidence');
const hash=()=>crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex');
const kernel={executable,size:fs.statSync(executable).size,sha256:hash()};
fs.mkdirSync(directory,{recursive:true});const fixture=await createConnectorFixture(repository,directory);
const display=new Terminal({allowProposedApi:true,cols:110,rows:30,scrollback:4000}),rendered=observeTerminal(display),checks=[];
let bridge,terminal,exit,output='',failure;
const screen=rendered.screen,viewport=rendered.viewport,replies=display.onData(bytes=>terminal?.write(bytes));
async function wait(condition,label){const deadline=Date.now()+15000;while(Date.now()<deadline){if(await condition())return;await delay(25);}throw new Error(`Timed out: ${label}; exit=${JSON.stringify(exit)}`);}
async function submit(command,label){await wait(rendered.settled,'settled output');terminal.write('\x15');await delay(60);await wait(rendered.settled,'cleared input');const checkpoint=rendered.checkpoint();terminal.write(command+'\r');if(label)await wait(()=>rendered.freshText(checkpoint).includes(label),label);return checkpoint;}
async function server(){return(await bridge.request('listMcp',{projectRoot:fixture.projectRoot})).servers.find(item=>item.name==='stdio-fixture');}
function privateOutput(){for(const secret of fixture.secrets)assert(!output.includes(secret),'Fixture secret appeared in terminal output');}
try{
  bridge=startBridge(executable,fixture.projectRoot,fixture.appRoot);await bridge.ready;await bridge.request('initialize',{projectRoot:fixture.projectRoot});
  terminal=pty.spawn(executable,['--project',fixture.projectRoot,'--no-index'],{cwd:fixture.projectRoot,name:'xterm-256color',cols:110,rows:30,env:{...process.env,REVERIE_APP_ROOT:fixture.appRoot,NO_PROXY:'127.0.0.1,localhost'}});
  terminal.onData(bytes=>{output+=bytes;rendered.write(bytes);});terminal.onExit(value=>{exit=value;});await wait(()=>screen().includes('Use /help for commands'),'TUI startup');
  const help=await submit('/help','/mcp');await wait(rendered.settled,'help output');assert(!rendered.freshText(help).includes('/connectors'),'Deferred Connector account entry is exposed in /help');
  for(const command of ['/connectors list','/connector list']){await submit(command);await delay(120);await wait(rendered.settled,'rejected command');assert(viewport().includes('Unknown command. Use /help.')&&viewport().split('\n').some(line=>line.trim()===command),'Deferred command must be rejected and retained for editing');}
  checks.push('Deferred Connector command aliases and help entries are unavailable');
  await submit('/mcp list');await wait(()=>screen().includes('invalid-fixture')&&screen().includes('disabled-fixture'),'complete MCP list');assert(!fs.existsSync(fixture.auditFile));privateOutput();
  checks.push('Ordinary MCP lists disabled and invalid configurations without starting untrusted processes');
  await submit('/mcp trust manual:stdio-fixture','Confirm this inspected operation');terminal.write('\r');await wait(()=>!viewport().includes('Confirm this inspected operation'),'default cancellation');assert.equal((await server()).trust,false);
  await submit('/mcp trust manual:stdio-fixture','Confirm this inspected operation');terminal.write('\x1b[B\r');await wait(async()=>(await server()).trust,'explicit fingerprint trust');await wait(()=>!viewport().includes('Confirm this inspected operation'),'trust panel closed');
  await submit('/mcp refresh','fixture-prompt');assert(fs.readFileSync(fixture.auditFile,'utf8').includes('initialize'));privateOutput();
  assert(!output.includes('/connectors stop'),'Ordinary MCP still advertises a deferred stop command');
  checks.push('Default cancellation, explicit trust and actual stdio capability discovery remain functional');
  await submit('/mcp resource manual:stdio-fixture fixture://note','fixture resource');const argumentsFile=path.join(fixture.projectRoot,'prompt.json');fs.writeFileSync(argumentsFile,JSON.stringify({name:'Reverie😀'}));await submit(`/mcp prompt manual:stdio-fixture fixture-prompt "${argumentsFile.replaceAll('\\','/')}"`,'Hello Reverie😀');privateOutput();
  checks.push('Resource reads and Unicode prompt arguments use the real native host');
  await submit('/mcp disable manual:stdio-fixture');await wait(async()=>!(await server()).enabled,'disabled state');
  await submit('/quit');await wait(()=>exit!==undefined,'normal exit');assert.equal(exit.exitCode,0);await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);
  bridge=startBridge(executable,fixture.projectRoot,fixture.appRoot);await bridge.ready;await bridge.request('initialize',{projectRoot:fixture.projectRoot});const restored=await server();assert.equal(restored.enabled,false);assert.equal(restored.trust,true);await bridge.request('shutdown');assert.equal((await bridge.closed).code,0);
  checks.push('Trust and disabled configuration survive native host restart');
  fixture.assertHealthy();assert.equal(fixture.stats.registrations,0);assert.equal(fixture.stats.exchanges,0);assert.equal(hash(),kernel.sha256);privateOutput();
  fs.writeFileSync(path.join(directory,'report.json'),JSON.stringify({schema:'reverie.mcp-release-tui.v1',passed:true,verified_at:new Date().toISOString(),kernel,checks,scope:'Real Rust TUI/ConPTY and ordinary local MCP only; sampling/elicitation, external services and final packages require separate evidence.'},null,2)+'\n');console.log(JSON.stringify({passed:true,checks:checks.length,report:path.join(directory,'report.json')}));
}catch(error){failure=error;fs.writeFileSync(path.join(directory,'failure.json'),JSON.stringify({passed:false,error:String(error.stack||error),kernel,checks,exit},null,2)+'\n');console.error(error);}
finally{fs.writeFileSync(path.join(directory,'terminal.txt'),output);fs.writeFileSync(path.join(directory,'screen.txt'),screen());replies.dispose();display.dispose();if(terminal&&!exit)terminal.kill();if(bridge&&bridge.child.exitCode===null)bridge.child.kill();await fixture.close();}
process.exit(failure?1:0);
