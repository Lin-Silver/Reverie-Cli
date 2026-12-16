const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {root, uiRoot, executable, kernelHash, projectRoot, runtimeRoot, digest, version, target, registryFile, beforeRegistry, beforeRemaining} = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const phase = process.argv[3], checks = [], errors = [];
assert(['cancel', 'confirm'].includes(phase));
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
let win, timeout;
app.setName('Reverie semantic cleanup acceptance');
app.setPath('userData', path.join(runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot;
process.argv = [process.execPath, uiRoot, '--gui', '--project', projectRoot];
require(path.join(uiRoot, 'dist-electron/main.js'));
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
async function wait(expression, label) {
  fs.writeFileSync(path.join(root, `${phase}-last-phase.txt`), label);
  for (let count = 0; count < 800; count++) {if (await evaluate(expression)) return; await delay(40);}
  throw new Error(`${label}: ${await evaluate('document.body.innerText.slice(-2000)')}`);
}
async function click(expression) {
  assert(win.isVisible());
  await wait(`!!(${expression}) && !(${expression}).disabled`, `Enabled pointer target ${expression}`);
  await evaluate(`(${expression}).scrollIntoView({block:'center',inline:'nearest'})`); await delay(80);
  const point = await evaluate(`(()=>{const r=(${expression}).getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2),width:r.width,height:r.height,vw:innerWidth,vh:innerHeight}})()`);
  assert(point.width > 0 && point.height > 0 && point.x >= 0 && point.x < point.vw && point.y >= 0 && point.y < point.vh);
  for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({type, x: point.x, y: point.y, button: 'left', clickCount: 1});
}
const button = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(element=>element.textContent.trim()===${JSON.stringify(text)})`;
async function capture(name) {await delay(150); fs.writeFileSync(path.join(root, `${phase}-${name}.png`), (await win.webContents.capturePage()).toPNG());}
function preserved() {
  assert.equal(fs.readFileSync(registryFile).toString('base64'), beforeRegistry);
  assert.equal(hash(fs.readFileSync(path.join(target, 'embedding/model.onnx'))), beforeRemaining);
  assert(!fs.existsSync(path.join(target, 'manifest.json')));
}
(async () => {
  try {
    timeout = setTimeout(() => {fs.writeFileSync(path.join(root, `${phase}-timeout.txt`), 'Exceeded 180 seconds'); app.exit(1);}, 180000);
    await app.whenReady();
    for (let i = 0; i < 800; i++) {win = BrowserWindow.getAllWindows().find(candidate => candidate.getTitle() === 'Reverie'); if (win) break; await delay(40);}
    assert(win); win.webContents.on('console-message', event => {if (/TypeError|ReferenceError|Uncaught/.test(event.message || '')) errors.push(event.message);});
    for (let i = 0; i < 800 && !win.isVisible(); i++) await delay(40);
    assert(win.isVisible()); win.focus(); win.webContents.focus();
    await wait('!!window.reverie && !!document.querySelector(".composer textarea")', 'Production renderer ready');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(hash(fs.readFileSync(paths.kernelPath)), kernelHash);
    preserved();
    if (!await evaluate(`!!(${button('.main-nav > button', '上下文引擎')})`)) await click('document.querySelector(\'.main-nav button[aria-label="更多页面"]\')');
    await click(button('.main-nav button,.page-navigation-row > button:first-child', '上下文引擎'));
    await wait(`document.querySelector('.context-resources')?.innerText.includes(${JSON.stringify(version)})`, 'Persisted pending cleanup visible');
    assert.equal(await evaluate('document.querySelector(".context-resources").innerText.includes("等待重试删除")'), true);
    assert.equal(await evaluate('document.querySelector(".context-resources").innerText.includes("等待内核重启")'), false);
    assert.equal(await evaluate(`(${button('.context-resources button', '启用')}).disabled`), true);
    preserved(); checks.push('Startup and inventory show pending cleanup without changing the registry or partial files; activation stays disabled');
    await click(button('.context-resources button', '重试删除'));
    await wait('document.querySelector("dialog.context-remove")?.open===true', 'Explicit retry confirmation visible');
    assert.equal(await evaluate('document.querySelector("dialog.context-remove").innerText.includes("启动时不会自动清理")'), true);
    await capture('confirmation');
    if (phase === 'cancel') {
      await click(button('dialog.context-remove button', '取消'));
      await wait('!document.querySelector("dialog.context-remove")', 'Native cancel closes confirmation');
      await click(button('.context-engine-page header button', '刷新'));
      await wait(`document.querySelector('.context-resources')?.innerText.includes(${JSON.stringify(version)})`, 'Cancelled retry remains visible');
      preserved(); await capture('preserved'); checks.push('Native cancel and refresh preserve both the pending identity and partial files');
    } else {
      await click(button('dialog.context-remove button', '确认删除'));
      await wait(`!document.querySelector('dialog.context-remove') && !document.querySelector('.context-resources')?.innerText.includes(${JSON.stringify(version)}) && document.body.innerText.includes('操作完成')`, 'Confirmed retry completes through real SDK');
      const record = JSON.parse(fs.readFileSync(registryFile, 'utf8'));
      assert.equal(record.revision, 8); assert.equal(record.current, null); assert.equal(record.previous, null);
      assert(!record.pending_cleanup); assert.deepEqual(record.pending_removal, []); assert(!fs.existsSync(target));
      assert.deepEqual(fs.readdirSync(path.dirname(target)), []);
      const inventory = await evaluate(`window.reverie.request('getSemanticResources',{projectRoot:${JSON.stringify(projectRoot)}})`);
      assert.deepEqual(inventory.semantic.records, []); assert.deepEqual(inventory.semantic.inventory_errors, []);
      await capture('removed'); checks.push('After a second actual Electron launch, native confirmation deletes only the reviewed remaining resource and clears its record with one revision increment');
    }
    assert.deepEqual(errors, []); assert.equal(hash(fs.readFileSync(executable)), kernelHash);
    fs.writeFileSync(path.join(root, `${phase}-report.json`), JSON.stringify({passed: true, phase, checks, errors, digest,
      kernel: {path: paths.kernelPath, sha256: kernelHash}, build: JSON.parse(fs.readFileSync(path.join(uiRoot, 'dist-electron/reverie-build.json'), 'utf8'))}, null, 2));
    clearTimeout(timeout); app.quit();
  } catch (error) {
    clearTimeout(timeout);
    fs.writeFileSync(path.join(root, `${phase}-failure.json`), JSON.stringify({passed: false, error: String(error.stack || error), checks, errors}, null, 2));
    if (win && !win.isDestroyed()) {await capture('failure'); fs.writeFileSync(path.join(root, `${phase}-failure-dom.txt`), await evaluate('document.body.innerText'));}
    console.error(error); app.exit(1);
  }
})();
