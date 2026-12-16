const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {spawn} = require('node:child_process');
const {createInterface} = require('node:readline');
const o = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')), phase = process.argv[3];
const {root, uiRoot, helper, kernelHash, project, runtimeRoot, registryFile, first, source, language} = o;
const labels = language === 'zh-CN' ? {plugins: '插件', more: '更多页面', prepare: '准备候选', source: '来源地址、目录或市场条目 ID', sha: '预期 SHA-256（可选）', from: '从来源准备安装', fixed: '固定修订与校验要求',
  failure: '插件操作失败，请展开技术详情查看原因。', details: '技术详情', update: '准备更新', stop: '停止', stopped: '插件操作已停止'} :
  {plugins: 'Plugins', more: 'More pages', prepare: 'Prepare candidate', source: 'Source URL, directory or market entry ID', sha: 'Expected SHA-256 (optional)', from: 'Prepare installation from a source', fixed: 'Pinned revision and verification requirements',
    failure: 'Plugin operation failed. Expand technical details for the reason.', details: 'Technical details', update: 'Prepare update', stop: 'Stop', stopped: 'Plugin operation stopped'};
const before = Buffer.from(o.beforeRegistry, 'base64'), checks = [], errors = [], hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const registry = () => JSON.parse(fs.readFileSync(registryFile)), delay = ms => new Promise(resolve => setTimeout(resolve, ms));
let win, guard, guardClosed, timer;
app.setName('Reverie plugin errors acceptance'); app.setPath('userData', path.join(runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot; delete process.env.VITE_DEV_SERVER_URL;
process.argv = [process.execPath, uiRoot, '--gui', '--project', project];
require(path.join(uiRoot, 'dist-electron/main.js'));
const evaluate = code => win.webContents.executeJavaScript(code, true);
const textElement = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(e=>e.textContent.trim()===${JSON.stringify(text)})`;
const field = text => `Array.from(document.querySelectorAll('.plugin-prepare label')).find(e=>e.textContent.trim()===${JSON.stringify(text)}).querySelector('input')`;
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
async function fill(code, value) {
  await click(code);
  win.webContents.sendInputEvent({type: 'keyDown', keyCode: 'A', modifiers: ['control']});
  win.webContents.sendInputEvent({type: 'keyUp', keyCode: 'A', modifiers: ['control']});
  win.webContents.sendInputEvent({type: 'keyDown', keyCode: 'Backspace'}); win.webContents.sendInputEvent({type: 'keyUp', keyCode: 'Backspace'});
  if (value) win.webContents.insertText(value);
  await wait(`(${code}).value===${JSON.stringify(value)}`, 'Native keyboard input delivered');
}
async function capture(label) {
  await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))'); await delay(100);
  fs.writeFileSync(path.join(root, `${phase}-${label}.png`), (await win.webContents.capturePage()).toPNG());
}
async function release() {if (guard) {guard.stdin.end('release\n'); const code = await guardClosed; guard = undefined; assert.equal(code, 0);}}
function checkCandidate() {
  const current = registry(); assert.equal(current.revision, JSON.parse(before).revision + 1);
  assert.equal(current.plugins[first.plugin_id].current, first.candidate.sha256); assert.equal(Object.keys(current.plugins[first.plugin_id].versions).length, 2);
  return current;
}
(async () => {
  try {
    timer = setTimeout(() => app.exit(1), 100000); await app.whenReady();
    for (let n = 0; n < 800; n++) {win = BrowserWindow.getAllWindows().find(w => w.getTitle() === 'Reverie'); if (win?.isVisible()) break; await delay(30);}
    assert(win?.isVisible()); win.setSize(1280, 900); win.focus(); win.webContents.focus();
    win.webContents.on('console-message', e => {if (/TypeError|ReferenceError|Uncaught/.test(e.message || '')) errors.push(e.message);});
    await wait('!!document.querySelector(".composer textarea") && !!window.reverie', 'Production renderer ready');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(hash(paths.kernelPath), kernelHash);
    if (!await evaluate(`!!(${textElement('.main-nav > button', labels.plugins)})`)) await click(`document.querySelector('.main-nav button[aria-label=${JSON.stringify(labels.more)}]')`);
    await click(textElement('.main-nav button,.page-navigation-row > button:first-child', labels.plugins));
    await wait(`document.querySelector('.plugin-detail')?.dataset.pluginId===${JSON.stringify(first.plugin_id)} && !document.querySelector('.plugins-page [role="status"]')`, 'Installed plugin selected');
    if (phase === 'failure-retry-cancel') {
      await click(textElement('.plugin-prepare > summary', labels.from));
      await fill(field(labels.source), source);
      await click(textElement('.plugin-prepare details > summary', labels.fixed)); await fill(field(labels.sha), '0'.repeat(64));
      await click(textElement('.plugin-prepare button', labels.prepare));
      await wait(`document.querySelector('.plugin-operation-error [role="alert"]')?.textContent===${JSON.stringify(labels.failure)}`, 'Localized real kernel rejection');
      const diagnostic = await evaluate(`document.querySelector('.plugin-operation-error pre').textContent`);
      assert.equal(diagnostic, "Error invoking remote method 'core:request': Error: Extension directory does not match its expected content SHA-256.");
      assert.equal(await evaluate(`document.querySelector('.plugin-operation-error details').open`), false);
      assert.equal(await evaluate(`document.querySelector('.plugin-operation-error [role="alert"]').textContent`), labels.failure);
      assert.equal(await evaluate(`document.body.innerText.includes(${JSON.stringify(diagnostic)})`), false);
      assert.deepEqual(fs.readFileSync(registryFile), before); await capture('failure-folded');
      await click('document.querySelector(\'.plugin-operation-error summary\')');
      await wait(`document.querySelector('.plugin-operation-error details').open && document.body.innerText.includes(${JSON.stringify(diagnostic)})`, 'Original rejection diagnostic expanded');
      await capture('failure-details'); checks.push({name: 'Actual SHA-256 rejection is localized and alerts only the summary; exact IPC diagnostic folds and expands', diagnostic});
      win.setSize(760, 760); await delay(100);
      const layout = await evaluate(`(()=>{const e=document.querySelector('.plugins-page');return {clientWidth:e.clientWidth,scrollWidth:e.scrollWidth}})()`);
      assert(layout.scrollWidth <= layout.clientWidth + 1, JSON.stringify(layout)); await capture('narrow-details'); win.setSize(1280, 900);
      await fill(field(labels.sha), ''); await click(textElement('.plugin-prepare button', labels.prepare));
      await wait(`!document.querySelector('.plugins-page [role="alert"]') && !document.querySelector('.plugins-page [role="status"]') && document.querySelectorAll('.plugin-candidate-choice option').length===1 && document.querySelector('.plugin-candidate-choice option').textContent.includes('2.0.0')`, 'Retry prepares candidate');
      checkCandidate(); checks.push({name: 'Native keyboard correction and retry prepare one new candidate without activating it or changing the old registration'});
      const afterRetry = fs.readFileSync(registryFile);
      guard = spawn(helper, [path.join(path.dirname(registryFile), 'activation.lock')], {windowsHide: true, stdio: ['pipe', 'pipe', 'pipe']}); guardClosed = new Promise(resolve => guard.once('exit', resolve));
      await new Promise((resolve, reject) => {const lines = createInterface({input: guard.stdout}); lines.once('line', line => line === 'HELD' ? resolve() : reject(Error(line))); guard.once('error', reject);});
      await click(textElement('.plugin-version-actions button', labels.update));
      await wait(`!!(${textElement('.plugins-page [role="status"] button', labels.stop)})`, 'Update pending under held writer');
      await click(textElement('.plugins-page [role="status"] button', labels.stop));
      await wait(`document.querySelector('.plugin-operation-stopped [role="status"]')?.textContent===${JSON.stringify(labels.stopped)} && !document.querySelector('.plugins-page [role="alert"]')`, 'Cancellation remains a localized status', 2500);
      assert.equal(guard.exitCode, null); assert.deepEqual(fs.readFileSync(registryFile), afterRetry); await release(); await capture('cancelled');
      checks.push({name: 'Completed cancellation remains status with exact registry bytes while the writer is held'});
    } else assert.equal(phase, 'restart');
    checkCandidate(); assert.deepEqual(errors, []); await capture('final');
    fs.writeFileSync(path.join(root, `${phase}-report.json`), JSON.stringify({passed: true, language, phase, checks, errors, kernel: paths.kernelPath, kernelHash, registry: registry()}, null, 2));
    clearTimeout(timer); app.quit();
  } catch (error) {
    clearTimeout(timer); await release().catch(() => {});
    fs.writeFileSync(path.join(root, `${phase}-failure.json`), JSON.stringify({error: error.stack, checks, errors}, null, 2));
    if (win && !win.isDestroyed()) {await capture('failure'); fs.writeFileSync(path.join(root, `${phase}-dom.txt`), await evaluate('document.body.innerText'));}
    console.error(error); app.exit(1);
  }
})();
