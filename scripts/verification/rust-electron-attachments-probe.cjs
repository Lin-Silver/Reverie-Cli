const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict'), fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {execFile} = require('node:child_process');
const {DatabaseSync} = require('node:sqlite');
const options = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')), checks = [], errors = [], pickerSteps = [];
app.setName('Reverie native attachment verification');
fs.mkdirSync(path.join(options.runtimeRoot, 'user-data'), {recursive: true});
app.setPath('userData', path.join(options.runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = options.runtimeRoot;
process.argv = [process.execPath, options.uiRoot, '--gui', '--project', options.projectRoot];
let seedExecutionAttachment = false, managedAttachmentRoot;
const isolation = require(path.join(options.uiRoot, 'dist-electron/task-isolation.js'));
const isolateTask = isolation.isolateTask;
isolation.isolateTask = async (...args) => {
  const task = await isolateTask(...args);
  if (seedExecutionAttachment) {
    assert.equal(args[0], options.projectRoot);
    const target = path.join(task.path, options.sharedAttachmentPath);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.writeFileSync(target, Buffer.from(options.executionAttachmentBase64, 'base64'));
    managedAttachmentRoot = task.path; seedExecutionAttachment = false;
  }
  return task;
};
require(path.join(options.uiRoot, 'dist-electron/main.js'));
let win, dbPath;
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
const request = (action, payload = {}) => evaluate(`window.reverie.request(${JSON.stringify(action)},${JSON.stringify({projectRoot: options.projectRoot, ...payload})})`);
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
async function wait(expression, label) {
  for (let count = 0; count < 600; count++) { if (await evaluate(expression)) return; await delay(40); }
  throw new Error(`${label}: ${await evaluate('document.body.innerText.slice(-1800)')}`);
}
async function capture(name) { fs.writeFileSync(path.join(options.outputRoot, name), (await win.webContents.capturePage()).toPNG()); }
function raw(id) {
  const db = new DatabaseSync(path.toNamespacedPath(dbPath), {readOnly: true});
  try {
    db.exec('BEGIN');
    const conversation = {...db.prepare('SELECT id,name,metadata,revision,message_count FROM conversations WHERE id=?').get(id)};
    const records = db.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => ({...row}));
    const configurations = db.prepare('SELECT revision,payload,created_at FROM configuration_versions WHERE session_id=? ORDER BY revision').all(id).map(row => ({...row}));
    const tasks = db.prepare('SELECT id,configuration_revision,configuration,execution_root,state,revision,result,request FROM task_runs WHERE session_id=? ORDER BY created_at,id').all(id).map(row => ({...row}));
    db.exec('COMMIT'); return {conversation, records, configurations, tasks};
  } finally { db.close(); }
}
const users = state => state.records.map(row => JSON.parse(row.payload)).filter(message => message.role === 'user');
function noInlineMedia(state) { const saved = JSON.stringify(state); assert(!saved.includes(options.imageBase64)); assert(!saved.includes('data:image/')); }
function providerUser(record, text, count) {
  assert.equal(record.path, options.expectedPath); assert.equal(record.body.model, options.expectedModel);
  const messages = record.body.messages.filter(message => message.role === 'user'); assert.equal(messages.length, count);
  const current = messages.at(-1), parts = Array.isArray(current.content) ? current.content : [{type: 'text', text: current.content}];
  assert(parts.filter(part => part.type === 'text').map(part => part.text).join('\n').includes(text));
  const images = parts.filter(part => part.type === 'image_url'); assert.equal(images.length, 1);
  const data = /^data:image\/png;base64,(.+)$/.exec(images[0].image_url.url); assert(data, 'The selected image must reach the actual Provider request.');
  assert.equal(digest(Buffer.from(data[1], 'base64')), options.imageSha256);
}
function providerDistinctRootImages(record, count, messageIndex = -1) {
  assert.equal(record.path, options.expectedPath); assert.equal(record.body.model, options.expectedModel);
  const messages = record.body.messages.filter(message => message.role === 'user'); assert.equal(messages.length, count);
  const current = messages.at(messageIndex), parts = Array.isArray(current.content) ? current.content : [{type: 'text', text: current.content}];
  const hashes = parts.filter(part => part.type === 'image_url').map(part => {
    const data = /^data:image\/png;base64,(.+)$/.exec(part.image_url.url); assert(data, 'Both project and isolated-root images must reach the actual Provider request.');
    return digest(Buffer.from(data[1], 'base64'));
  });
  assert.deepEqual(hashes, [options.executionAttachmentSha256, options.projectAttachmentSha256]);
  return hashes;
}

// Windows UI Automation operates only on this Electron process's owned common
// dialog. It does not replace dialog.showOpenDialog or type into other windows.
const helper = path.join(options.outputRoot, 'select-owned-file.ps1');
fs.writeFileSync(helper, '\ufeff' + String.raw`param([int]$OwnerProcessId,[string]$FixturePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class AttachmentPickerNative {
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool IsChild(IntPtr parent, IntPtr child);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent, int id);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr hWnd);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder text, int length);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int length);
  [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr SetText(IntPtr hWnd, uint message, UIntPtr wParam, string text, uint flags, uint timeout, out UIntPtr result);
  [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr GetText(IntPtr hWnd, uint message, UIntPtr wParam, StringBuilder text, uint flags, uint timeout, out UIntPtr result);
  [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", SetLastError=true)] public static extern IntPtr Click(IntPtr hWnd, uint message, UIntPtr wParam, IntPtr lParam, uint flags, uint timeout, out UIntPtr result);
}
'@
$element=[System.Windows.Automation.AutomationElement]
$scope=[System.Windows.Automation.TreeScope]
$condition=New-Object System.Windows.Automation.AndCondition -ArgumentList @(
  (New-Object System.Windows.Automation.PropertyCondition($element::ProcessIdProperty,$OwnerProcessId)),
  (New-Object System.Windows.Automation.PropertyCondition($element::ClassNameProperty,'#32770')))
$deadline=[DateTime]::UtcNow.AddSeconds(25)
$dialog=$null
while([DateTime]::UtcNow -lt $deadline){
  $matches=$element::RootElement.FindAll($scope::Children,$condition)
  if($matches.Count -gt 1){throw 'Multiple owned common dialogs; refusing an ambiguous picker.'}
  if($matches.Count -eq 1){$dialog=$matches.Item(0);break}
  Start-Sleep -Milliseconds 100
}
if($null -eq $dialog){throw 'The actual owned Windows file picker was not found; picker acceptance remains unverified.'}
$editClass=New-Object System.Windows.Automation.PropertyCondition($element::ClassNameProperty,'Edit')
$field=$null
foreach($id in @('1148','FileNameControlHost')){
  $hostCondition=New-Object System.Windows.Automation.PropertyCondition($element::AutomationIdProperty,$id)
  $hostElement=$dialog.FindFirst($scope::Descendants,$hostCondition)
  if($null -ne $hostElement){
    if($hostElement.Current.ClassName -eq 'Edit'){$field=$hostElement}
    else{$field=$hostElement.FindFirst($scope::Descendants,$editClass)}
    if($null -ne $field){break}
  }
}
if($null -eq $field){
  $controls=$dialog.FindAll($scope::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
  $tree=@();for($index=0;$index -lt $controls.Count;$index++){$item=$controls.Item($index);$tree+=@{id=$item.Current.AutomationId;class_name=$item.Current.ClassName;control_type=$item.Current.ControlType.ProgrammaticName}}
  @{process_id=$dialog.Current.ProcessId;title=$dialog.Current.Name;controls=$tree}|ConvertTo-Json -Compress -Depth 4
  throw 'The owned picker filename field could not be identified safely.'
}
$openCondition=New-Object System.Windows.Automation.PropertyCondition($element::AutomationIdProperty,'1')
$open=$dialog.FindFirst($scope::Descendants,$openCondition)
if($null -eq $open){throw 'The owned picker Open button was not found.'}
$dialogHandle=[IntPtr]$dialog.Current.NativeWindowHandle
$fieldHandle=[IntPtr]$field.Current.NativeWindowHandle
$openHandle=[AttachmentPickerNative]::GetDlgItem($dialogHandle,1)
function Assert-Owned([IntPtr]$Handle,[string]$Class,[int]$Id){
  [uint32]$nativeOwner=0;$nativeThread=[AttachmentPickerNative]::GetWindowThreadProcessId($Handle,[ref]$nativeOwner);$visible=[AttachmentPickerNative]::IsWindowVisible($Handle)
  if($nativeOwner -ne $OwnerProcessId -or -not $visible){throw "The native picker control failed PID/visibility verification (hwnd=$Handle owner=$nativeOwner thread=$nativeThread visible=$visible expected=$OwnerProcessId class=$Class id=$Id)."}
  $nativeClass=New-Object System.Text.StringBuilder 256;[void][AttachmentPickerNative]::GetClassName($Handle,$nativeClass,$nativeClass.Capacity)
  if($nativeClass.ToString() -ne $Class){throw 'The native picker control class changed.'}
  if($Id -and ([AttachmentPickerNative]::GetDlgCtrlID($Handle) -ne $Id -or -not [AttachmentPickerNative]::IsChild($dialogHandle,$Handle))){throw 'The native picker child identity changed.'}
}
Assert-Owned $dialogHandle '#32770' 0
Assert-Owned $fieldHandle 'Edit' 1148
Assert-Owned $openHandle 'Button' 1
$title=New-Object System.Text.StringBuilder 256;[void][AttachmentPickerNative]::GetWindowText($dialogHandle,$title,$title.Capacity)
if($title.ToString() -ne '选择要提供给 Reverie 的文件'){throw 'The owned picker title does not match the attachment picker.'}
[UIntPtr]$messageResult=[UIntPtr]::Zero
if([AttachmentPickerNative]::SetText($fieldHandle,0x000C,[UIntPtr]::Zero,$FixturePath,2,5000,[ref]$messageResult) -eq [IntPtr]::Zero){throw 'The owned filename WM_SETTEXT failed.'}
$readback=New-Object System.Text.StringBuilder 32768
if([AttachmentPickerNative]::GetText($fieldHandle,0x000D,[UIntPtr]::new([uint32]$readback.Capacity),$readback,2,5000,[ref]$messageResult) -eq [IntPtr]::Zero -or $readback.ToString() -ne $FixturePath){throw 'The owned picker did not retain the exact fixture path.'}
$receipt=@{process_id=$dialog.Current.ProcessId;title=$title.ToString();class_name=$dialog.Current.ClassName;filename_id=$field.Current.AutomationId;open_id=$open.Current.AutomationId;path=$readback.ToString();automation='owned-hwnd-messages'}
if([AttachmentPickerNative]::Click($openHandle,0x00F5,[UIntPtr]::Zero,[IntPtr]::Zero,2,5000,[ref]$messageResult) -eq [IntPtr]::Zero){throw 'The owned Open button BM_CLICK failed.'}
$receipt|ConvertTo-Json -Compress
`);
async function selectNativeFile() {
  const picker = new Promise((resolve, reject) => execFile('powershell.exe', ['-NoProfile', '-STA', '-File', helper, '-OwnerProcessId', String(process.pid), '-FixturePath', options.fixturePath], {windowsHide: true, timeout: 35_000, encoding: 'buffer'}, (error, stdout, stderr) => {
    const output = stdout.toString('utf8'), detail = stderr.toString('utf8');
    if (error) { pickerSteps.push({passed: false, output, error: detail || String(error)}); reject(new Error(`Actual native picker failed: ${detail || error}`)); return; }
    try { const receipt = JSON.parse(output.trim()); assert.equal(receipt.process_id, process.pid); assert.equal(receipt.path, options.fixturePath); pickerSteps.push({passed: true, ...receipt}); resolve(receipt); } catch (failure) { reject(failure); }
  }));
  await evaluate('document.querySelector(\'.composer button[aria-label="选择任意文件作为附件"]\').click()');
  await picker;
  await wait('document.querySelectorAll(".attachment-card").length===1 && !document.querySelector(".attachment-card [role=status]")', 'Native import did not create a ready attachment card');
  const card = await evaluate('({relativePath:document.querySelector(".attachment-preview").title,text:document.querySelector(".attachment-card").textContent})');
  assert(card.text.includes(path.basename(options.fixturePath))); assert(card.text.includes('附件副本')); assert(card.relativePath.startsWith('.reverie/attachments/'));
  const imported = path.resolve(options.projectRoot, card.relativePath);
  assert.equal(digest(fs.readFileSync(imported)), options.imageSha256); assert.notEqual(imported, options.fixturePath);
  return {name: path.basename(options.fixturePath), sourcePath: options.fixturePath, relativePath: card.relativePath, size: fs.statSync(imported).size, kind: 'copy', status: 'ready', version: options.imageSha256};
}
async function send(text, completedCount) {
  await evaluate('document.querySelector(".composer textarea").focus()');
  if (text) await win.webContents.insertText(text);
  assert.equal(await evaluate('document.querySelector(".composer textarea").value'), text);
  assert.equal(await evaluate('document.querySelector(".composer .send-button").disabled'), false);
  await evaluate('document.querySelector(".composer .send-button").click()');
  await wait(`window.__attachmentEvents.filter(event=>event.type==='run.finished' && event.state==='completed').length===${completedCount} && !document.querySelector('.send-behavior') && document.querySelector('.composer textarea').value==='' && !document.querySelector('.attachment-card')`, 'Actual Composer send did not complete');
  const current = await request('getState'); return current.state.sessions.current_session_id;
}

app.whenReady().then(async () => {
  try {
    for (let count = 0; count < 600; count++) { win = BrowserWindow.getAllWindows().find(candidate => candidate.getTitle() === 'Reverie'); if (win) break; await delay(30); }
    assert(win, 'The production BrowserWindow was not created.');
    win.webContents.on('console-message', event => { if (/TypeError|ReferenceError/.test(event.message || '')) errors.push(event.message); });
    await wait('!!window.reverie && !!document.querySelector(".composer textarea")', 'Production renderer/preload initialization');
    await evaluate('window.__attachmentEvents=[];window.reverie.onEvent(message=>{if(message.event)window.__attachmentEvents.push(message.event)});true');
    const initial = await request('getState'), paths = await evaluate('window.reverie.paths()');
    fs.writeFileSync(path.join(options.outputRoot, 'runtime-startup.json'), JSON.stringify({
      paths,
      pathLengths: Object.fromEntries(Object.entries(paths).filter(([, value]) => typeof value === 'string').map(([key, value]) => [key, value.length])),
      implementation: initial.state.core.implementation,
      activeModel: initial.state.models?.active_model && Object.fromEntries(['id', 'profile_id', 'display_name', 'provider'].map(key => [key, initial.state.models.active_model[key]])),
      models: (initial.state.models?.sources?.[0]?.models || []).map(model => Object.fromEntries(['id', 'profile_id', 'display_name', 'transport', 'base_url', 'api_key_configured'].map(key => [key, model[key]]))),
      projectDataDir: initial.state.workspace.project_data_dir,
      projectDataDirLength: initial.state.workspace.project_data_dir?.length,
      currentSessionId: initial.state.sessions.current_session_id,
      kernel: options.kernel,
    }, null, 2) + '\n');
    assert.equal(initial.state.core.implementation, 'rust'); assert.equal(digest(fs.readFileSync(paths.kernelPath)), options.kernel.sha256); assert.equal(fs.statSync(paths.kernelPath).size, options.kernel.size);
    assert.equal(initial.state.models?.active_model?.id, options.expectedModel, 'The Electron session must start on the selected acceptance model.');
    dbPath = path.join(initial.state.workspace.project_data_dir, 'conversations.sqlite3');
    if (options.phase === 'recover') {
      const queued = options.queuedRun;
      assert(queued && typeof queued.run_id === 'string' && typeof queued.session_id === 'string');
      const deadline = Date.now() + 45_000;
      let recovered, providerRequests;
      while (Date.now() < deadline) {
        recovered = raw(queued.session_id);
        providerRequests = await fetch(options.base + '/audit').then(reply => reply.json());
        const task = recovered.tasks.find(item => item.id === queued.run_id);
        if (task?.state === 'completed') break;
        if (['failed', 'cancelled', 'interrupted'].includes(task?.state)) throw new Error(`Recovered attachment-only task ended as ${task.state}: ${JSON.stringify(task.result)}`);
        await delay(100);
      }
      assert(recovered, 'The recovered conversation was not readable from SQLite.');
      const recoveredTask = recovered.tasks.find(item => item.id === queued.run_id);
      assert.equal(recoveredTask?.state, 'completed', 'The second Electron process did not complete the queued attachment-only task.');
      const recoveredRequest = JSON.parse(recoveredTask.request);
      assert.equal(recoveredRequest.prompt, queued.request.prompt);
      assert.equal(recoveredRequest._native_started, true);
      assert.equal(recoveredRequest.sessionId, queued.session_id);
      assert.equal(recoveredRequest.attachments.length, queued.request.attachments.length);
      for (const key of ['id', 'relativePath', 'kind', 'version']) {
        assert.equal(recoveredRequest.attachments[0][key], queued.request.attachments[0][key]);
      }
      const recoveredUsers = users(recovered);
      assert.equal(recoveredUsers.length, queued.user_message_count_before + 1, 'Recovery must append exactly one user message.');
      assert.equal(recoveredUsers.at(-1).raw_prompt, '');
      assert.deepEqual(recovered.records.slice(0, queued.baseline_records.length), queued.baseline_records, 'Recovery must preserve every original message byte and identity.');
      noInlineMedia(recovered);
      providerRequests = await fetch(options.base + '/audit').then(reply => reply.json());
      assert.equal(providerRequests.length, queued.provider_request_count + 1, 'Recovery must issue exactly one additional Provider request.');
      providerUser(providerRequests.at(-1), 'Attached local image files:', recoveredUsers.length);
      const historicalImageHashes = providerDistinctRootImages(providerRequests.at(-1), recoveredUsers.length, -2);
      const result = {
        process_id: process.pid,
        run_id: queued.run_id,
        session_id: queued.session_id,
        task_state: recoveredTask.state,
        task_revision: recoveredTask.revision,
        user_message_count: recoveredUsers.length - queued.user_message_count_before,
        total_user_message_count: recoveredUsers.length,
        provider_request_count_before: queued.provider_request_count,
        provider_request_count_after: providerRequests.length,
        image_sha256: options.imageSha256,
        historical_image_sha256: historicalImageHashes,
        recovered_prompt: recoveredUsers.at(-1).raw_prompt,
      };
      fs.writeFileSync(path.join(options.outputRoot, 'restart-recovered.json'), JSON.stringify(result, null, 2) + '\n');
      console.log(JSON.stringify({passed: true, phase: 'recover', ...result})); process.exitCode = 0;
      return;
    }
    checks.push('Production BrowserWindow, renderer, preload and the coordinated Rust kernel');
    const image = await selectNativeFile(); await capture('native-import.png');
    const sourceText = '  SOURCE-HISTORY-MUST-NOT-BE-INHERITED  原文 😀\n第二行  \n';
    const sourceId = await send(sourceText, 1), first = raw(sourceId);
    assert.equal(users(first).length, 1); assert.equal(users(first)[0].raw_prompt, sourceText); noInlineMedia(first);
    providerUser((await fetch(options.base + '/audit').then(reply => reply.json()))[0], sourceText, 1);
    checks.push('Actual native Windows picker imports an external PNG copy; Composer preserves exact raw text and the Provider receives identical image bytes');
    await selectNativeFile(); assert.equal(await send('', 2), sourceId);
    const second = raw(sourceId); assert.equal(users(second).length, 2); assert.equal(users(second)[1].raw_prompt, ''); noInlineMedia(second);
    providerUser((await fetch(options.base + '/audit').then(reply => reply.json()))[1], 'Attached local image files:', 2);
    await capture('attachment-only-complete.png');
    checks.push('Pure attachment submission reaches the real Provider and stores one new user turn with an empty raw prompt');
    await request('setSetting', {sessionId: sourceId, key: 'max_context_tokens', value: 64000});
    assert.equal((await request('pinSkill', {sessionId: sourceId, skill: 'fixture-pin'})).status, 'pinned');
    const configuration = (await request('getConversationConfig', {sessionId: sourceId})).configuration, beforeFresh = raw(sourceId);
    await request('selectModel', {source: 'standard', modelId: 'alternate-fixture', profileId: 'alternate-profile'});
    const created = await request('createSession', {name: 'fresh-empty', sourceSessionId: sourceId});
    assert.notEqual(created.session.id, sourceId); assert.equal(created.session.total, 0); assert.deepEqual(created.session.messages, []);
    assert.deepEqual(created.session.metadata.runtime_config, configuration); assert.deepEqual(created.session.metadata.pinned_skills, ['fixture-pin']);
    assert.deepEqual(raw(sourceId), beforeFresh);
    const freshPrompt = '  FRESH current  request\n😀  ';
    const fresh = await request('runPrompt', {sessionId: sourceId, freshSession: true, prompt: freshPrompt, attachments: [image]});
    assert.equal(fresh.result.success, true, JSON.stringify(fresh.result)); assert.equal(typeof fresh.session_id, 'string'); assert.notEqual(fresh.session_id, sourceId);
    const savedFresh = raw(fresh.session_id), metadata = JSON.parse(savedFresh.conversation.metadata);
    assert.deepEqual(metadata.runtime_config, configuration); assert.deepEqual(metadata.pinned_skills, ['fixture-pin']); assert.equal(users(savedFresh).length, 1); assert.equal(users(savedFresh)[0].raw_prompt, freshPrompt); noInlineMedia(savedFresh);
    assert.equal(JSON.parse(savedFresh.tasks.find(task => task.id === fresh.run_id).request).freshSession, false);
    const events = await evaluate('window.__attachmentEvents'); assert.equal(events.find(event => event.type === 'run.started' && event.session_id === fresh.session_id)?.history_message_count, 0);
    const providerRequests = await fetch(options.base + '/audit').then(reply => reply.json()); assert.equal(providerRequests.length, 3); providerUser(providerRequests[2], freshPrompt, 1); assert(!JSON.stringify(providerRequests[2].body).includes('SOURCE-HISTORY-MUST-NOT-BE-INHERITED'));
    assert.deepEqual(raw(sourceId), beforeFresh, 'Fresh creation and execution must preserve all original session/configuration/task rows.');
    checks.push('Public Electron fresh create/run inherit source configuration and pins despite a different global profile, start with zero history, and preserve every source SQLite row');
    const dualRootPrompt = `Use @"${options.sharedAttachmentPath}" and the attached project image.`;
    // Seed ignored fixture input after the real worktree exists and before the host dispatches it.
    seedExecutionAttachment = true;
    const dualRoot = await request('runPrompt', {
      sessionId: sourceId,
      prompt: dualRootPrompt,
      attachments: [{relativePath: options.sharedAttachmentPath, kind: 'reference', status: 'ready'}],
      executionRoot: options.executionRoot,
    });
    assert.equal(dualRoot.result.success, true, JSON.stringify(dualRoot.result)); assert.equal(dualRoot.session_id, sourceId);
    assert.equal(dualRoot.result.execution_root, managedAttachmentRoot);
    assert.notEqual(managedAttachmentRoot, options.projectRoot); assert.notEqual(managedAttachmentRoot, options.executionRoot);
    const dualRootState = raw(sourceId), dualRootUsers = users(dualRootState);
    assert.equal(dualRootUsers.length, 3); assert.equal(dualRootUsers[2].raw_prompt, dualRootPrompt); noInlineMedia(dualRootState);
    const dualRootRequests = await fetch(options.base + '/audit').then(reply => reply.json()); assert.equal(dualRootRequests.length, 4);
    providerDistinctRootImages(dualRootRequests[3], 3);
    checks.push('Actual Electron request with distinct projectRoot and isolated executionRoot resolves the same relative image path from both roots and sends both expected byte digests to the Provider');
    const sessionConfiguration = await request('getConversationConfig', {sessionId: sourceId});
    assert.equal(typeof sessionConfiguration.revision, 'number');
    const recoveryRunId = crypto.randomUUID();
    const recoveryRequest = {prompt: '', attachments: [image]};
    const queuedResponse = await request('queueConversationRun', {
      sessionId: sourceId,
      runId: recoveryRunId,
      configuration: sessionConfiguration.configuration,
      configurationRevision: sessionConfiguration.revision,
      executionRoot: options.projectRoot,
      request: recoveryRequest,
    });
    assert.equal(typeof queuedResponse.revision, 'number');
    const queuedState = raw(sourceId), queuedTask = queuedState.tasks.find(task => task.id === recoveryRunId);
    assert.equal(queuedTask?.state, 'queued');
    assert.deepEqual(JSON.parse(queuedTask.request), recoveryRequest);
    assert.equal(users(queuedState).length, 3, 'Persisting the queued run must not create a user message before recovery.');
    fs.writeFileSync(path.join(options.outputRoot, 'restart-queued.json'), JSON.stringify({
      process_id: process.pid,
      run_id: recoveryRunId,
      session_id: sourceId,
      provider_request_count: dualRootRequests.length,
      user_message_count_before: users(queuedState).length,
      baseline_records: queuedState.records,
      request: JSON.parse(queuedTask.request),
      task_state: queuedTask.state,
      task_revision: queuedTask.revision,
    }, null, 2) + '\n');
    checks.push('A production Electron IPC call persisted an empty-prompt attachment-only run in SQLite without creating a premature user message; the process can exit before recovery.');
    assert.deepEqual(errors, []);
    fs.writeFileSync(path.join(options.outputRoot, 'events.json'), JSON.stringify(events, null, 2) + '\n');
    fs.writeFileSync(path.join(options.outputRoot, 'report.json'), JSON.stringify({schema: 'reverie.rust-electron-attachments-smoke.v1', passed: true, verified_at: new Date().toISOString(), checks, errors, pickerSteps, kernel: options.kernel, paths, desktop_build: JSON.parse(fs.readFileSync(path.join(options.uiRoot, 'dist-electron/reverie-build.json'), 'utf8')), scope: 'Actual Windows native picker controlled through PID/title/visibility/child-verified HWND messages, production Electron renderer/preload/host, Rust kernel, SQLite and loopback Provider requests. Physical keyboard/pointer input, cloud-provider interpretation, other platforms, physical DPI and final packaged EXE acceptance are unverified.'}, null, 2) + '\n');
    console.log(JSON.stringify({passed: true, checks: checks.length})); process.exitCode = 0;
  } catch (error) {
    fs.writeFileSync(path.join(options.outputRoot, 'failure.json'), JSON.stringify({passed: false, error: String(error.stack || error), checks, errors, pickerSteps}, null, 2) + '\n');
    if (win && !win.isDestroyed()) await capture('failure.png').catch(() => {}); console.error(error); process.exitCode = 1;
  } finally { app.quit(); }
});
