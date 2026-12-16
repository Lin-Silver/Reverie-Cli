const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const test = require('node:test');
const {setTimeout: delay} = require('node:timers/promises');
const {TerminalManager} = require(process.env.REVERIE_TERMINAL_MODULE);
const suite = path.resolve(process.env.REVERIE_TERMINAL_EVIDENCE);
assert.equal(process.platform, 'win32');
assert(!fs.existsSync(suite), 'Evidence directory must be new');
fs.mkdirSync(suite);
const reader = path.resolve(process.env.REVERIE_TERMINAL_READER);
assert(fs.existsSync(reader), 'Compile fixtures/windows-terminal-input-reader.c and set REVERIE_TERMINAL_READER');
const resourceCount = type => process.getActiveResourcesInfo().filter(item => item === type).length;
const baselineResources = {MessagePort: resourceCount('MessagePort'), PipeWrap: resourceCount('PipeWrap')};
test.after(async () => {
  if (!process.env.REVERIE_TERMINAL_PACKAGED_ROOT) return;
  try {
    await wait(() => resourceCount('MessagePort') <= baselineResources.MessagePort && resourceCount('PipeWrap') <= baselineResources.PipeWrap,
      'Closed packaged terminals release worker MessagePorts and pipe handles');
  } finally {
    fs.writeFileSync(path.join(suite, 'closed-resources.json'), JSON.stringify({baseline: baselineResources,
      final: {MessagePort: resourceCount('MessagePort'), PipeWrap: resourceCount('PipeWrap')}}, null, 2));
  }
});
const body = 'PASTED_中文😀\r\nSECOND_CRLF';
const cases = [
  {id: 'complete-markers-with-literal', chunks: [[0, '\x1b[200~0~' + body + '\x1b[201~']], expected: '\x1b[200~0~PASTED_中文😀\r\nSECOND_CRLF\x1b[201~\r'},
  {id: 'body-crlf-split', chunks: [[0, '\x1b[200~PASTED_中'], [20, '文😀\r'], [20, '\nSECOND_CRLF\x1b[201~']], expected: '\x1b[200~PASTED_中文😀\r\nSECOND_CRLF\x1b[201~\r'},
  {id: 'literal-zero-tilde', chunks: [[0, '0~PASTED_中文😀']], expected: '0~PASTED_中文😀\r'},
  {id: 'opening-marker-split20', chunks: [[0, '\x1b[20'], [20, '0~' + body + '\x1b[201~']], expected: '\x1b[200~PASTED_中文😀\r\nSECOND_CRLF\x1b[201~\r'},
  {id: 'both-markers-split20', chunks: [[0, '\x1b[20'], [20, '0~' + body + '\x1b[201'], [20, '~']], expected: '\x1b[200~PASTED_中文😀\r\nSECOND_CRLF\x1b[201~\r'},
  {id: 'closing-marker-split20', chunks: [[0, '\x1b[200~' + body + '\x1b[201'], [20, '~']], expected: '\x1b[200~PASTED_中文😀\r\nSECOND_CRLF\x1b[201~\r'},
];
fs.writeFileSync(path.join(suite, 'oracle.json'), JSON.stringify(cases, null, 2));
const quote = value => "'" + value.replaceAll("'", "''") + "'";
const units = text => Array.from({length: text.length}, (_, index) => text.charCodeAt(index));
async function wait(predicate, label, milliseconds = 10000) {
  const deadline = Date.now() + milliseconds;
  while (!predicate() && Date.now() < deadline) await delay(20);
  assert(predicate(), label);
}
function fixture(id) {
  const root = path.join(suite, id);
  fs.mkdirSync(root);
  const events = [];
  const manager = new TerminalManager(event => events.push({...event, at: new Date().toISOString()}));
  return {root, manager, events, text: () => events.filter(event => event.type === 'terminal.data').map(event => event.data).join('')};
}
for (const scenario of cases) {
  test('TerminalManager preserves exact UTF-16 for ' + scenario.id, {timeout: 20000}, async () => {
    const current = fixture(scenario.id);
    const capture = path.join(current.root, 'raw-input.jsonl');
    let record;
    try {
      record = await current.manager.create(current.root, 'paste-owner', '.', {
        id: 'reader', name: 'Raw console input', kind: 'test', cwd: '.', envRefs: [],
        command: '& ' + quote(reader) + ' ' + quote(capture),
      });
      await wait(() => current.text().includes('PROJECTION_INPUT_READY'), 'Raw ReadConsoleW child is ready');
      for (const [milliseconds, text] of scenario.chunks) {
        await delay(milliseconds);
        current.events.push({type: 'host.write', text, utf8_hex: Buffer.from(text).toString('hex'), at: new Date().toISOString()});
        current.manager.write(record.id, current.root, 'paste-owner', text);
      }
      await delay(300);
      current.manager.write(record.id, current.root, 'paste-owner', '\r');
      await delay(100);
      current.manager.write(record.id, current.root, 'paste-owner', '\x1d');
      await wait(() => current.events.some(event => event.type === 'terminal.exit'), 'Raw reader and shell exit');
      const raw = fs.readFileSync(capture, 'utf8').trim().split('\n').map(JSON.parse);
      const returned = raw.filter(event => event.event === 'read').flatMap(event => event.units);
      fs.writeFileSync(path.join(current.root, 'result.json'), JSON.stringify({scenario, returned_units: returned,
        expected_units: units(scenario.expected), returned_text: String.fromCharCode(...returned), record,
        events: current.events, log: await current.manager.read(record.id, current.root, 'paste-owner')}, null, 2));
      assert.equal(raw[0].mode & 0x207, 0x200, 'Child uses raw VT input');
      assert.equal(raw.at(-1).event, 'complete', 'Test sentinel terminates capture after the explicit Enter');
      assert.deepEqual(returned, units(scenario.expected), 'Complete markers, literal 0~, Unicode and CRLF must survive the hosted terminal');
      assert.equal(current.manager.list(current.root, 'paste-owner')[0].exitCode, 0);
    } finally {
      await current.manager.closeAll();
      fs.writeFileSync(path.join(current.root, 'events.json'), JSON.stringify(current.events, null, 2));
    }
  });
}

test('TerminalManager opens, resizes, closes and reopens a real PowerShell terminal', {timeout: 25000}, async () => {
  const current = fixture('shell-lifecycle');
  let first, second, packagedConsoles=[];
  try {
    const command = "$OutputEncoding=[Console]::OutputEncoding=[Console]::InputEncoding=[Text.UTF8Encoding]::new(); [Console]::WriteLine('SHELL_READY'); while ($true) { $line=[Console]::ReadLine(); if ($line -eq 'size') { [Console]::WriteLine(('SIZE_{0}_{1}' -f [Console]::WindowWidth,[Console]::WindowHeight)); } elseif ($line -eq 'stop') { break; } else { [Console]::WriteLine('SHELL_REPLY:'+$line); } }";
    first = await current.manager.create(current.root, 'shell-owner', '.', {id: 'shell-io', name: 'Shell I/O', command, cwd: '.', envRefs: [], kind: 'test'});
    await wait(() => current.text().includes('SHELL_READY'), 'PowerShell shell is ready');
    if (process.env.REVERIE_TERMINAL_PACKAGED_ROOT) {
      const packagedRoot=path.resolve(process.env.REVERIE_TERMINAL_PACKAGED_ROOT);
      const inspected=JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',`$ErrorActionPreference='Stop'; [pscustomobject]@{dlls=@((Get-Process -Id ${process.pid}).Modules | Where-Object ModuleName -EQ 'conpty.dll' | Select-Object -ExpandProperty FileName); consoles=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=${process.pid} AND Name='OpenConsole.exe'" | Select-Object ProcessId,ExecutablePath)} | ConvertTo-Json -Depth 3 -Compress`],{encoding:'utf8',windowsHide:true}));
      fs.writeFileSync(path.join(current.root,'packaged-native-paths.json'),JSON.stringify(inspected,null,2));
      const expectedDll=path.join(packagedRoot,`resources/app.asar.unpacked/node_modules/node-pty/prebuilds/${process.platform}-${process.arch}/conpty/conpty.dll`);
      assert(inspected.dlls.some(file=>path.resolve(file).toLowerCase()===expectedDll.toLowerCase()),'ConPTY DLL is loaded from the actual unpacked package');
      const expectedConsole=path.join(path.dirname(expectedDll),'OpenConsole.exe');
      packagedConsoles=inspected.consoles;
      assert(packagedConsoles.length>0,'The packaged OpenConsole process is observable');
      assert(packagedConsoles.every(item=>path.resolve(item.ExecutablePath).toLowerCase()===expectedConsole.toLowerCase()),'OpenConsole runs from the actual unpacked package');
    }
    current.manager.write(first.id, current.root, 'shell-owner', '0~中文😀\r');
    await wait(() => current.text().includes('SHELL_REPLY:0~中文😀'), 'Shell roundtrips exact literal and Unicode');
    current.manager.resize(first.id, current.root, 'shell-owner', 132, 41);
    current.manager.write(first.id, current.root, 'shell-owner', 'size\r');
    await wait(() => current.text().includes('SIZE_132_41'), 'Resize reaches actual console dimensions');
    await current.manager.close(first.id, current.root, 'shell-owner');
    await wait(() => current.events.some(event => event.type === 'terminal.exit' && event.terminalId === first.id), 'Explicit close produces exit');
    assert.throws(() => process.kill(first.pid, 0), 'Closed shell process is absent');
    for(const console of packagedConsoles) await wait(()=>{try{process.kill(console.ProcessId,0);return false;}catch{return true;}},'Packaged OpenConsole closes with its terminal');
    assert.equal(current.manager.active(current.root).length, 0);
    second = await current.manager.create(current.root, 'shell-owner', '.', {id: 'reopen', name: 'Reopen', command: "[Console]::WriteLine('REOPENED_OK'); Start-Sleep -Seconds 30", cwd: '.', envRefs: [], kind: 'test'});
    await wait(() => current.text().includes('REOPENED_OK'), 'A new hosted terminal opens after close');
    assert.notEqual(second.id, first.id);
    assert.notEqual(second.pid, first.pid);
    await current.manager.closeAll();
    await wait(() => current.events.some(event => event.type === 'terminal.exit' && event.terminalId === second.id), 'CloseAll releases reopened terminal');
    assert.throws(() => process.kill(second.pid, 0), 'Reopened shell process is absent after closeAll');
    assert.equal(current.manager.active(current.root).length, 0);
    assert((await current.manager.read(first.id, current.root, 'shell-owner')).text.includes('SHELL_REPLY:0~中文😀'));
    const restored = new TerminalManager(() => {});
    assert.equal((await restored.load(current.root, 'shell-owner')).length, 2);
  } finally {
    await current.manager.closeAll();
    fs.writeFileSync(path.join(current.root, 'events.json'), JSON.stringify(current.events, null, 2));
  }
});
