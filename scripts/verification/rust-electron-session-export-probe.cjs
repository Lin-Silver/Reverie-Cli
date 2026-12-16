const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict'), fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {execFile} = require('node:child_process'), {DatabaseSync} = require('node:sqlite');
const options = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')), checks = [], pickerReceipts = [], errors = [];
app.setName('Reverie session export acceptance');
fs.mkdirSync(path.join(options.runtimeRoot, 'user-data'), {recursive: true});
app.setPath('userData', path.join(options.runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = options.runtimeRoot;
process.argv = [process.execPath, options.uiRoot, '--gui', '--project', options.projectRoot];
require(path.join(options.uiRoot, 'dist-electron/main.js'));
let win;
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
async function wait(expression, label) {
  for (let count = 0; count < 650; count++) {if (await evaluate(expression)) return; await delay(40);}
  throw new Error(`${label}: ${await evaluate('document.body.innerText.slice(-1800)')}`);
}
function raw(file) {
  const db = new DatabaseSync(path.toNamespacedPath(file), {readOnly: true});
  try {
    db.exec('BEGIN'); const snapshot = {};
    for (const table of ['conversations', 'messages', 'configuration_versions', 'history_versions', 'task_runs', 'aio_segments', 'aio_events', 'aio_outbox']) {
      if (db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?").get(table)) snapshot[table] = db.prepare(`SELECT * FROM ${table} ORDER BY rowid`).all().map(row => ({...row}));
    }
    db.exec('COMMIT'); return snapshot;
  } finally {db.close();}
}
const helper = path.join(options.outputRoot, 'owned-export-picker.ps1');
fs.writeFileSync(helper, '\ufeff' + String.raw`param([int]$OwnerProcessId,[string]$FixturePath,[switch]$Cancel)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class ExportPicker {
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsChild(IntPtr p,IntPtr c);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr p,int id);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode,SetLastError=true)] public static extern IntPtr SetText(IntPtr h,uint m,UIntPtr w,string s,uint f,uint t,out UIntPtr r);
 [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode,SetLastError=true)] public static extern IntPtr GetText(IntPtr h,uint m,UIntPtr w,StringBuilder s,uint f,uint t,out UIntPtr r);
 [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",SetLastError=true)] public static extern IntPtr Click(IntPtr h,uint m,UIntPtr w,IntPtr l,uint f,uint t,out UIntPtr r);
}
'@
$element=[System.Windows.Automation.AutomationElement];$scope=[System.Windows.Automation.TreeScope]
$condition=New-Object System.Windows.Automation.AndCondition -ArgumentList @((New-Object System.Windows.Automation.PropertyCondition($element::ProcessIdProperty,$OwnerProcessId)),(New-Object System.Windows.Automation.PropertyCondition($element::ClassNameProperty,'#32770')))
$deadline=[DateTime]::UtcNow.AddSeconds(25);$dialog=$null
while([DateTime]::UtcNow -lt $deadline){$found=$element::RootElement.FindAll($scope::Children,$condition);if($found.Count -gt 1){throw 'Ambiguous owned dialog'};if($found.Count -eq 1){$dialog=$found.Item(0);break};Start-Sleep -Milliseconds 100}
if($null -eq $dialog){throw 'Actual owned directory picker was not found'}
$handle=[IntPtr]$dialog.Current.NativeWindowHandle;$title=$dialog.Current.Name
if($title -ne '选择会话导出目录（将创建独立子目录）'){throw 'Unexpected owned picker title'}
function Assert-Owned([IntPtr]$h){[uint32]$owner=0;[void][ExportPicker]::GetWindowThreadProcessId($h,[ref]$owner);if($owner -ne $OwnerProcessId -or -not [ExportPicker]::IsWindowVisible($h)){throw 'Owned picker PID or visibility changed'}}
Assert-Owned $handle
[UIntPtr]$r=[UIntPtr]::Zero
if(-not $Cancel){
 $condition=New-Object System.Windows.Automation.PropertyCondition($element::AutomationIdProperty,'1152')
 $field=$dialog.FindFirst($scope::Descendants,$condition)
 if($null -eq $field -or $field.Current.ClassName -ne 'Edit'){
  $controls=$dialog.FindAll($scope::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
  $tree=@();for($i=0;$i -lt $controls.Count;$i++){$item=$controls.Item($i);$tree+=@{id=$item.Current.AutomationId;class_name=$item.Current.ClassName;control_type=$item.Current.ControlType.ProgrammaticName}}
  $tree|ConvertTo-Json -Compress -Depth 4
  throw 'Directory field was not identified'
 }
 $edit=[IntPtr]$field.Current.NativeWindowHandle;Assert-Owned $edit
 if(-not [ExportPicker]::IsChild($handle,$edit) -or [ExportPicker]::GetDlgCtrlID($edit) -ne 1152){throw 'Directory field is not the identified owned child'}
 if([ExportPicker]::SetText($edit,0x000C,[UIntPtr]::Zero,$FixturePath,2,5000,[ref]$r) -eq [IntPtr]::Zero){throw 'Directory path entry failed'}
 $back=New-Object System.Text.StringBuilder 32768
 if([ExportPicker]::GetText($edit,0x000D,[UIntPtr]::new([uint32]$back.Capacity),$back,2,5000,[ref]$r) -eq [IntPtr]::Zero -or $back.ToString() -ne $FixturePath){throw 'Directory path readback failed'}
}
$id=1;if($Cancel){$id=2};$button=[ExportPicker]::GetDlgItem($handle,$id);Assert-Owned $button
if(-not [ExportPicker]::IsChild($handle,$button)){throw 'Picker button is not an owned child'}
if([ExportPicker]::Click($button,0x00F5,[UIntPtr]::Zero,[IntPtr]::Zero,2,5000,[ref]$r) -eq [IntPtr]::Zero){throw 'Picker button failed'}
@{process_id=$OwnerProcessId;title=$title;path=$FixturePath;cancelled=[bool]$Cancel;automation='owned-hwnd-messages'}|ConvertTo-Json -Compress
`);
async function picker(destination, cancel, start) {
  const pending = new Promise((resolve, reject) => execFile('powershell.exe', ['-NoProfile', '-STA', '-File', helper, '-OwnerProcessId', String(process.pid), '-FixturePath', destination, ...(cancel ? ['-Cancel'] : [])], {windowsHide: true, timeout: 35000, encoding: 'buffer'}, (error, stdout, stderr) => {
    if (error) {reject(new Error(`Native export picker: ${stderr.toString('utf8') || error}\n${stdout.toString('utf8')}`)); return;}
    try {const receipt = JSON.parse(stdout.toString('utf8').trim()); assert.equal(receipt.process_id, process.pid); pickerReceipts.push(receipt); resolve(receipt);} catch (failure) {reject(failure);}
  }));
  const [, result] = await Promise.all([pending, Promise.resolve().then(start)]); return result;
}
async function guiExport(entry, format, destination, cancel = false) {
  const before = raw(entry.dbPath), names = fs.readdirSync(destination);
  await evaluate('document.querySelector(".conversation-export > button").click()');
  await wait('!!document.querySelector(\'.floating-menu[aria-label="导出会话"]\')', 'Export menu did not open');
  await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
  await evaluate('Promise.all(document.querySelector(\'.floating-menu[aria-label="导出会话"]\').getAnimations({subtree:true}).filter(animation=>animation.effect.getComputedTiming().iterations!==Infinity).map(animation=>animation.finished.catch(()=>{}))).then(()=>true)');
  if (!cancel) fs.writeFileSync(path.join(options.outputRoot, `${entry.assistantId || 'project'}-${format}-menu.png`), (await win.webContents.capturePage()).toPNG());
  await picker(destination, cancel, () => evaluate(`Array.from(document.querySelectorAll('.floating-menu[aria-label="导出会话"] button')).find(button=>button.textContent===${JSON.stringify(format === 'json' ? '导出 JSON' : '导出 Markdown')}).click(); true`));
  await wait('!document.querySelector(".conversation-export > button").disabled', 'Export did not finish');
  assert.deepEqual(raw(entry.dbPath), before, 'Export must preserve all transcript and configuration/task/AiO records.');
  if (cancel) {assert.deepEqual(fs.readdirSync(destination), names); checks.push('Actual native cancellation wrote no bundle and preserved SQLite.'); return;}
  const added = fs.readdirSync(destination).filter(name => !names.includes(name)); assert.equal(added.length, 1);
  const bundle = path.join(destination, added[0]), expected = entry.expected[format];
  const files = [{filename: expected.filename, content: expected.content}, ...expected.companions];
  assert.deepEqual(fs.readdirSync(bundle).sort(), files.map(file => file.filename).sort());
  for (const file of files) assert(fs.readFileSync(path.join(bundle, file.filename)).equals(Buffer.from(file.content, 'utf8')), `Exact UTF-8 export differs: ${file.filename}`);
  assert(expected.content.includes(`EXPORT_${entry.sessionId}_0`)); assert(expected.content.includes(`EXPORT_${entry.sessionId}_142`));
  assert.equal(expected.message_count, 143); assert(!expected.content.includes('EXPORT_CONFIG_SECRET'));
  if (entry.assistantId) {assert.equal(expected.companions.length, 1); assert(expected.content.includes(expected.companions[0].filename)); assert(!expected.companions[0].content.includes('EVENT_CONFIG_SECRET'));}
  await wait(`document.body.innerText.includes(${JSON.stringify(bundle)})`, 'Successful export path was not shown');
  assert.equal(await evaluate('document.querySelector(".composer textarea").value'), 'draft remains 😀');
  checks.push({owner: entry.sessionId, assistantId: entry.assistantId, format, directory: bundle, messageCount: 143, files: files.map(file => ({name: file.filename, sha256: digest(Buffer.from(file.content, 'utf8'))})), sqliteUnchanged: true});
}
app.whenReady().then(async () => {
  try {
    for (let i = 0; i < 650; i++) {win = BrowserWindow.getAllWindows().find(candidate => candidate.getTitle() === 'Reverie'); if (win) break; await delay(40);}
    assert(win); win.webContents.on('console-message', event => {if (/TypeError|ReferenceError/.test(event.message || '')) errors.push(event.message);});
    await wait('!!window.reverie && !!document.querySelector(".composer textarea")', 'Production renderer initialization');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(digest(fs.readFileSync(paths.kernelPath)), options.kernel.sha256);
    const destination = path.join(options.outputRoot, '导出目录 😀'); fs.mkdirSync(destination); fs.writeFileSync(path.join(destination, 'keep.txt'), 'preserve user files');
    for (const entry of options.cases) {
      if (entry.assistantId) win.webContents.send('core:event', {type: 'aio.open', project_root: options.projectRoot, session_id: entry.sessionId, assistant_id: 'aio'});
      await wait(`document.querySelector('.conversation-header strong')?.textContent===${JSON.stringify(entry.name)}`, 'Correct conversation selection');
      await evaluate('document.querySelector(".composer textarea").focus()'); await win.webContents.insertText('draft remains 😀');
      await guiExport(entry, 'markdown', destination); await guiExport(entry, 'json', destination); await guiExport(entry, 'json', destination, true);
    }
    assert.equal(fs.readFileSync(path.join(destination, 'keep.txt'), 'utf8'), 'preserve user files'); assert.deepEqual(errors, []);
    fs.writeFileSync(path.join(options.outputRoot, 'result.png'), (await win.webContents.capturePage()).toPNG());
    const missingDestination = path.join(options.outputRoot, 'removed-destination'); fs.mkdirSync(missingDestination);
    const pending = evaluate(`window.__exportOutcome=null;window.reverie.exportSession(${JSON.stringify({projectRoot: options.projectRoot, sessionId: 'missing-session', format: 'json'})}).then(()=>{window.__exportOutcome={unexpectedSuccess:true}},error=>{window.__exportOutcome={error:error.message}}); true`);
    await picker(missingDestination, false, () => pending);
    await wait('!!window.__exportOutcome', 'Missing session did not finish'); assert.match((await evaluate('window.__exportOutcome')).error || '', /session|conversation/i); assert.deepEqual(fs.readdirSync(missingDestination), []);
    checks.push('Native failure propagated through production preload/IPC without writing a bundle.');
    fs.writeFileSync(path.join(options.outputRoot, 'report.json'), JSON.stringify({passed: true, build: options.build, kernel: options.kernel, processId: process.pid, checks, pickerReceipts, errors}, null, 2));
    app.exit(0);
  } catch (error) {
    fs.writeFileSync(path.join(options.outputRoot, 'probe-failure.json'), JSON.stringify({passed: false, error: String(error.stack || error), checks, pickerReceipts}, null, 2));
    if (win && !win.isDestroyed()) fs.writeFileSync(path.join(options.outputRoot, 'failure.png'), (await win.webContents.capturePage()).toPNG());
    app.exit(1);
  }
});
