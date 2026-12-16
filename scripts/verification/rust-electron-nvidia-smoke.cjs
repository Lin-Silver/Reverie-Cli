const {app, BrowserWindow} = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const {DatabaseSync} = require('node:sqlite');

// Exercise the production renderer/preload/main/kernel and actual loopback HTTP.
// The fixture credentials and all writes belong to a fresh project-local directory.
const repository = path.resolve(__dirname, '../..'), uiRoot = path.join(repository, 'ReverieCli-ui');
const {executable, root, projectRoot, appRoot, runtimeRoot, configFile, databasePath, older, before, current, origin, model, key, kernelHash} = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const config = () => JSON.parse(fs.readFileSync(configFile, 'utf8'));
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const checks = [], errors = [];
let win, timeout;
app.setName('Reverie NVIDIA acceptance');
app.setPath('userData', path.join(runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot;
process.argv = [process.execPath, uiRoot, '--gui', '--project', projectRoot];
require(path.join(uiRoot, 'dist-electron/main.js'));
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
const diagnostic = (phase, detail = {}) => fs.appendFileSync(path.join(root, 'input-events.jsonl'), JSON.stringify({phase, ...detail}) + '\n');
async function wait(expression, label) {
  fs.writeFileSync(path.join(root, 'last-phase.txt'), label);
  for (let count = 0; count < 650; count++) {if (await evaluate(expression)) return; await delay(40);}
  throw new Error(`${label}: ${await evaluate('document.body.innerText.slice(-2000)')}`);
}
async function click(expression) {
  assert(win.isVisible(), 'Native input requires the production window to be visible');
  await wait(`!!(${expression}) && !(${expression}).disabled`, `Visible enabled target ${expression}`);
  await evaluate(`(${expression}).scrollIntoView({block:'center',inline:'nearest'})`);
  await delay(100);
  const bounds = await evaluate(`(()=>{const r=(${expression}).getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2),width:r.width,height:r.height,viewportWidth:innerWidth,viewportHeight:innerHeight}})()`);
  assert(bounds.width > 0 && bounds.height > 0);
  assert(bounds.x >= 0 && bounds.x < bounds.viewportWidth && bounds.y >= 0 && bounds.y < bounds.viewportHeight, 'Native pointer target must be inside the viewport');
  win.webContents.sendInputEvent({type: 'mouseDown', x: bounds.x, y: bounds.y, button: 'left', clickCount: 1});
  win.webContents.sendInputEvent({type: 'mouseUp', x: bounds.x, y: bounds.y, button: 'left', clickCount: 1});
}
async function input(selector, value) {
  diagnostic('input-start', {selector, window: {visible: win.isVisible(), focused: win.isFocused(), webFocused: win.webContents.isFocused()}});
  await click(`document.querySelector(${JSON.stringify(selector)})`);
  diagnostic('pointer-returned', {selector});
  await wait(`document.activeElement===document.querySelector(${JSON.stringify(selector)})`, 'Native pointer focused text field');
  diagnostic('focused', {selector, state: await evaluate(`(()=>{const el=document.querySelector(${JSON.stringify(selector)});return {value:el.value,start:el.selectionStart,end:el.selectionEnd,focused:document.activeElement===el}})()`)});
  win.webContents.sendInputEvent({type: 'keyDown', keyCode: 'A', modifiers: ['control']});
  diagnostic('select-all-keydown-returned', {selector});
  win.webContents.sendInputEvent({type: 'keyUp', keyCode: 'A', modifiers: ['control']});
  diagnostic('select-all-keyup-returned', {selector});
  diagnostic('selected', {selector, state: await evaluate(`(()=>{const el=document.querySelector(${JSON.stringify(selector)});return {value:el.value,start:el.selectionStart,end:el.selectionEnd,focused:document.activeElement===el,documentFocused:document.hasFocus(),list:el.getAttribute('list'),names:Array.from(el.list?.options||[]).map(o=>o.value)}})()`)});
  await win.webContents.insertText(value);
  diagnostic('insert-text-returned', {selector});
  diagnostic('inserted', {selector, state: await evaluate(`(()=>{const el=document.querySelector(${JSON.stringify(selector)});return {value:el.value,start:el.selectionStart,end:el.selectionEnd,focused:document.activeElement===el}})()`)});
  await wait(`document.querySelector(${JSON.stringify(selector)})?.value===${JSON.stringify(value)}`, 'Native text input readback');
  diagnostic('input-complete', {selector});
}
const button = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(button=>button.textContent.trim()===${JSON.stringify(text)})`;
async function capture(filename) {await delay(180); fs.writeFileSync(path.join(root, filename), (await win.webContents.capturePage()).toPNG());}
async function verifySettingsLayout(filename) {
  await wait('!!document.querySelector(".settings-page") && !!document.querySelector(\'section[aria-label="AiO"]\')', 'Settings layout ready');
  await wait('!document.getAnimations().some(animation=>animation.playState===\'running\' && Number.isFinite(animation.effect?.getTiming().iterations))', 'Settings animations settled');
  const layout = await evaluate(`(() => {
    const box = element => {const r = element.getBoundingClientRect();return {top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:r.width,height:r.height};};
    const panel = document.querySelector('section[aria-label="AiO"]');
    const scope = document.querySelector('select[aria-label="配置范围"]');
    const content = document.querySelector('.settings-content');
    const nav = document.querySelector('.settings-nav');
    const before = box(nav);
    content.scrollTop = content.scrollHeight;
    const after = box(nav);
    content.scrollTop = 0;
    return {viewport:{width:innerWidth,height:innerHeight},page:box(document.querySelector('.settings-page')),panel:box(panel),
      action:box(panel.querySelector('button')),scope:box(scope),background:getComputedStyle(panel).backgroundColor,
      navigationBefore:before,navigationAfter:after};
  })()`);
  fs.writeFileSync(path.join(root, `${filename}.json`), JSON.stringify(layout, null, 2));
  await capture(`${filename}.png`);
  assert(layout.page.top >= 0 && layout.page.bottom <= layout.viewport.height, 'The complete Settings page must fit the viewport');
  assert(layout.page.left >= 0 && layout.page.right <= layout.viewport.width, 'The complete Settings page must fit the viewport horizontally');
  assert(layout.panel.left >= layout.page.left && layout.panel.right <= layout.page.right, 'The AiO card must stay within Settings');
  assert(layout.panel.top >= layout.page.top && layout.panel.bottom <= layout.page.bottom, 'AiO controls must be visible in the Settings scroll area');
  assert(layout.action.height >= 30 && layout.scope.height >= 30, 'AiO and configuration-scope controls need usable click targets');
  assert(layout.scope.left >= layout.page.left && layout.scope.right <= layout.page.right && layout.scope.top >= layout.page.top && layout.scope.bottom <= layout.page.bottom, 'Configuration scope must be visible within Settings');
  assert(!['transparent', 'rgba(0, 0, 0, 0)'].includes(layout.background), 'The AiO card must inherit a visible theme surface');
  assert.deepEqual(layout.navigationAfter, layout.navigationBefore, 'Scrolling settings content must leave navigation fixed');
}
async function readConfig(id) {return evaluate(`window.reverie.request('getConversationConfig',{projectRoot:${JSON.stringify(projectRoot)},sessionId:${JSON.stringify(id)}}).then(reply=>reply.configuration)`);}
async function send(text, answer) {
  await wait('!document.querySelector(".send-behavior") && document.querySelector(".composer textarea")?.value===\'\'', 'Composer ready');
  await input('.composer textarea', text);
  win.webContents.sendInputEvent({type: 'keyDown', keyCode: 'Enter'});
  win.webContents.sendInputEvent({type: 'keyUp', keyCode: 'Enter'});
  await wait(`document.body.innerText.includes(${JSON.stringify(answer)}) && !document.querySelector('.send-behavior')`, 'Actual provider reply delivered');
}

(async () => {
  try {
    assert.equal(path.basename(path.dirname(executable)), 'release');
    timeout = setTimeout(() => {fs.writeFileSync(path.join(root, 'timeout.txt'), 'Electron verification exceeded 180 seconds'); app.exit(1);}, 180000);
    await app.whenReady();
    for (let i = 0; i < 650; i++) {win = BrowserWindow.getAllWindows().find(candidate => candidate.getTitle() === 'Reverie'); if (win) break; await delay(40);}
    assert(win); win.webContents.on('console-message', event => {if (/TypeError|ReferenceError/.test(event.message || '')) errors.push(event.message);});
    fs.writeFileSync(path.join(root, 'last-phase.txt'), 'Visible production window');
    for (let i = 0; i < 650 && !win.isVisible(); i++) await delay(40);
    assert(win.isVisible(), 'Production ready-to-show must reveal the window before native input');
    win.focus(); win.webContents.focus();
    await wait('!!window.reverie && !!document.querySelector(".composer textarea")', 'Production renderer ready');
    const paths = await evaluate('window.reverie.paths()'); assert.equal(hash(fs.readFileSync(paths.kernelPath)), kernelHash);
    await wait('document.querySelector(".conversation-header strong")?.textContent===\'NVIDIA GUI current\'', 'Seeded current conversation selected');
    checks.push('Production Electron renderer/preload/main uses the exact release kernel and selected persisted conversation');
    await click('document.querySelector(".footer-settings")');
    await verifySettingsLayout('settings-layout');
    const originalSize = win.getContentSize();
    win.setContentSize(1100, 760); await delay(180);
    await verifySettingsLayout('settings-layout-compact');
    win.setContentSize(...originalSize); await delay(180);
    checks.push('AiO and configuration scope use visible themed controls inside the viewport, with fixed navigation at default and compact window sizes');
    await click(button('button', '模型与提供商'));
    await click(button('.provider-tabs button', 'NVIDIA'));
    await wait('document.querySelectorAll(".settings-model-card").length===12', 'Twelve built-in NVIDIA cards');
    await input('.provider-config label input[type=text]', origin + '/nvidia/v1');
    await click('document.querySelector(".provider-config .api-key-environment-field button")');
    await wait('!!document.querySelector("datalist option[value=REVERIE_NVIDIA_GUI_KEY]")', 'Native environment name suggestion');
    await input('.provider-config .api-key-environment-field input', 'REVERIE_NVIDIA_GUI_KEY');
    await click('document.querySelector(".provider-config .section-heading button")');
    await wait(`window.reverie.request('getModelSources').then(r=>r.models.sources.find(s=>s.id==='nvidia').config.values.api_key_env==='REVERIE_NVIDIA_GUI_KEY')`, 'Saved connection settings');
    assert.equal(config().nvidia.api_key_env, 'REVERIE_NVIDIA_GUI_KEY'); assert(!JSON.stringify(config()).includes(key));
    checks.push('Actual NVIDIA settings shows twelve profiles, saves API URL and environment reference without serializing its secret');
    await capture('nvidia-settings.png');
    await click('document.querySelector(".footer-settings")');
    await click('document.querySelector(".model-trigger")');
    await click(`Array.from(document.querySelectorAll('.model-picker-sources button')).find(b=>b.querySelector('span')?.textContent==='NVIDIA')`);
    await click(button('.model-picker-sources button', '刷新目录'));
    await wait('document.querySelector(\'.model-option-list[data-source="nvidia"]\')?.querySelectorAll("button").length===2', 'Source-bound real catalog refresh');
    assert.equal(config().active_model_source, 'standard');
    checks.push('Refreshing the selected NVIDIA tab contacts only its authenticated catalog and does not activate it');
    await click(`Array.from(document.querySelectorAll('.model-option-list[data-source="nvidia"] button')).find(b=>b.innerText.includes('MiniMax M3.1 Flash'))`);
    await wait('!!document.querySelector(\'.model-option-list[aria-label="思考程度"]\')', 'Profile thinking picker');
    await capture('nvidia-thinking.png');
    await click(`Array.from(document.querySelectorAll('.model-option-list[aria-label="思考程度"] button')).find(b=>/xhigh/i.test(b.innerText))`);
    await wait('!document.querySelector(".model-picker") && document.querySelector(".model-trigger")?.innerText.includes("MiniMax")', 'NVIDIA model selected');
    const selected = await readConfig(current);
    assert.equal(selected.model_ref.source, 'nvidia'); assert.equal(selected.model_ref.model, model);
    assert.equal(selected.provider_settings.reasoning_effort, 'xhigh'); assert.deepEqual(await readConfig(older), before);
    await send('GUI_XHIGH 中文 😀', 'NVIDIA_GUI_xhigh_CONFIRMED');
    checks.push('Native model/thinking selection updates only the current conversation and sends MiniMax xhigh through actual HTTP');
    await click('document.querySelector(".reasoning-trigger")');
    await click(`Array.from(document.querySelectorAll('.reasoning-menu button')).find(b=>b.querySelector('strong')?.textContent==='高')`);
    await wait(`window.reverie.request('getConversationConfig',{sessionId:${JSON.stringify(current)}}).then(r=>r.configuration.provider_settings.reasoning_effort==='high')`, 'Conversation reasoning changed');
    assert.equal(config().active_model_source, 'standard', 'Conversation selection must not silently change new-conversation defaults');
    assert.deepEqual(await readConfig(older), before);
    await click('document.querySelector(".footer-settings")');
    await click('document.querySelector(\'select[aria-label="配置范围"]\')');
    for (const keyCode of ['End', 'Enter']) {
      win.webContents.sendInputEvent({type: 'keyDown', keyCode});
      win.webContents.sendInputEvent({type: 'keyUp', keyCode});
    }
    await wait('document.querySelector(\'select[aria-label="配置范围"]\')?.value===\'workspace\'', 'Explicit workspace-default scope selected');
    await click(button('button', '模型与提供商'));
    await click(button('.provider-tabs button', 'NVIDIA'));
    await click(`Array.from(document.querySelectorAll('.settings-model-card .model-card-main')).find(b=>b.innerText.includes('MiniMax M3.1 Flash'))`);
    await wait('document.querySelector(".model-trigger")?.innerText.includes("MiniMax")', 'Workspace-default NVIDIA model selected');
    await click('document.querySelector(".reasoning-trigger")');
    await click(`Array.from(document.querySelectorAll('.reasoning-menu button')).find(b=>b.querySelector('strong')?.textContent==='高')`);
    assert.equal(config().active_model_source, 'nvidia');
    assert.deepEqual(await readConfig(older), before);
    assert.equal((await readConfig(current)).provider_settings.reasoning_effort, 'high');
    checks.push('Conversation-only changes preserve defaults; explicit workspace-default selection activates NVIDIA without rewriting existing conversations');
    await capture('nvidia-defaults.png');
    await click('document.querySelector(".footer-settings")');
    await click('document.querySelector(".new-chat-button")');
    await wait('document.querySelector(".conversation-header strong")?.textContent!==\'NVIDIA GUI current\' && document.querySelector(".model-trigger")?.innerText.includes("MiniMax")', 'New conversation inherits NVIDIA');
    await send('GUI_HIGH_NEW', 'NVIDIA_GUI_high_CONFIRMED');
    assert.deepEqual(await readConfig(older), before);
    checks.push('Reasoning footer change and GUI new conversation inherit high while the earlier standard snapshot stays independent');
    await capture('nvidia-result.png'); assert.deepEqual(errors, []);
    const db = new DatabaseSync(path.toNamespacedPath(databasePath), {readOnly: true});
    try {
      const rows = db.prepare('SELECT payload FROM messages ORDER BY rowid').all();
      const messages = rows.map(row => JSON.parse(row.payload));
      assert.deepEqual(messages.filter(message => message.role === 'user').map(message => message.content), ['GUI_XHIGH 中文 😀', 'GUI_HIGH_NEW']);
      assert(!fs.readFileSync(path.toNamespacedPath(databasePath)).includes(Buffer.from(key)));
    } finally {db.close();}
    assert.equal(hash(fs.readFileSync(executable)), kernelHash);
    const report = {passed: true, checks, errors, kernel: {executable, sha256: kernelHash},
      build: JSON.parse(fs.readFileSync(path.join(uiRoot, 'dist-electron/reverie-build.json'), 'utf8')),
      scope: 'Production Electron and release Rust, native pointer/text events, loopback catalog/inference and SQLite; not packaged or external NVIDIA service/model quality'};
    fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
    clearTimeout(timeout); app.quit();
  } catch (error) {
    clearTimeout(timeout);
    const failure = {passed: false, error: String(error.stack || error)};
    fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify(failure, null, 2));
    if (win && !win.isDestroyed()) {await capture('failure.png'); fs.writeFileSync(path.join(root, 'failure-dom.txt'), await evaluate('document.body.innerText'));}
    console.error(error); app.exit(1);
  }
})();
