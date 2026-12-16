const {app, BrowserWindow, screen} = require('electron');
const assert = require('node:assert/strict'), fs = require('node:fs'), path = require('node:path');
const options = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const {root, uiRoot, projectRoot, runtimeRoot, phase, suite} = options;
app.setName('Reverie GUI quality verification'); app.setPath('userData', path.join(runtimeRoot, 'quality-user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = runtimeRoot;
process.argv = [process.execPath, uiRoot, '--gui', '--project', projectRoot];
require(path.join(uiRoot, 'dist-electron/main.js'));
let win; const captures = [], checks = [], errors = [], delay = ms => new Promise(resolve => setTimeout(resolve, ms));
async function evaluate(code) {
  let timeout;
  try { return await Promise.race([win.webContents.executeJavaScript(code, true), new Promise((_,reject)=>{timeout=setTimeout(()=>reject(new Error('Renderer evaluation timed out: '+code.slice(0,160))),15000);})]); }
  finally { clearTimeout(timeout); }
}
const write = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2) + '\n');
async function wait(expression, label) { for (let attempt = 0; attempt < 400; attempt++) { if (await evaluate(expression)) return; await delay(50); } throw new Error(label + ': ' + await evaluate('document.body.innerText.slice(-1500)')); }
async function settle() { await evaluate('document.fonts.ready.then(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))))'); await delay(180); }
async function click(expression) {
  await wait(`!!(${expression})&&!(${expression}).disabled`, 'Enabled target');
  await evaluate(`(${expression}).scrollIntoView({block:'center',inline:'nearest'})`); await settle();
  const point = await evaluate(`(()=>{const n=${expression},r=n.getBoundingClientRect(),x=r.x+r.width/2,y=r.y+r.height/2,h=document.elementFromPoint(x,y);return{x,y,hit:!!h&&(h===n||n.contains(h))};})()`);
  assert(point.hit, 'Target must be reachable by a real renderer pointer: ' + expression);
  win.webContents.sendInputEvent({type: 'mouseDown', x: Math.round(point.x), y: Math.round(point.y), button: 'left', clickCount: 1});
  win.webContents.sendInputEvent({type: 'mouseUp', x: Math.round(point.x), y: Math.round(point.y), button: 'left', clickCount: 1}); await settle();
}
async function escape() { win.webContents.sendInputEvent({type:'keyDown', keyCode:'Escape'}); win.webContents.sendInputEvent({type:'keyUp', keyCode:'Escape'}); await settle(); }
async function expandSidebar() { if (await evaluate('document.querySelector(".app-shell").classList.contains("sidebar-collapsed")')) await click('Array.from(document.querySelectorAll(".topbar button")).find(n=>n.getAttribute("aria-label")?.startsWith("展开左侧栏"))'); }
const button = (selector, text) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(n=>n.textContent.trim()===${JSON.stringify(text)})`;
async function capture(name) {
  write('probe-progress.json', {stage:name,time:new Date().toISOString()});
  await settle();
  const geometry = await evaluate(`(()=>{
    const bounds=n=>{const r=n.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height,right:r.right,bottom:r.bottom};};
    const visible=n=>{const r=n.getBoundingClientRect();if(r.width<=0||r.height<=0)return false;let top=0,bottom=innerHeight,left=0,right=innerWidth;for(let p=n.parentElement;p;p=p.parentElement){const s=getComputedStyle(p),b=p.getBoundingClientRect();if(/auto|scroll|hidden|clip/.test(s.overflowY)){top=Math.max(top,b.top);bottom=Math.min(bottom,b.bottom);}if(/auto|scroll|hidden|clip/.test(s.overflowX)){left=Math.max(left,b.left);right=Math.min(right,b.right);}}return r.top>=top-.5&&r.bottom<=bottom+.5&&r.left>=left-.5&&r.right<=right+.5;};
    const selectors=['.app-shell','.sidebar','.main-area','.content-area','.chat-view','.conversation-top','.conversation-header','.conversation-header > div:first-child','.transcript','.message-column','.message-avatar','.topbar','.sidebar-drag','.main-nav','.main-nav button','.project-list','.virtual-session-list','.virtual-session-row','.session-item','.composer textarea','.composer-toolbar','.model-option-list > button','.settings-nav button','.setting-row'];
    const elements=selectors.flatMap(selector=>Array.from(document.querySelectorAll(selector)).map(n=>({selector,text:n.textContent.trim().slice(0,80),rect:bounds(n),fullyVisible:visible(n),fontSize:getComputedStyle(n).fontSize,overflowX:n.scrollWidth>n.clientWidth+2})));
    const scrollContainers=Array.from(document.querySelectorAll('.app-shell,.main-area,.content-area,.chat-view,.transcript,.conversation-top')).map(n=>({className:n.className,scrollLeft:n.scrollLeft,scrollWidth:n.scrollWidth,clientWidth:n.clientWidth}));
    return{viewport:{width:innerWidth,height:innerHeight,dpr:devicePixelRatio},preferences:{...document.documentElement.dataset},elements,scrollContainers,visibleSessions:elements.filter(n=>n.selector==='.session-item'&&n.fullyVisible).length,documentOverflow:document.documentElement.scrollWidth>innerWidth+1};
  })()`);
  const display = screen.getDisplayMatching(win.getBounds()), image = await win.webContents.capturePage(); assert(!image.isEmpty());
  fs.writeFileSync(path.join(root, name + '.png'), image.toPNG()); fs.writeFileSync(path.join(root, name + '.dom.txt'), await evaluate('document.body.innerText'));
  const record = {name, geometry, display:{id:display.id,scaleFactor:display.scaleFactor}, zoom:win.webContents.getZoomFactor(), image:image.getSize()};
  write(name + '.json', record); captures.push(record); return geometry;
}
const check = (name, passed, details) => checks.push({name, passed: Boolean(passed), details});
(async () => { try {
  await app.whenReady();
  for (let attempt = 0; attempt < 400; attempt++) { win = BrowserWindow.getAllWindows().find(window => window.getTitle() === 'Reverie'); if (win?.isVisible()) break; await delay(50); }
  assert(win?.isVisible(), 'A visible production Electron window is required');
  win.webContents.setBackgroundThrottling(false);
  win.webContents.on('console-message', event => { if (/TypeError|ReferenceError/.test(event.message || '')) errors.push(event.message); });
  await wait('!!window.reverie&&!!document.querySelector(".composer textarea")', 'Production GUI');
  for (const [width, height] of [[1100,760],[1500,960]]) {
    win.setContentSize(width,height); await settle();
    await expandSidebar();
    const prefix = width + 'x' + height;
    const chat = await capture(prefix + '-chat');
    const topbar = chat.elements.find(n => n.selector === '.topbar');
    check(prefix + ' compact topbar', topbar.rect.height <= 46, topbar.rect.height);
    const navigation = chat.elements.filter(n => n.selector === '.main-nav button');
    check(prefix + ' compact navigation', navigation.every(n => n.rect.height <= 34 && n.rect.height >= 24), navigation.map(n => n.rect.height));
    check(prefix + ' conversations remain visible', chat.visibleSessions >= 3, chat.visibleSessions);
    check(prefix + ' no document horizontal overflow', !chat.documentOverflow, chat.documentOverflow);
    check(prefix + ' sidebar does not cover content', chat.elements.find(n=>n.selector==='.sidebar').rect.right<=chat.elements.find(n=>n.selector==='.main-area').rect.x+1, chat.elements.filter(n=>['.sidebar','.main-area'].includes(n.selector)));
    await click('document.querySelector(".model-trigger")'); await wait('!!document.querySelector(".model-picker")', 'Model picker');
    const picker = await capture(prefix + '-model-picker');
    const modelRows = picker.elements.filter(n => n.selector === '.model-option-list > button');
    check(prefix + ' dense model list', modelRows.filter(n => n.fullyVisible).length >= 7, modelRows.filter(n => n.fullyVisible).length);
    await escape(); await wait('!document.querySelector(".model-picker")', 'Model picker dismissed');
    await click('document.querySelector(".footer-settings")'); await wait('!!document.querySelector(".settings-nav")', 'Settings');
    await capture(prefix + '-settings');
    await click(button('.settings-nav button', '模型与提供商'));
    await click(button('.provider-tabs button', 'OpenCode'));
    await wait('!!document.querySelector(".settings-model-card")', 'Real local catalog'); await capture(prefix + '-provider');
    check(prefix + ' catalog error absent', !(await evaluate('document.body.innerText.includes("error sending request")')), 'Live loopback service');
    await click(button('.main-nav button', '对话')); await wait('!!document.querySelector(".composer textarea")', 'Return to chat');
  }
  if (suite === 'boundary') {
    win.setContentSize(1100,760); await settle(); await expandSidebar();
    async function chooseFont(label) {
      await click('document.querySelector(".footer-settings")');
      await click(button('.settings-nav button','外观'));
      await click(button('.segmented-control button',label));
      await click(button('.main-nav button','对话'));
    }
    await chooseFont('紧凑');
    await evaluate(`(()=>{const list=document.querySelector('.virtual-session-list');list.scrollTop=list.scrollHeight;list.dispatchEvent(new Event('scroll',{bubbles:true}));})()`);await settle();
    const anchor=await evaluate(`(()=>{const list=document.querySelector('.virtual-session-list'),top=list.getBoundingClientRect().top;const row=[...list.querySelectorAll('.virtual-session-row')].find(n=>n.getBoundingClientRect().top>=top-.5);return{name:row.querySelector('.session-item').textContent,height:row.getBoundingClientRect().height,offset:row.getBoundingClientRect().top-top};})()`);
    await capture('boundary-bottom-compact');
    await chooseFont('大字体');
    const resized=await evaluate(`(()=>{const list=document.querySelector('.virtual-session-list'),row=[...list.querySelectorAll('.virtual-session-row')].find(n=>n.querySelector('.session-item').textContent===${JSON.stringify(anchor.name)});return row?{height:row.getBoundingClientRect().height,offset:row.getBoundingClientRect().top-list.getBoundingClientRect().top}:null;})()`);
    check('bottom anchor survives real font layout commit',resized&&Math.abs(resized.offset/resized.height-anchor.offset/anchor.height)<.04,{anchor,resized});
    await capture('boundary-bottom-large');
    const selectedName=await evaluate(`(()=>{const list=document.querySelector('.virtual-session-list'),bounds=list.getBoundingClientRect();return [...list.querySelectorAll('.virtual-session-row')].filter(row=>{const r=row.getBoundingClientRect();return r.top>=bounds.top-.5&&r.bottom<=bounds.bottom+.5;}).at(-1)?.querySelector('.session-item').textContent;})()`);
    assert(selectedName,'A fully visible session row must be selectable');
    await click(`Array.from(document.querySelectorAll('.virtual-session-row .session-item')).find(n=>n.textContent===${JSON.stringify(selectedName)})`);
    win.setContentSize(1080,700);await settle();
    const minimum=await capture('boundary-minimum-1080x700');
    const active=await evaluate(`(()=>{const list=document.querySelector('.virtual-session-list'),n=list.querySelector('.session-item.active');if(!n)return null;const a=list.getBoundingClientRect(),r=n.getBoundingClientRect();return{top:r.top,bottom:r.bottom,listTop:a.top,listBottom:a.bottom};})()`);
    check('unchanged active row survives minimum viewport',active&&active.top>=active.listTop-.5&&active.bottom<=active.listBottom+.5,active);
    check('minimum viewport has no horizontal overflow',!minimum.documentOverflow,minimum.documentOverflow);
    const trigger=`Array.from(document.querySelectorAll('.session-row')).find(n=>n.querySelector('.session-item')?.textContent===${JSON.stringify(selectedName)})?.querySelector('.session-more')`;
    await click(trigger);await click(button('.session-menu button','重命名'));
    await wait('!!document.querySelector(".rename-session-modal")','Rename opened from session menu');
    await click(button('.rename-session-modal button','取消'));
    check('rename dialog returns focus to its actual session trigger',await evaluate(`document.activeElement===(${trigger})`));
  }
  if (suite === 'matrix') {
    win.setContentSize(1100,760); await settle(); await expandSidebar();
    for (const [variant, variantLabel] of [['classic','经典界面'],['liquid-glass','Liquid Glass']]) {
      for (const [theme, themeLabel] of [['dark','深色'],['light','浅色']]) {
        for (const [font, fontLabel] of [['compact','紧凑'],['comfortable','舒适'],['large','大字体']]) {
          await click('document.querySelector(".footer-settings")');
          await click(button('.settings-nav button', '外观'));
          await click(`Array.from(document.querySelectorAll('.ui-variant-option')).find(n=>n.querySelector('strong')?.textContent===${JSON.stringify(variantLabel)})`);
          await wait(`document.documentElement.dataset.ui===${JSON.stringify(variant)}`, 'Applied visual variant');
          await click(`Array.from(document.querySelectorAll('.theme-card')).find(n=>n.querySelector('strong')?.textContent===${JSON.stringify(themeLabel)})`);
          await click(button('.segmented-control button', fontLabel));
          await wait(`document.documentElement.dataset.theme===${JSON.stringify(theme)}&&document.documentElement.dataset.fontSize===${JSON.stringify(font)}`, 'Applied theme and type size');
          const prefix = [variant,theme,font].join('-');
          const settings = await capture(prefix + '-appearance');
          check(prefix + ' settings fit viewport', !settings.documentOverflow, settings.scrollContainers);
          await click(button('.main-nav button', '对话')); await wait('!!document.querySelector(".composer textarea")', 'Matrix chat');
          const chat = await capture(prefix + '-chat');
          check(prefix + ' conversations remain visible', chat.visibleSessions >= 3, chat.visibleSessions);
          check(prefix + ' compact titlebar in both variants', chat.elements.find(n=>n.selector==='.topbar').rect.height<=46, chat.elements.find(n=>n.selector==='.topbar').rect.height);
          check(prefix + ' chat fit viewport', !chat.documentOverflow, chat.scrollContainers);
          const list = await evaluate(`(()=>{const l=document.querySelector('.virtual-session-list'),r=l.getBoundingClientRect(),p=l.closest('.project-list').getBoundingClientRect();return{height:r.height,available:p.bottom-r.top,rows:l.querySelectorAll('.virtual-session-row').length,rowHeight:l.querySelector('.virtual-session-row').getBoundingClientRect().height,contentHeight:l.querySelector('.session-row').getBoundingClientRect().height};})()`);
          check(prefix + ' measured session rows', Math.abs(list.rowHeight-list.contentHeight)<1&&list.height<=list.available+1, list);
          await evaluate(`document.querySelector('.virtual-session-list').scrollTop=1e6`); await settle();
          check(prefix + ' last conversation reachable', await evaluate(`Array.from(document.querySelectorAll('.session-title')).some(n=>n.textContent.startsWith('界面验收 001'))`), 'Scroll to end of 89 real sessions');
          await evaluate(`document.querySelector('.virtual-session-list').scrollTop=0`); await settle();
          await click('document.querySelector(".model-trigger")'); await wait('!!document.querySelector(".model-picker")', 'Matrix model picker');
          const models = await capture(prefix + '-models');
          check(prefix + ' model picker remains usable', models.elements.filter(n=>n.selector==='.model-option-list > button'&&n.fullyVisible).length>=5, models.elements.filter(n=>n.selector==='.model-option-list > button'&&n.fullyVisible).length);
          await escape();
        }
      }
    }
    await click('document.querySelector(".footer-settings")'); await click(button('.settings-nav button', '外观'));
    await click(`Array.from(document.querySelectorAll('.ui-variant-option')).find(n=>n.querySelector('strong')?.textContent==='经典界面')`);
    await click(`Array.from(document.querySelectorAll('.theme-card')).find(n=>n.querySelector('strong')?.textContent==='深色')`);
    await click(button('.segmented-control button', '舒适'));
    for (const label of ['通用','外观','对话显示','模型与提供商','生图模型','统计','关于']) {
      await click(button('.settings-nav button', label));
      await capture('settings-' + label + '-top');
      if (label === '生图模型') check('image catalog failure stays inline without a toast loop', await evaluate(`document.querySelectorAll('.toast.error').length===0`), await evaluate(`document.querySelector('.settings-content [role="alert"]')?.textContent||'Catalog available'`));
      await evaluate(`document.querySelector('.settings-content').scrollTop=1e6`); await settle();
      const bottom = await capture('settings-' + label + '-bottom');
      check('settings ' + label + ' no horizontal overflow', !bottom.documentOverflow&&!(await evaluate(`(()=>{const n=document.querySelector('.settings-content');return n.scrollWidth>n.clientWidth+2})()`)), bottom.scrollContainers);
    }
    for (const label of ['对话','工具','SubAgents','RATS','RTP 任务','技能','插件','上下文引擎','恢复','扩展市场','MCP']) {
      const pinned = button('.main-nav > button', label);
      if (await evaluate(`!!(${pinned})`)) await click(pinned);
      else {
        await click('document.querySelector(".page-navigation-more > button")');
        await click(`Array.from(document.querySelectorAll('.page-navigation-row > button:first-child')).find(n=>n.textContent.trim()===${JSON.stringify(label)})`);
      }
      await wait(`document.querySelector('.workspace-breadcrumb > span')?.textContent===${JSON.stringify(label)}`, 'Selected page ' + label);
      const page = await capture('page-' + label);
      check(label + ' page is visible without document overflow', !page.documentOverflow, page.scrollContainers);
    }
    await click('document.querySelector(".footer-settings")'); await click(button('.settings-nav button','模型与提供商')); await click(button('.provider-tabs button','OpenCode'));
    await fetch(options.fixtureOrigin + '/__quality__/catalog-error', {method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({enabled:true})});
    await click(button('.provider-settings button','刷新目录'));
    await wait('document.body.innerText.includes("503")', 'Visible catalog service failure');
    await capture('provider-catalog-error');
    await fetch(options.fixtureOrigin + '/__quality__/catalog-error', {method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({enabled:false})});
    await click(button('.provider-settings button','刷新目录')); await settle();
    await capture('provider-catalog-recovered');
  }
  if (suite === 'system') {
    win.setTitle('Reverie · GUI-TUI system acceptance');
    win.setContentSize(1100,760); await settle(); await expandSidebar(); win.show(); win.focus();
    await evaluate(`(()=>{window.__qualityImeEvents=[];for(const type of ['compositionstart','compositionupdate','compositionend','beforeinput','keydown'])document.addEventListener(type,event=>{if(event.target.matches?.('.composer textarea'))window.__qualityImeEvents.push({type,key:event.key,keyCode:event.keyCode,isComposing:event.isComposing,data:event.data,inputType:event.inputType});},true);})()`);
    write('system-ready.json',{pid:process.pid,title:win.getTitle(),time:new Date().toISOString(),displays:screen.getAllDisplays()});
    let lastLabel='';
    while (!fs.existsSync(path.join(root,'system-stop.json'))) {
      const requestFile=path.join(root,'system-capture.json');
      if (fs.existsSync(requestFile)) {
        const request=JSON.parse(fs.readFileSync(requestFile,'utf8'));
        assert(/^[a-z0-9-]{1,80}$/.test(request.label));
        if (request.label!==lastLabel) {
          const geometry=await capture(request.label);
          const display=screen.getDisplayMatching(win.getBounds());
          if (request.scale) check(request.label+' actual OS display scale',display.scaleFactor===request.scale&&geometry.viewport.dpr===request.scale&&win.webContents.getZoomFactor()===1,{displayScale:display.scaleFactor,dpr:geometry.viewport.dpr,zoom:win.webContents.getZoomFactor()});
          write(request.label+'-input.json',await evaluate(`({value:document.querySelector('.composer textarea')?.value,focused:document.activeElement?.className,events:window.__qualityImeEvents})`));
          lastLabel=request.label;
        }
      }
      await delay(250);
    }
    write('system-input.json',await evaluate(`({value:document.querySelector('.composer textarea')?.value,events:window.__qualityImeEvents})`));
  }
  check('renderer exceptions absent', errors.length === 0, errors);
  write('ui-report.json', {passed: checks.every(check => check.passed), phase, checks, captures, errors, build:JSON.parse(fs.readFileSync(path.join(uiRoot,'dist-electron/reverie-build.json'))), real_os_dpi_not_simulated:true, full_dpi_ime_platform_acceptance:false});
  app.quit();
} catch (error) {
  write('ui-failure.json', {error:String(error.stack || error), checks, captures:captures.map(capture => capture.name), errors});
    try { if (win && !win.isDestroyed()) { const image = await Promise.race([win.webContents.capturePage(),delay(2000).then(()=>null)]); if(image) fs.writeFileSync(path.join(root,'failure.png'),image.toPNG()); } } catch {}
    if (win && !win.isDestroyed()) win.destroy();
  console.error(error); process.exitCode = 1; app.quit();
}})();
