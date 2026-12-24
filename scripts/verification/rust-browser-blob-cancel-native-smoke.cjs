// Real private Electron download item and SDK stop. Two test-owned guests in one isolated session.
const { app, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const { createHash, randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");

const [compiled,binary,destination]=process.argv.slice(2,5).map(p=>path.resolve(p));
const mode=process.argv[5]??"stop", lateDelay=Number(process.argv[6]??"0");
assert(compiled&&binary&&destination&&["stop","page-change"].includes(mode)
  &&(lateDelay===0||mode==="stop"&&Number.isInteger(lateDelay)&&lateDelay>=120&&lateDelay<=200),
  "Usage: electron rust-browser-blob-cancel-native-smoke.cjs <compiled electron modules> <CLI> <evidence-directory> [stop|page-change] [synthetic-late-120-200-ms]");
const {CoreBridge}=require(path.join(compiled,"core-bridge.js"));
const {DesktopBrowser}=require(path.join(compiled,"desktop-browser.js"));
fs.mkdirSync(destination,{recursive:true});
const root=fs.mkdtempSync(path.join(destination,"blob-cancel-"+mode+"-"));
const project=path.join(root,"workspace"),data=path.join(root,"data"),temp=path.join(root,"tmp");
for(const dir of [project,path.join(data,".reverie"),temp])fs.mkdirSync(dir,{recursive:true});
const expectedSize=8*1024*1024;
app.setPath("userData",path.join(root,"user"));
app.disableHardwareAcceleration();
app.commandLine.appendSwitch("disable-background-networking");
app.commandLine.appendSwitch("no-proxy-server");
app.on("window-all-closed",()=>{});
process.env.NO_PROXY="localhost,127.0.0.1";
const digest=bytes=>createHash("sha256").update(bytes).digest("hex");
const report={mode,lateDelay,chromium:process.versions.chrome,cli:digest(fs.readFileSync(binary)),requests:[],planned:[],approvals:[],
  dispatches:[],cancelEvents:[],receipts:[],native:[],checks:[]};

let base,parent,peer,owner,core,browser,failure,tab,staged,downloadId,blob;
let finished, nativeItem, matchingDone, matchingDoneAt, peerDenied;
function respond(res,message){
  res.writeHead(200,{"Content-Type":"application/json"});
  res.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?"tool_calls":"stop"}]}));
}
async function model(req,res){
  let raw="";for await(const chunk of req){raw+=chunk;assert(raw.length<=262144);}
  const body=JSON.parse(raw);
  if(!body.tools?.length&&body.messages[1]?.content?.startsWith("Review the following tool calls.")){
    const review=JSON.parse(body.messages[1].content.split("\n\n").slice(1).join("\n\n"));
    assert(review.calls.every(call=>call.tool==="browser"||call.name==="browser"));
    return respond(res,{role:"assistant",content:JSON.stringify({reviews:review.calls.map(call=>({
      id:call.id,risk:"low",decision:"allow",reason:"Synthetic loopback fixture",concerns:[],
    })),batch_risk:"low"})});
  }
  assert(body.tools.some(tool=>tool.function.name==="browser"));
  const last=body.messages.at(-1);
  const result=last.role==="tool"?JSON.parse(last.content):undefined;
  if(result?.status==="pending_approval")return respond(res,{role:"assistant",content:"Awaiting fixture approval"});
  let action;
  switch(report.planned.length){
    case 0: action={action:"open",url:base+"/owner"}; break;
    case 1:
      assert.equal(result?.success,true,JSON.stringify(result));
      tab=result.data.result.tab.tab_id;
      action={action:"observe",tab_id:tab};
      break;
    case 2:{
      assert.equal(result?.success,true,JSON.stringify(result));
      const entry=result.data.result.observation.elements.find(e=>e.name==="Local blob");
      assert(entry);
      assert.equal(entry.origin,base);
      action={action:"download",target:result.data.target,element_id:entry.element_id,path:"our-export.bin"};
      break;
    }
    default:
      assert.equal(result?.success,false,JSON.stringify(result));
      assert.equal(result.data.delivery,"unknown");
      report.modelReceipt=result.data.delivery;
      return respond(res,{role:"assistant",content:"Export outcome unknown. Do not repeat."});
  }
  report.planned.push(action);
  return respond(res,{role:"assistant",content:null,tool_calls:[{id:"action-"+report.planned.length,
    type:"function",function:{name:"browser",arguments:JSON.stringify(action)}}]});
}
const server=http.createServer(async(req,res)=>{
  try{
    assert.equal(req.socket.remoteAddress,"127.0.0.1");
    if(req.url==="/v1/chat/completions"&&req.method==="POST")return await model(req,res);
    report.requests.push([req.method,req.url]);
    assert.equal(req.method,"GET");
    res.setHeader("Content-Type","text/html; charset=utf-8");
    res.setHeader("Cache-Control","no-store");
    if(req.url==="/owner")return res.end('<!doctype html><title>Fixture owner</title><a id="blob" download="server.bin">Local blob</a><script>'
      +'const bytes=new Uint8Array('+expectedSize+');bytes.fill(11);document.getElementById("blob").href=URL.createObjectURL(new Blob([bytes]));</script>');
    if(req.url==="/peer")return res.end('<!doctype html><title>Fixture sibling</title><p>Sibling view</p>');
    if(req.url==="/next")return res.end('<!doctype html><title>Next fixture page</title><p>New page</p>');
    res.writeHead(404).end();
  }catch(error){failure??=error;res.writeHead(500).end();}
});
async function until(test,label,timeout=5000){
  const end=Date.now()+timeout;
  while(!await test()){if(failure)throw failure;assert(Date.now()<end,label);await delay(20);}
}
function noPart(){
  return !fs.readdirSync(project).some(name=>name.endsWith(".bin")||name.endsWith(".part"))
    && !fs.readdirSync(temp).some(name=>name.startsWith("reverie-browser-"));
}
function stageIdentity(dirname){
  const stat=fs.statSync(dirname,{bigint:true});
  assert(stat.isDirectory());
  return [stat.dev.toString(),stat.ino.toString()];
}
async function simulateLateNativePart(dir,identity,temporary,since){
  await delay(lateDelay);
  assert.deepEqual(stageIdentity(dir),identity,"Do not create or write into a replaced staging directory");
  // Independent synthetic timing pulse, not a Chromium event. Never clobber
  // an item the actual Chromium worker may already own.
  const late=temporary+".crdownload";
  const data=Buffer.from("synthetic late native write");
  let owned=false;
  const wrote=Date.now()-since;
  try{
    try{fs.writeFileSync(late,data,{flag:"wx",mode:0o600});owned=true;}
    catch(error){if(error.code!=="EEXIST")throw error;}
    await delay(16);
    assert.deepEqual(stageIdentity(dir),identity);
    if(owned)assert.deepEqual(fs.readFileSync(late),data);
    report.lateActivity={afterNativeDoneMs:wrote,heldUntilMs:Date.now()-since,owned,
      identityUnchanged:true,syntheticBytes:owned?data.length:0};
  }finally{
    if(owned)fs.unlinkSync(late);
  }
}
function nativeProbe(event,item,guest){
  try{
    assert.equal(item.getURL(),blob);
    const row={belongsTo:guest===owner?"owner":guest===peer.webContents?"peer":"unknown",blocked:event.defaultPrevented,
      received:item.getReceivedBytes(),total:item.getTotalBytes()};
    report.native.push(row);
    if(guest===owner){
      assert.equal(event.defaultPrevented,false);
      assert(!nativeItem,"The original blob cannot be dispatched twice");
      assert(staged&&path.dirname(staged)===path.dirname(item.getSavePath()));
      assert(item.getSavePath().startsWith(staged+"."));
      assert(item.getSavePath().endsWith(".part"));
      assert.equal(item.getTotalBytes(),expectedSize);
      assert.equal(item.getState(),"progressing");
      // Electron provides the real DownloadItem. Pause this test-owned item
      // solely to avoid a scheduling race with completion of the local blob.
      nativeItem=item;
      const tempFile=item.getSavePath(),dir=path.dirname(tempFile);
      const original=stageIdentity(dir);
      item.once("done",(_event,state)=>{
        matchingDone=state;matchingDoneAt=Date.now();report.nativeDone=state;
        if(lateDelay)void simulateLateNativePart(dir,original,tempFile,matchingDoneAt).catch(error=>{failure??=error;});
      });
      item.pause();
      row.paused=item.isPaused();
      assert(row.paused);
      row.stagePart=true;
      row.stageTree=true;
      row.stageEntries=fs.readdirSync(path.dirname(staged)).length;
      row.activeMarker=fs.existsSync(item.getSavePath()+".active");
      assert.equal(row.activeMarker,true);
    }else{
      assert.equal(guest,peer.webContents);
      assert.equal(event.defaultPrevented,true,"Sibling cannot use the owner's pending approval");
      assert.equal(item.getSavePath(),"");
      assert.equal(peerDenied,undefined,"Peer fixture must try only once");
      peerDenied=true;
    }
  }catch(error){failure??=error;}
}
async function run(){
  await new Promise((resolve,reject)=>{server.once("error",reject);server.listen(0,"127.0.0.1",resolve);});
  base="http://127.0.0.1:"+server.address().port;
  fs.writeFileSync(path.join(data,".reverie","config.json"),JSON.stringify({
    models:[{model:"fixture",provider:"openai-chat",base_url:base+"/v1",api_key:"loopback"}],
    mode:"reverie",browser_profile:"ephemeral",auto_index:false,stream_responses:false,api_max_retries:0,
    security:{permission_level:"full_control",permission_mode:"strict"},
  }));
  parent=new BrowserWindow({show:false,width:740,height:450,webPreferences:{sandbox:true,contextIsolation:true}});
  const log=()=>{};
  core=new CoreBridge(project,data,binary,()=>{},{settingsPath:path.join(root,"desktop-settings.json"),tempRoot:temp,discoveryRoots:[data],log});
  browser=new DesktopBrowser(parent,core,log);
  await core.request("initialize",{deferPayloads:true});
  const sessionId=(await core.request("createSession",{name:"Local blob cancellation fixture"})).session.id, runId=randomUUID();
  await browser.prepare(project,runId);
  const onBrowser=core.onBrowserEvent, send=core.request.bind(core);
  core.onBrowserEvent=event=>{
    if(event.type==="browser.request"){
      report.dispatches.push(event.action.action);
      if(event.action.action==="download"){downloadId=event.request_id;staged=event.action.path;}
    }
    if(event.type==="browser.cancel"&&event.request_id===downloadId)report.cancelEvents.push(event.delivery);
    return onBrowser(event);
  };
  core.request=(verb,payload,...rest)=>{
    if(verb==="completeBrowserRequest"&&payload.completion.request_id===downloadId)report.receipts.push(payload.completion.outcome);
    return send(verb,payload,...rest);
  };
  const queued=[],ids=new Set();
  const running=core.request("runPrompt",{sessionId,runId,prompt:"Read the synthetic loopback blob, not any other file or origin.",noIndex:true},m=>{
    if(m.event?.type==="approval.request")queued.push(m.event);
  });
  running.then(response=>{finished=response.result;},error=>{failure??=error;});
  for(const [index,kind] of ["open","observe","download"].entries()){
    await until(()=>queued.length,"Missing explicit "+kind+" approval",20000);
    const approval=queued.shift(),action=report.planned[index];
    assert.equal(approval.tool,"browser");
    assert.deepEqual(approval.arguments,action);
    assert.equal(action.action,kind);
    assert.equal(path.toNamespacedPath(path.resolve(approval.execution_root)),path.toNamespacedPath(project));
    assert(!ids.has(approval.approval_id));
    ids.add(approval.approval_id);
    assert(approval.scopes.includes("once"));
    if(kind==="download"){
      assert(noPart(),"No path or stage should exist before download approval");
      owner=parent.contentView.children[0].webContents;
      assert.equal(owner.getURL(),base+"/owner");
      blob=await owner.executeJavaScript("document.getElementById('blob').href");
      assert(blob.startsWith("blob:"+base+"/"));
      peer=new BrowserWindow({show:false,webPreferences:{session:owner.session,sandbox:true,contextIsolation:true}});
      await peer.loadURL(base+"/peer");
      assert.notEqual(owner.id,peer.webContents.id);
      assert.equal(owner.session,peer.webContents.session);
      owner.session.on("will-download",nativeProbe);
    }
    report.approvals.push({action:kind,scope:"once"});
    await core.request("resolveApproval",{sessionId,approvalId:approval.approval_id,decision:"once"});
  }
  await until(()=>nativeItem?.isPaused(),"No approved native Blob DownloadItem",15000);
  assert.equal(path.dirname(path.dirname(staged)),temp);
  assert.match(path.basename(path.dirname(staged)),/^reverie-browser-/);
  assert(fs.existsSync(path.dirname(staged)));
  assert(!fs.existsSync(path.join(project,"our-export.bin")));
  assert.equal(matchingDone,undefined);
  peer.webContents.downloadURL(blob); // Synthetic negative control: exact same URL, wrong guest.
  await until(()=>peerDenied,"No rejected native Blob event from same-session sibling");
  assert(nativeItem.isPaused());
  assert.equal(matchingDone,undefined);
  assert.equal(finished,undefined);
  const time=Date.now();
  report.timeline=[];
  function track(){
    const dirs=fs.readdirSync(temp).filter(n=>n.startsWith("reverie-browser-"));
    const files=dirs.flatMap(n=>{
      try{return fs.readdirSync(path.join(temp,n));}catch{return [];}
    }).map(n=>n.endsWith(".active")?"active":n.endsWith(".part")?"part":n);
    const state={dirs:dirs.length,files,done:matchingDone??null,finished:!!finished,cancel:report.cancelEvents.length};
    if(JSON.stringify(state)!==JSON.stringify(report.timeline.at(-1)?.state))report.timeline.push({ms:Date.now()-time,state});
    return matchingDone&&finished&&report.receipts.length&&(!lateDelay||report.lateActivity)&&noPart();
  }
  track();
  if(mode==="stop"){
    const stop=await core.request("stopPrompt",{sessionId,runId});
    assert.equal(stop.state,"stopping");
    assert.equal(stop.run_id,runId);
  }else{
    await owner.loadURL(base+"/next");
  }
  await until(track,"Undelivered native cancel or leftover temporary file",10000);
  if(failure)throw failure;
  assert.equal(matchingDone,"cancelled");
  if(lateDelay){
    assert(report.lateActivity.owned,"Expected a separately controlled, non-overlapping late write");
    assert(report.lateActivity.afterNativeDoneMs>=lateDelay-5);
    assert.equal(report.lateActivity.identityUnchanged,true);
  }
  report.done=matchingDone;
  report.nativeCancelMs=matchingDoneAt-time;
  report.cleanupAndFinishMs=Date.now()-time;
  report.temporaryRemainder=fs.readdirSync(temp).filter(n=>n.startsWith("reverie-browser-"));
  assert.deepEqual(report.temporaryRemainder,[]);
  assert.deepEqual(report.cancelEvents,mode==="stop"?["unknown"]:[]);
  if(mode==="page-change"){
    assert.equal(report.modelReceipt,"unknown");
    assert.equal(finished.output_text,"Export outcome unknown. Do not repeat.");
  }
  assert.deepEqual(report.receipts,[{status:"failed",delivery:"unknown"}]);
  assert.deepEqual(report.dispatches,["open","observe","download"]);
  const visits=[["GET","/owner"],["GET","/peer"]];
  if(mode==="page-change")visits.push(["GET","/next"]);
  assert.deepEqual(report.requests,visits);
  assert.equal(queued.length,0);
  assert.equal(report.planned.length,3);
  assert.equal(peer.webContents.getURL(),base+"/peer");
  assert.equal(owner.getURL(),base+(mode==="stop"?"/owner":"/next"));
  assert(!parent.isVisible()&&!peer.isVisible());
  report.checks.push("Only the approved guest acquired the private native transfer; equal Blob URL in sibling was prevented",
    (mode==="stop"?"Explicit SDK stop":"Same-guest navigation")+" cancelled the paused native item: unknown, no output or private stage",
    "No additional transfers, automatic replay, or external requests");
  owner.session.off("will-download",nativeProbe);
  browser.finish(runId,mode==="stop");
}
const timer=setTimeout(()=>{console.error(root,"Timed out");app.exit(1);},75000);
app.whenReady().then(async()=>{
  try{await run();report.passed=true;}
  catch(error){report.passed=false;report.error=String((failure||error).stack||error);}
  finally{
    if(owner&&!owner.isDestroyed())owner.session.off("will-download",nativeProbe);
    await core?.stop("Stop the synthetic browser fixture",true,true);
    if(peer&&!peer.isDestroyed())peer.destroy();
    if(parent&&!parent.isDestroyed())parent.destroy();
    server.closeAllConnections();
    server.close();
    fs.writeFileSync(path.join(root,"report.json"),JSON.stringify(report,null,2));
    console.log(JSON.stringify({root,...report}));
    clearTimeout(timer);
    app.exit(report.passed?0:1);
  }
});
