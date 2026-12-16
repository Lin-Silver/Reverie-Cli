const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const options = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const {root, uiRoot, executable, kernelHash, project, appRoot, runtimeRoot, registryFile, originalFile, damagedFile, first, second, beforeRegistry, originalHash} = options;
const phase = process.argv[3], checks = [], errors = [];
assert(['cancel', 'confirm', 'restart'].includes(phase));
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const registry = () => JSON.parse(fs.readFileSync(registryFile, 'utf8'));
const before = JSON.parse(Buffer.from(beforeRegistry, 'base64').toString('utf8'));
let win, timeout;
app.setName('Reverie plugin rollback acceptance');
app.setPath('userData', path.join(runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot;
process.argv = [process.execPath, uiRoot, '--gui', '--project', project];
require(path.join(uiRoot, 'dist-electron/main.js'));
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
const button = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(element=>element.textContent.trim()===${JSON.stringify(text)})`;
async function wait(expression, label) {
  fs.writeFileSync(path.join(root, `${phase}-last-phase.txt`), label);
  for (let count = 0; count < 800; count++) {if (await evaluate(expression)) return; await delay(40);}
  throw Error(`${label}: ${await evaluate('document.body.innerText.slice(-2000)')}`);
}
async function click(expression) {
  assert(win.isVisible());
  await wait(`!!(${expression}) && !(${expression}).disabled`, `Enabled target ${expression}`);
  await evaluate(`(${expression}).scrollIntoView({block:'center',inline:'nearest'})`); await delay(80);
  const p = await evaluate(`(()=>{const r=(${expression}).getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2),w:r.width,h:r.height,vw:innerWidth,vh:innerHeight}})()`);
  assert(p.w > 0 && p.h > 0 && p.x >= 0 && p.x < p.vw && p.y >= 0 && p.y < p.vh);
  for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({type, x: p.x, y: p.y, button: 'left', clickCount: 1});
}
async function capture(name) {await delay(150); fs.writeFileSync(path.join(root, `${phase}-${name}.png`), (await win.webContents.capturePage()).toPNG());}
function contentPreserved() {assert.equal(hash(originalFile), originalHash); assert.equal(fs.readFileSync(damagedFile, 'utf8'), 'CORRUPT_CURRENT_SURFACE');}
function unchanged() {assert.equal(fs.readFileSync(registryFile).toString('base64'), beforeRegistry); contentPreserved();}
(async () => {
  try {
    timeout = setTimeout(() => {fs.writeFileSync(path.join(root, `${phase}-timeout.txt`), 'Exceeded 180 seconds'); app.exit(1);}, 180000);
    await app.whenReady();
    for (let i = 0; i < 800; i++) {win = BrowserWindow.getAllWindows().find(w => w.getTitle() === 'Reverie'); if (win) break; await delay(40);}
    assert(win); win.webContents.on('console-message', event => {if (/TypeError|ReferenceError|Uncaught/.test(event.message || '')) errors.push(event.message);});
    for (let i = 0; i < 800 && !win.isVisible(); i++) await delay(40);
    assert(win.isVisible()); win.focus(); win.webContents.focus();
    await wait('!!window.reverie && !!document.querySelector(".composer textarea")', 'Production renderer ready');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(hash(paths.kernelPath), kernelHash);
    if (!await evaluate(`!!(${button('.main-nav > button', '插件')})`)) await click('document.querySelector(\'.main-nav button[aria-label="更多页面"]\')');
    await click(button('.main-nav button,.page-navigation-row > button:first-child', '插件'));
    await wait(`document.querySelector('.plugin-detail')?.dataset.pluginId===${JSON.stringify(first.plugin_id)} && !document.querySelector('.plugins-page [role="status"]')`, 'Real installed plugin visible');
    if (phase === 'restart') {
      const current = registry(); assert.equal(current.revision, before.revision + 1); assert.equal(current.plugins[first.plugin_id].current, first.candidate.sha256);
      const reply = await evaluate(`window.reverie.request('listPlugins',{projectRoot:${JSON.stringify(project)}})`);
      assert.equal(reply.plugins.records[0].active_sha256, first.candidate.sha256); contentPreserved();
      await capture('restored'); checks.push('A third production Electron launch retains the recovered version and both package contents');
    } else {
      unchanged(); await click(button('.plugin-version-actions button', '回退'));
      await wait('!!document.querySelector(".plugin-review-dialog")', 'Rollback review visible despite corrupt current package');
      assert.equal(await evaluate('document.querySelector(".plugin-review-dialog h2").textContent'), '回退到上一版本');
      assert.equal(await evaluate(`document.querySelector('.plugin-review-dialog').innerText.includes(${JSON.stringify(first.candidate.sha256)})`), true);
      assert.equal(await evaluate('document.querySelectorAll(".plugin-review-checks input").length'), 2);
      assert.equal(await evaluate('document.querySelector(".plugin-review-dialog button[type=submit]").disabled'), true);
      await capture('review'); unchanged();
      if (phase === 'cancel') {
        await click(button('.plugin-review-dialog button', '取消')); await wait('!document.querySelector(".plugin-review-dialog")', 'Cancel closes review');
        unchanged(); checks.push('Startup, inspected previous-version/profile review and native-pointer cancellation preserve activation bytes');
      } else {
        await click('document.querySelectorAll(".plugin-review-checks input")[1]');
        assert.equal(await evaluate('document.querySelector(".plugin-review-dialog button[type=submit]").disabled'), true);
        unchanged(); await click('document.querySelectorAll(".plugin-review-checks input")[0]');
        await click('document.querySelector(".plugin-review-dialog button[type=submit]")');
        await wait(`!document.querySelector('.plugin-review-dialog') && !document.querySelector('.plugins-page [role="status"]') && document.querySelector('.plugin-selector.selected small')?.innerText.includes('1.0.0')`, 'Approved rollback result delivered');
        assert.equal(registry().revision, before.revision + 1); assert.equal(registry().plugins[first.plugin_id].current, first.candidate.sha256);
        assert.equal(registry().plugins[first.plugin_id].previous, second.candidate.sha256); assert.equal(registry().plugins[first.plugin_id].hooks_enabled, false);
        contentPreserved(); await capture('recovered');
        checks.push('A second Electron launch requires separate profile approval and acknowledgment; real main/preload/SDK restores previous with exactly one revision and Hooks off');
        const restored = fs.readFileSync(registryFile);
        await click(button('.plugin-version-actions button', '回退')); await wait('!!document.querySelector(".plugin-review-dialog")', 'Damaged target review');
        const count = await evaluate('document.querySelectorAll(".plugin-review-checks input").length');
        for (let index = 0; index < count; index++) await click(`document.querySelectorAll('.plugin-review-checks input')[${index}]`);
        await click('document.querySelector(".plugin-review-dialog button[type=submit]")');
        await wait(`document.querySelector('.plugins-page [role="alert"]')?.textContent.includes('no longer matches its verified content')`, 'Damaged previous target refusal reaches renderer');
        assert.deepEqual(fs.readFileSync(registryFile), restored); contentPreserved(); await capture('refused');
        checks.push('A subsequent native-pointer rollback to the damaged target is refused with a visible error and byte-identical activation');
      }
    }
    assert.deepEqual(errors, []); assert.equal(hash(executable), kernelHash);
    fs.writeFileSync(path.join(root, `${phase}-report.json`), JSON.stringify({passed: true, phase, checks, errors, kernel: {path: paths.kernelPath, sha256: kernelHash}, registry: registry()}, null, 2));
    clearTimeout(timeout); app.quit();
  } catch (error) {
    clearTimeout(timeout); fs.writeFileSync(path.join(root, `${phase}-failure.json`), JSON.stringify({passed: false, error: error.stack, checks, errors}, null, 2));
    if (win && !win.isDestroyed()) {await capture('failure'); fs.writeFileSync(path.join(root, `${phase}-failure-dom.txt`), await evaluate('document.body.innerText'));}
    console.error(error); app.exit(1);
  }
})();
