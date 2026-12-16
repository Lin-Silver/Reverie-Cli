const {app, BrowserWindow, ipcMain} = require('electron');
const assert = require('node:assert/strict'), fs = require('node:fs'), path = require('node:path');
const {DatabaseSync} = require('node:sqlite');
const options = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')), checks = [], ipc = [];
app.setName('Reverie user-question verification');
fs.mkdirSync(path.join(options.runtimeRoot, 'user-data'), {recursive: true});
app.setPath('userData', path.join(options.runtimeRoot, 'user-data'));
process.env.REVERIE_DESKTOP_RUNTIME_ROOT = options.runtimeRoot;
process.argv = [process.execPath, options.uiRoot, '--gui', '--project', options.projectRoot];
const handle = ipcMain.handle.bind(ipcMain);
ipcMain.handle = (channel, handler) => handle(channel, channel === 'core:request' ? async (event, action, payload) => {
  const record = {action, payload, utc: new Date().toISOString()}; ipc.push(record);
  try {const response = await handler(event, action, payload); record.type = response?.type; return response;}
  catch (error) {record.error = String(error); throw error;}
} : handler);
require(path.join(options.uiRoot, 'dist-electron/main.js'));
let win, paths, sessionId, assistantId;
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const evaluate = expression => win.webContents.executeJavaScript(expression, true);
const request = (action, payload = {}) => evaluate(`window.reverie.request(${JSON.stringify(action)},${JSON.stringify({projectRoot: options.projectRoot, ...payload})})`);
async function wait(expression, label) {
  for (let i = 0; i < 400; i++) {if (await evaluate(expression)) return; await pause(50);}
  throw new Error(`${label}: ${await evaluate('document.body.innerText.slice(-1800)')}`);
}
const capture = name => win.webContents.capturePage().then(image => fs.writeFileSync(path.join(options.outputRoot, `${options.phase}-${name}.png`), image.toPNG()));
const button = (selector, label) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(button=>button.textContent.trim()===${JSON.stringify(label)})`;
async function prompt(text) {
  await wait(`!document.querySelector('.send-behavior') && !document.querySelector('.user-question-panel') && document.querySelector('.composer textarea')?.value===''`, 'Prior turn did not finish');
  await evaluate(`document.querySelector('.composer textarea').focus()`); await win.webContents.insertText(text);
  win.webContents.sendInputEvent({type: 'keyDown', keyCode: 'Enter'}); win.webContents.sendInputEvent({type: 'keyUp', keyCode: 'Enter'});
}
async function question(text) {
  await wait(`document.querySelector('.user-question-panel h3')?.textContent===${JSON.stringify(`Question ${text}`)}`, 'Question did not appear');
  return evaluate(`window.__questionEvents.findLast(event=>event?.type==='user.question')`);
}
async function rejected(action, payload) {await assert.rejects(request(action, payload));}
async function finished(text) {
  await wait(`!document.querySelector('.user-question-panel') && !document.querySelector('.send-behavior') && document.body.innerText.includes(${JSON.stringify(`QUESTION_RESULT ${text}`)})`, 'Question result was not delivered');
  assert(!await evaluate(`!!document.querySelector('.user-question-panel [role=alert]')`));
}
function raw() {
  const db = new DatabaseSync(path.toNamespacedPath(paths.databasePath), {readOnly: true});
  try {return {integrity: db.prepare('PRAGMA integrity_check').all().map(row => ({...row})), messages: db.prepare('SELECT id,sequence,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(sessionId).map(row => ({...row})), tasks: db.prepare('SELECT id,state,request,result FROM task_runs WHERE session_id=? ORDER BY created_at,id').all(sessionId).map(row => ({...row}))};} finally {db.close();}
}
app.whenReady().then(async () => {
  try {
    for (let i = 0; i < 400; i++) {win = BrowserWindow.getAllWindows().find(window => window.getTitle() === 'Reverie'); if (win) break; await pause(25);}
    assert(win, 'The actual Reverie window must exist.');
    await wait(`!!window.reverie && !!document.querySelector('.composer textarea')`, 'Renderer did not initialize');
    await evaluate(`window.__questionEvents=[]; window.reverie.onEvent(message=>window.__questionEvents.push(message.event)); true`);
    paths = await evaluate('window.reverie.paths()');
    const state = (await request('getState')).state; assert.equal(state.core.implementation, 'rust');
    if (options.phase === 'aio') {
      await evaluate(`document.querySelector('.footer-settings').click()`);
      await wait(`!!${button('.aio-panel button', '启用 AiO')}`, 'AiO control unavailable');
      await evaluate(`${button('.aio-panel button', '启用 AiO')}.click()`);
      await wait(`!!${button('.aio-panel button', '打开 AiO 对话')}`, 'AiO did not enable');
      await evaluate(`${button('.aio-panel button', '打开 AiO 对话')}.click()`);
      await wait(`!!document.querySelector('.composer textarea') && !document.querySelector('.settings-page')`, 'AiO conversation did not open');
      assistantId = 'aio'; sessionId = 'aio-mainline';
      const session = await request('getSession', {sessionId, assistantId, select: false}); assert.equal(session.session.metadata.assistant_id, 'aio');
    } else sessionId = state.sessions.current_session_id;
    paths.databasePath = path.join(state.workspace.project_data_dir, 'conversations.sqlite3');
    if (options.phase === 'restart') {
      sessionId = options.pending.sessionId;
      const saved = await request('getSession', {sessionId});
      assert(!await evaluate(`!!document.querySelector('.user-question-panel')`), 'A dead question was presented as answerable.');
      await rejected('resolveUserInput', {questionId: options.pending.question.question_id, sessionId, runId: options.pending.question.run_id, answer: 'stale'});
      const before = raw();
      fs.writeFileSync(path.join(options.outputRoot, 'restart-state.json'), JSON.stringify({session: saved.session, raw: before}, null, 2));
      for (const message of options.pending.raw.messages) assert.deepEqual(before.messages.find(item => item.id === message.id), message, 'Restart changed a historical message.');
      assert(before.tasks.some(task => task.id === options.pending.question.run_id && task.state === 'interrupted'), 'Pending run was not interrupted for review.');
      await pause(500);
      const calls = await fetch(`${options.base}/_count`).then(response => response.json()); assert.equal(calls.count, options.requestCount, 'Restart replayed model work automatically.');
      checks.push('Cold Electron restart rejects the old question ID, preserves history and marks the pending run interrupted without replay.');
      await wait(`!!document.querySelector('.task-bar-resume')`, 'Explicit resume control is missing');
      await evaluate(`document.querySelector('.task-bar-resume').click()`);
      const next = await question('PENDING'); assert.notEqual(next.question_id, options.pending.question.question_id);
      await evaluate(`document.querySelector('.user-question-options label:first-child').click()`);
      await evaluate(`document.querySelector('.user-question-panel button[type=submit]').click()`); await finished('PENDING');
      checks.push('Explicit GUI resume issues a fresh question and receives its answer through the restarted Rust process.');
      await capture('resumed');
    } else if (options.phase === 'pending') {
      await prompt('PENDING'); const pending = await question('PENDING'); await capture('waiting');
      const snapshot = raw(); assert(snapshot.tasks.some(task => task.id === pending.run_id && task.state === 'waiting_user'));
      fs.writeFileSync(path.join(options.outputRoot, 'pending.json'), JSON.stringify({pid: process.pid, sessionId, question: pending, raw: snapshot, paths, checks: ['A real question is durably waiting_user before the first Electron process exits.']}, null, 2));
      return;
    } else {
      for (const cancel of [false, true]) {
        const text = `${options.phase}-${cancel ? 'CANCEL' : 'ANSWER'}`;
        await prompt(text); const current = await question(text);
        assert.equal(current.assistant_id, assistantId);
        const owner = {sessionId, runId: current.run_id, questionId: current.question_id, ...(assistantId ? {assistantId} : {})};
        await rejected('resolveApproval', {...owner, approvalId: current.question_id, decision: 'once'});
        await rejected('resolveUserInput', {...owner, assistantId: assistantId ? undefined : 'aio', answer: 'wrong owner'});
        await rejected('resolveUserInput', {...owner, runId: 'wrong-run', answer: 'wrong run'});
        if (cancel) await evaluate(`${button('.user-question-panel button', '取消询问')}.click()`);
        else {await evaluate(`document.querySelector('.user-question-options label:first-child').click()`); await evaluate(`document.querySelector('.user-question-panel button[type=submit]').click()`);}
        await finished(text); await rejected('resolveUserInput', {...owner, answer: 'duplicate'});
        const records = await fetch(`${options.base}/_requests`).then(response => response.json());
        const tool = records.findLast(item => item.body.messages.findLast(message => message.role === 'user')?.content === text).body.messages.at(-1);
        assert.equal(tool.role, 'tool'); const result = JSON.parse(tool.content);
        if (cancel) {assert.equal(result.success, false); assert.match(result.error || result.output, /User cancelled the question/);}
        else {assert.equal(result.success, true); assert.equal(result.output, 'A');}
        await capture(cancel ? 'cancelled' : 'answered'); checks.push(`${options.phase}: explicit ${cancel ? 'cancellation' : 'answer'} reaches the correct Rust run; wrong assistant, run, approval and duplicate decisions are rejected.`);
      }
    }
    fs.writeFileSync(path.join(options.outputRoot, `${options.phase}.json`), JSON.stringify({pid: process.pid, sessionId, paths, checks}, null, 2));
  } catch (error) {
    fs.writeFileSync(path.join(options.outputRoot, `${options.phase}-failed.json`), JSON.stringify({error: String(error.stack || error), checks, paths}, null, 2));
    if (win && !win.isDestroyed()) {await capture('failed').catch(() => {}); fs.writeFileSync(path.join(options.outputRoot, `${options.phase}-dom.txt`), await evaluate('document.body.innerText').catch(() => ''));}
    console.error(error); process.exitCode = 1;
  } finally {
    fs.writeFileSync(path.join(options.outputRoot, `${options.phase}-ipc.json`), JSON.stringify(ipc, null, 2));
    if (win && !win.isDestroyed()) fs.writeFileSync(path.join(options.outputRoot, `${options.phase}-events.json`), JSON.stringify(await evaluate('window.__questionEvents || []').catch(() => []), null, 2));
    app.quit();
  }
});
