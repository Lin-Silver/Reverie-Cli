const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {spawn} = require('node:child_process');
const {createInterface} = require('node:readline');
const o = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')), phase = process.argv[3];
const {root, uiRoot, project, appRoot, runtimeRoot, registryFile, first, helper, kernelHash} = o;
const before = Buffer.from(o.beforeRegistry, 'base64'), checks = [], errors = [];
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const registry = () => JSON.parse(fs.readFileSync(registryFile));
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
let win, guard, guardClosed, timer;
app.setName('Reverie plugin cancellation acceptance'); app.setPath('userData', path.join(runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot;
process.argv = [process.execPath, uiRoot, '--gui', '--project', project];
require(path.join(uiRoot, 'dist-electron/main.js'));
const evaluate = code => win.webContents.executeJavaScript(code, true);
const button = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(e=>e.textContent.trim()===${JSON.stringify(text)})`;
async function wait(code, label, milliseconds = 25000) {
  fs.writeFileSync(path.join(root, `${phase}-last-phase.txt`), label);
  const end = Date.now() + milliseconds;
  while (Date.now() < end) {if (await evaluate(code)) return; await delay(30);}
  throw Error(`${label}: ${await evaluate('document.body.innerText.slice(-2000)')}`);
}
async function click(code) {
  await wait(`!!(${code}) && !(${code}).disabled`, `Enabled target ${code}`);
  await evaluate(`(${code}).scrollIntoView({block:'center'})`); await delay(60);
  const p = await evaluate(`(()=>{const r=(${code}).getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2),w:r.width,h:r.height}})()`);
  assert(win.isVisible() && p.w > 0 && p.h > 0);
  for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({type, x: p.x, y: p.y, button: 'left', clickCount: 1});
}
async function capture(label) {
  await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
  await delay(150);
  fs.writeFileSync(path.join(root, `${phase}-${label}.png`), (await win.webContents.capturePage()).toPNG());
}
async function release() {
  if (!guard) return;
  guard.stdin.end('release\n'); const code = await guardClosed; guard = undefined; assert.equal(code, 0);
}
(async () => {
  try {
    timer = setTimeout(() => app.exit(1), 100000);
    await app.whenReady();
    for (let n = 0; n < 800; n++) {win = BrowserWindow.getAllWindows().find(w => w.getTitle() === 'Reverie'); if (win?.isVisible()) break; await delay(30);}
    assert(win?.isVisible()); win.focus(); win.webContents.focus();
    win.webContents.on('console-message', e => {if (/TypeError|ReferenceError|Uncaught/.test(e.message || '')) errors.push(e.message);});
    await wait('!!document.querySelector(".composer textarea") && !!window.reverie', 'Production renderer ready');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(hash(paths.kernelPath), kernelHash);
    if (!await evaluate(`!!(${button('.main-nav > button', '插件')})`)) await click('document.querySelector(\'.main-nav button[aria-label="更多页面"]\')');
    await click(button('.main-nav button,.page-navigation-row > button:first-child', '插件'));
    await wait(`document.querySelector('.plugin-detail')?.dataset.pluginId===${JSON.stringify(first.plugin_id)} && !document.querySelector('.plugins-page [role="status"]')`, 'Installed plugin selected');
    if (phase === 'cancel-retry') {
      guard = spawn(helper, [path.join(path.dirname(registryFile), 'activation.lock')], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']});
      guardClosed = new Promise(resolve => guard.once('exit', resolve));
      await new Promise((resolve, reject) => {const lines = createInterface({input: guard.stdout}); lines.once('line', line => line === 'HELD' ? resolve() : reject(Error(line))); guard.once('error', reject);});
      await click(button('.plugin-version-actions button', '准备更新'));
      await wait(`!!(${button('.plugins-page [role="status"] button', '停止')})`, 'Update operation is pending');
      assert.deepEqual(fs.readFileSync(registryFile), before); await capture('pending');
      const start = Date.now(); await click(button('.plugins-page [role="status"] button', '停止'));
      await wait(`!(${button('.plugins-page [role="status"] button', '停止')}) && document.querySelector('.plugin-operation-stopped [role="status"]')?.textContent==='插件操作已停止' && !document.querySelector('.plugins-page [role="alert"]')`, 'Cancellation delivered while writer remains held', 2500);
      const cancelMs = Date.now() - start; assert(guard.exitCode === null);
      assert.deepEqual(fs.readFileSync(registryFile), before);
      assert.equal(fs.readdirSync(path.join(path.dirname(registryFile), 'versions', first.plugin_id)).length, 1);
      await capture('cancelled'); checks.push({name: 'Native pointer stop ends pending update under held writer without registry or candidate change', cancelMs});
      assert.equal(await evaluate(`document.querySelector('.plugin-operation-stopped details').open`), false);
      await click('document.querySelector(\'.plugin-operation-stopped summary\')');
      await wait(`document.querySelector('.plugin-operation-stopped details')?.open`, 'Native pointer expands original cancellation diagnostic');
      assert.equal(await evaluate(`document.querySelector('.plugin-operation-stopped pre').textContent`), "Error invoking remote method 'core:request': Error: Extension operation cancelled while waiting for activation.");
      assert(guard.exitCode === null); assert.deepEqual(fs.readFileSync(registryFile), before);
      await capture('cancelled-details'); checks.push({name: 'Localized cancellation status retains collapsed native-expandable original transport diagnostic without error alert'});
      await release(); await click(button('.plugin-version-actions button', '准备更新'));
      await wait(`!document.querySelector('.plugins-page [role="status"]') && document.querySelectorAll('.plugin-candidate-choice option').length===1 && document.querySelector('.plugin-candidate-choice option').textContent.includes('2.0.0')`, 'Retry prepares candidate');
      checks.push({name: 'Retry prepares one candidate without activating it'}); await capture('retried');
    } else assert.equal(phase, 'restart');
    assert.equal(await evaluate(`document.querySelectorAll('.plugin-candidate-choice option').length`), 1);
    assert.match(await evaluate(`document.querySelector('.plugin-candidate-choice option').textContent`), /2\.0\.0/);
    const current = registry(); assert.equal(current.revision, JSON.parse(before).revision + 1);
    assert.equal(current.plugins[first.plugin_id].current, first.candidate.sha256);
    assert.equal(Object.keys(current.plugins[first.plugin_id].versions).length, 2);
    assert.deepEqual(errors, []); await capture('final');
    fs.writeFileSync(path.join(root, `${phase}-report.json`), JSON.stringify({passed: true, phase, checks, errors, kernel: paths.kernelPath, kernelHash, registry: current}, null, 2));
    clearTimeout(timer); app.quit();
  } catch (error) {
    clearTimeout(timer); await release().catch(() => {});
    fs.writeFileSync(path.join(root, `${phase}-failure.json`), JSON.stringify({error: error.stack, checks, errors}, null, 2));
    if (win && !win.isDestroyed()) {await capture('failure'); fs.writeFileSync(path.join(root, `${phase}-dom.txt`), await evaluate('document.body.innerText'));}
    console.error(error); app.exit(1);
  }
})();
