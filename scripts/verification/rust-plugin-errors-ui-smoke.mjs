import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {pathToFileURL} from 'node:url';
import {spawn} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const [exeArg, outputArg, uiArg, helperArg] = process.argv.slice(2);
assert(exeArg && outputArg && uiArg && helperArg, 'Usage: rust-plugin-errors-ui-smoke.mjs <exe> <output> <built-ui-root> <native-lock-helper>');
assert.equal(process.platform, 'win32');
const repository = fs.realpathSync('.'), executable = fs.realpathSync(exeArg), uiRoot = fs.realpathSync(uiArg), helper = fs.realpathSync(helperArg);
const output = path.resolve(outputArg), require = createRequire(import.meta.url);
assert(!path.relative(repository, output).startsWith('..')); assert(!path.relative(repository, uiRoot).startsWith('..'));
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const kernelHash = hash(executable), helperHash = hash(helper), save = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
const identities = ['1.txt', '2.txt', 'ReverieCli-ui/src/plugin-state.ts', 'ReverieCli-ui/src/PluginsView.tsx', 'ReverieCli-ui/src/PluginsView.test.tsx', 'ReverieCli-ui/src/i18n.tsx',
  path.join(uiRoot, 'dist/index.html'), path.join(uiRoot, 'dist-electron/main.js'), path.join(uiRoot, 'dist-electron/preload.js'), path.join(uiRoot, 'dist-electron/reverie-build.json')]
  .filter(file => !['1.txt', '2.txt'].includes(file) || fs.existsSync(file))
  .map(file => ({file, sha256: hash(file)}));
const phases = [], checks = []; let bridge;
const sqliteReadbackRoot = fs.mkdtempSync(path.join(output, 'sqlite-readback-'));
let sqliteReadbackIndex = 0;
function version(source, n) {
  fs.writeFileSync(path.join(source, 'plugin.json'), JSON.stringify({name: 'plugin-errors-ui', version: `${n}.0.0`, license: 'MIT', skills: './skills'}));
  fs.writeFileSync(path.join(source, 'skills/sample/SKILL.md'), `---\nname: plugin-errors-ui\ndescription: Acceptance fixture\n---\n${n} 中文😀\n`);
}
function databases(directory) {
  const rows = [];
  for (const entry of fs.readdirSync(directory, {withFileTypes: true})) {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) rows.push(...databases(file));
    else if (entry.isFile() && /\.(sqlite3?|db)$/.test(entry.name)) {
      let readPath = file;
      let db;
      try { db = new DatabaseSync(readPath, {readOnly: true}); }
      catch (_error) {
        readPath = path.join(sqliteReadbackRoot, `${sqliteReadbackIndex++}.sqlite3`);
        fs.copyFileSync(file, readPath);
        db = new DatabaseSync(`${pathToFileURL(readPath).href}?immutable=1`, {readOnly: true});
      }
      try {
        const integrity = db.prepare('PRAGMA integrity_check').all(); assert(integrity.every(row => Object.values(row)[0] === 'ok'));
        const counts = Object.fromEntries(db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").all().map(({name}) =>
          [name, db.prepare(`SELECT COUNT(*) AS n FROM "${name.replaceAll('"', '""')}"`).get().n]));
        for (const [table, count] of Object.entries(counts)) if (/messages|task_runs/.test(table)) assert.equal(count, 0, `${file}: ${table}`);
        rows.push({file, readPath, integrity, counts});
      } finally {db.close();}
    }
  }
  return rows;
}
try {
  for (const language of ['zh-CN', 'en-US']) {
    const directory = path.join(root, language), project = path.join(directory, 'work'), appRoot = path.join(directory, 'app'), source = path.join(directory, 'source-中文😀');
    const runtimeRoot = path.join(directory, 'desktop');
    for (const dir of [project, path.join(appRoot, '.reverie'), path.join(source, 'skills/sample'), runtimeRoot]) fs.mkdirSync(dir, {recursive: true});
    fs.copyFileSync('LICENSE', path.join(source, 'LICENSE')); version(source, 1);
    fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, models: []}));
    bridge = startBridge(executable, project, appRoot); await bridge.ready;
    const session = await bridge.request('createSession', {name: 'Plugin errors acceptance'}); assert.equal(session.type, 'session.created');
    const first = await bridge.request('preparePlugin', {source: {kind: 'directory', location: source}}); assert.equal(first.type, 'plugin.prepared');
    assert.equal((await bridge.request('activatePlugin', {plugin_id: first.plugin_id, candidate_sha256: first.candidate.sha256, approved_sha256: first.candidate.sha256})).type, 'plugin.updated');
    await bridge.request('shutdown'); const exit = await bridge.closed; save(path.join(directory, 'seed-sdk.json'), {exit, events: bridge.events}); bridge = undefined;
    assert.equal(exit.code, 0); assert.equal(exit.stderr, ''); version(source, 2);
    const registryFile = path.join(appRoot, '.reverie/extensions/installations/active.json');
    fs.writeFileSync(path.join(runtimeRoot, 'desktop-settings.json'), JSON.stringify({projectRoot: project, coreAppRoot: appRoot, ui: {language, startupMode: 'gui', uiVariant: 'classic', classicTheme: 'dark'}}));
    const options = path.join(directory, 'options.json');
    save(options, {root: directory, uiRoot, executable, helper, kernelHash, project, appRoot, first, source, registryFile, runtimeRoot, language, beforeRegistry: fs.readFileSync(registryFile).toString('base64')});
    for (const phase of ['failure-retry-cancel', 'restart']) {
      const child = spawn(require(path.join(uiRoot, 'node_modules/electron')), [path.join(repository, 'scripts/verification/rust-electron-plugin-errors-probe.cjs'), options, phase],
        {cwd: uiRoot, windowsHide: false, env: {...process.env, ELECTRON_RUN_AS_NODE: undefined, CARGO_TARGET_DIR: path.dirname(path.dirname(executable))}, stdio: ['ignore', 'pipe', 'pipe']});
      const chunks = []; child.stdout.on('data', b => chunks.push(b)); child.stderr.on('data', b => chunks.push(b));
      const timer = setTimeout(() => child.kill(), 110000);
      let code; try {code = await new Promise((resolve, reject) => {child.once('error', reject); child.once('exit', resolve);});} finally {clearTimeout(timer);}
      fs.writeFileSync(path.join(directory, `${phase}-electron.log`), Buffer.concat(chunks)); assert.equal(code, 0, Buffer.concat(chunks).toString('utf8').slice(-2000));
      const receipt = JSON.parse(fs.readFileSync(path.join(directory, `${phase}-report.json`))); assert.equal(receipt.passed, true); phases.push({language, phase, pid: child.pid, code, receipt});
    }
    const sqlite = databases(appRoot); assert(sqlite.length > 0); save(path.join(directory, 'sqlite-readback.json'), sqlite);
    checks.push({language, name: 'Production Electron rejection, folded details, native expansion, retry, cancellation and cold restart; SQLite intact without model activity'});
  }
  for (const row of identities) assert.equal(hash(row.file), row.sha256, row.file);
  assert.equal(hash(executable), kernelHash); assert.equal(hash(helper), helperHash);
  save(path.join(root, 'report.json'), {passed: true, root, kernelHash, helperHash, checks, phases, identities,
    scope: 'Windows production UI built from the current tree with real Rust IPC and native pointer/keyboard input. No external provider, new packaged application or cross-platform claim.'});
  console.log(JSON.stringify({passed: true, report: path.join(root, 'report.json')}));
} catch (error) {save(path.join(root, 'failure.json'), {error: error.stack, checks, phases}); throw error;}
finally {if (bridge) {await bridge.request('shutdown'); await bridge.closed;}}
