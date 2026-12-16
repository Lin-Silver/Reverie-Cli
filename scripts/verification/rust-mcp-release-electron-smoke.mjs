import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {createConnectorFixture} from './rust-connector-fixture.mjs';

const [exeArg,outputArg]=process.argv.slice(2);assert(exeArg&&outputArg);
const repository=process.cwd(),uiRoot=path.join(repository,'ReverieCli-ui'),require=createRequire(import.meta.url);
const executable=path.resolve(exeArg),directory=path.resolve(outputArg);assert(!fs.existsSync(directory),'Preserve earlier evidence');
const hash=()=>createHash('sha256').update(fs.readFileSync(executable)).digest('hex');
const kernel={executable,sha256:hash(),size:fs.statSync(executable).size};
fs.mkdirSync(directory,{recursive:true});const fixture=await createConnectorFixture(repository,directory),runtimeRoot=path.join(directory,'desktop-runtime');fs.mkdirSync(runtimeRoot);
fs.writeFileSync(path.join(runtimeRoot,'desktop-settings.json'),JSON.stringify({projectRoot:fixture.projectRoot,coreAppRoot:fixture.appRoot,ui:{language:'zh-CN',startupMode:'gui',uiVariant:'classic',classicTheme:'dark'}}));
const config=path.join(directory,'probe-config.json');fs.writeFileSync(config,JSON.stringify({uiRoot,runtimeRoot,projectRoot:fixture.projectRoot,appRoot:fixture.appRoot,stdio:fixture.stdio,secrets:fixture.secrets,outputRoot:directory,kernel}));
let child,timer;
try{
  child=spawn(require(path.join(uiRoot,'node_modules/electron')),[path.join(repository,'scripts/verification/rust-mcp-release-electron-probe.cjs'),config],{cwd:uiRoot,windowsHide:false,env:{...process.env,ELECTRON_RUN_AS_NODE:undefined,CARGO_TARGET_DIR:path.dirname(path.dirname(executable)),NO_PROXY:'127.0.0.1,localhost'},stdio:['ignore','pipe','pipe']});
  let output='';child.stdout.on('data',bytes=>output+=bytes);child.stderr.on('data',bytes=>output+=bytes);timer=setTimeout(()=>child.kill(),120000);
  const code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('exit',resolve);});fs.writeFileSync(path.join(directory,'electron.log'),output);fixture.assertHealthy();
  const reportFile=path.join(directory,'report.json');assert(code===0&&fs.existsSync(reportFile),fs.existsSync(path.join(directory,'failure.json'))?fs.readFileSync(path.join(directory,'failure.json'),'utf8'):output.slice(-2200));const report=JSON.parse(fs.readFileSync(reportFile,'utf8'));assert(report.passed);assert.equal(hash(),kernel.sha256);assert.equal(fixture.stats.registrations,0);assert.equal(fixture.stats.exchanges,0);
  console.log(JSON.stringify({passed:true,checks:report.checks.length,report:path.join(directory,'report.json')}));
}finally{clearTimeout(timer);if(child?.exitCode===null)child.kill();await fixture.close();}
