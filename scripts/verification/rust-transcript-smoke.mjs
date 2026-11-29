import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import {createRequire} from 'node:module';
import {DatabaseSync} from 'node:sqlite';
import {stripVTControlCharacters} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';
import {startBridge} from './rust-bridge-client.mjs';

const executable = path.resolve(process.argv[2] || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/transcript-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '工作区😀');
const appRoot = path.join(root, 'application');
fs.mkdirSync(project, {recursive: true});
fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({auto_index: false}));
const checks = [];
let bridge;
let database;
let terminal;
let display;
let displayReplies;
let output = '';
let terminalExit;
let report;
const digest = text => crypto.createHash('sha256').update(text).digest('hex');
async function request(action, payload = {}) {
  const reply = await bridge.request(action, {projectRoot: project, ...payload});
  assert.notEqual(reply.type, 'error', `${action}: ${reply.error}`);
  return reply;
}
async function openBridge() {
  bridge = startBridge(executable, project, appRoot);
  await bridge.ready;
  return (await request('initialize')).state;
}
async function closeBridge() {
  await request('shutdown');
  assert.equal((await bridge.closed).code, 0);
  bridge = undefined;
}
function screenText() {
  if (!display) return '';
  const buffer = display.buffer.active;
  return Array.from({length: buffer.length}, (_, index) => buffer.getLine(index).translateToString(true)).join('\n');
}
async function wait(condition, label) {
  fs.writeFileSync(path.join(root, 'last-phase.txt'), label);
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    if (condition()) return;
    await delay(20);
  }
  throw new Error(`Timed out: ${label}; terminal exit=${JSON.stringify(terminalExit)}`);
}
function rows(id) {
  return database.prepare('SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence').all(id).map(row => ({...row}));
}
function conversation(id) {
  return database.prepare('SELECT * FROM conversations WHERE id=?').get(id);
}
function seed(id) {
  const insert = database.prepare('INSERT INTO messages(session_id,sequence,id,payload,digest) VALUES (?,?,?,?,?)');
  database.exec('BEGIN IMMEDIATE');
  try {
    for (let index = 0; index < 73; index++) {
      // Noncanonical whitespace and escaped Unicode make a parse/re-encode copy observable.
      const payload = ` { "role" : "${index % 2 ? 'Reverie' : 'user'}", "content" : "RAW_${index}_\\u4e2d\\u6587\\ud83d\\ude00\\r\\n", "unknown" : {"index":${index},"token":"user-supplied-text"} } `;
      insert.run(id, index, `${id}-raw-${index}`, payload, digest(payload));
    }
    database.prepare('UPDATE conversations SET message_count=73,revision=revision+1 WHERE id=?').run(id);
    database.exec('COMMIT');
  } catch (error) {database.exec('ROLLBACK'); throw error;}
  return rows(id);
}
try {
  const state = await openBridge();
  const sdkId = (await request('createSession', {name: 'SDK 原始记录😀'})).session.id;
  const tuiId = (await request('createSession', {name: '终端原始记录😀'})).session.id;
  await closeBridge();
  database = new DatabaseSync(path.join(state.workspace.project_data_dir, 'conversations.sqlite3'));
  const original = seed(sdkId);
  const tuiOriginal = seed(tuiId);
  await openBridge();
  const page = (await request('getSession', {sessionId: sdkId, limit: 60})).session;
  assert.equal(page.messages.length, 60);
  assert.equal(page.total, 73);
  const exported = await request('exportSession', {sessionId: sdkId, format: 'json'});
  const document = JSON.parse(exported.content);
  assert.equal(document.messages.length, 73);
  assert.deepEqual(document.transcript_records, original);
  assert.equal(document.messages[0].unknown.token, 'user-supplied-text');
  assert.equal(document.messages[1].role, 'assistant');
  checks.push('SDK export contains all 73 exact raw records beyond the visible page');
  const markdown = await request('exportSession', {sessionId: sdkId, format: 'markdown'});
  assert(markdown.content.includes('RAW_0_'));
  assert(markdown.content.includes('RAW_72_'));
  assert(markdown.content.includes('transcript_records'));
  const stale = await bridge.request('forkSession', {projectRoot: project, sessionId: sdkId, revision: page.revision - 1});
  assert.equal(stale.type, 'error');
  const forked = (await request('forkSession', {sessionId: sdkId, revision: page.revision, messageCount: 13})).session;
  assert.equal(forked.total, 13);
  const forkRows = rows(forked.id);
  assert.deepEqual(forkRows.map(row => row.payload), original.slice(0, 13).map(row => row.payload));
  assert(forkRows.every((row, index) => row.id !== original[index].id));
  assert.deepEqual(rows(sdkId), original);
  checks.push('SDK fork uses an exclusive global prefix, fresh row identities and unchanged source');
  const unconfirmed = await bridge.request('rewindSession', {projectRoot: project, sessionId: sdkId, revision: page.revision, messageCount: 13});
  assert.equal(unconfirmed.type, 'error');
  assert.deepEqual(rows(sdkId), original);
  const rewound = (await request('rewindSession', {sessionId: sdkId, revision: page.revision, messageCount: 13, confirmed: true})).session;
  assert.equal(rewound.total, 13);
  assert.deepEqual(rows(sdkId), original.slice(0, 13));
  const archived = database.prepare('SELECT payload FROM history_versions WHERE session_id=? AND revision=?').get(sdkId, page.revision);
  assert.equal(archived.payload, `[${original.map(row => row.payload).join(',')}]`);
  const checkpoint = JSON.parse(conversation(sdkId).metadata).full_transcript_archives[0].checkpoint;
  const bytes = fs.readFileSync(checkpoint.path, 'utf8');
  assert.equal(digest(bytes), checkpoint.sha256);
  assert.deepEqual(JSON.parse(bytes).records, original);
  checks.push('SDK rewind requires confirmation and archives exact full records before retaining 13');
  await closeBridge();

  const require = createRequire(import.meta.url);
  const pty = require(path.resolve('ReverieCli-ui/node_modules/node-pty'));
  const {Terminal} = require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
  display = new Terminal({allowProposedApi: true, cols: 100, rows: 30, scrollback: 1000});
  displayReplies = display.onData(bytes => terminal?.write(bytes));
  terminal = pty.spawn(executable, ['--project', project, '--no-index', '--session', tuiId], {
    name: 'xterm-256color', cols: display.cols, rows: display.rows, cwd: project,
    env: {...process.env, REVERIE_APP_ROOT: appRoot},
  });
  terminal.onData(bytes => {output += bytes; display.write(bytes);});
  terminal.onExit(value => {terminalExit = value;});
  await wait(() => stripVTControlCharacters(output).includes('Use /help for commands'), 'native terminal startup');
  terminal.write('/help\r');
  await wait(() => stripVTControlCharacters(output).includes('/fork [message-count]'), 'transcript command help');
  const exportPath = path.join(project, 'artifacts/记录😀.json');
  terminal.write('/export json "artifacts/记录😀.json"\r');
  await wait(() => fs.existsSync(exportPath), 'native terminal JSON export');
  assert.deepEqual(JSON.parse(fs.readFileSync(exportPath, 'utf8')).transcript_records, tuiOriginal);
  terminal.write('/export markdown "artifacts/记录😀.md"\r');
  const markdownPath = path.join(project, 'artifacts/记录😀.md');
  await wait(() => fs.existsSync(markdownPath), 'native terminal Markdown export');
  assert(fs.readFileSync(markdownPath, 'utf8').includes('RAW_72_'));
  const outputBeforeTraversal = output.length;
  terminal.write('/export json ../outside.json\r');
  // ConPTY emits cursor-forward for unchanged cells; stripping ANSI cannot reconstruct the whole status line.
  await wait(() => stripVTControlCharacters(output.slice(outputBeforeTraversal)).replace(/\s/g, '').includes('outsidetheworkspacecontract.'), 'outside-workspace export rejection');
  assert(!fs.existsSync(path.join(root, 'outside.json')));
  assert.deepEqual(rows(tuiId), tuiOriginal);
  checks.push('Native terminal saves complete JSON/Markdown inside a Unicode workspace and rejects traversal');
  terminal.write('\x15/fork 13\r');
  await wait(() => stripVTControlCharacters(output).includes('Forked session '), 'native terminal fork completion');
  let tuiForkId;
  await wait(() => {
    tuiForkId = database.prepare("SELECT value FROM navigation WHERE key='selected'").get()?.value;
    return tuiForkId && tuiForkId !== tuiId;
  }, 'native terminal global-prefix fork');
  assert.equal(conversation(tuiForkId).message_count, 13);
  assert.deepEqual(rows(tuiId), tuiOriginal);
  assert.deepEqual(rows(tuiForkId).map(row => row.payload), tuiOriginal.slice(0, 13).map(row => row.payload));
  terminal.write('/rewind 3\r');
  await wait(() => screenText().includes('Rewind from 13 to 3 messages?'), 'native rewind confirmation');
  terminal.write('\r');
  await wait(() => !screenText().includes('Rewind from 13 to 3 messages?'), 'native default rewind cancellation');
  assert.equal(conversation(tuiForkId).message_count, 13);
  terminal.write('/rewind 3\r');
  await wait(() => screenText().includes('Rewind from 13 to 3 messages?'), 'second native rewind confirmation');
  terminal.write('\x1b[B\r');
  await wait(() => conversation(tuiForkId).message_count === 3, 'native confirmed rewind');
  const tuiArchive = database.prepare('SELECT payload FROM history_versions WHERE session_id=? ORDER BY revision DESC LIMIT 1').get(tuiForkId);
  assert.equal(tuiArchive.payload, `[${tuiOriginal.slice(0, 13).map(row => row.payload).join(',')}]`);
  checks.push('Native terminal fork/rewind uses default Cancel and explicit confirmed archival');
  terminal.write('/quit\r');
  await wait(() => terminalExit !== undefined, 'native terminal shutdown');
  assert.equal(terminalExit.exitCode, 0);
  report = {success: true, root, executable, checks, terminalExit};
} catch (error) {
  report = {success: false, root, executable, checks, error: String(error.stack || error)};
  process.exitCode = 1;
} finally {
  if (bridge) {bridge.child.kill(); await bridge.closed;}
  // node-pty's Windows conout worker retains the event loop after natural child exit until the PTY is released.
  if (terminal) terminal.kill();
  fs.writeFileSync(path.join(root, 'terminal-screen.txt'), screenText());
  displayReplies?.dispose();
  display?.dispose();
  database?.close();
  fs.writeFileSync(path.join(root, 'terminal-output.txt'), output);
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
}
