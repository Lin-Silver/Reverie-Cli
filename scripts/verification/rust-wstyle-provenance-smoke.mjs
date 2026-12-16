import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination, identityPath] = process.argv.slice(2);
if (!identityPath) throw Error('Usage: node rust-wstyle-provenance-smoke.mjs <Rust-exe> <new-output> <candidate-identity.json>');
const repo = fileURLToPath(new URL('../../', import.meta.url));
const executable = path.resolve(binary), output = path.resolve(destination);
const identity = JSON.parse(fs.readFileSync(path.resolve(identityPath), 'utf8'));
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
assert.equal(sha(fs.readFileSync(executable)), identity.executable_sha256);
const revision = '070fa25b07692c90c56a6b00a9a969ff2abb7804';
const cards = ['commercial-serial-engagement', 'delicate-prose', 'dual-heroines',
  'ensemble-heroines', 'gl-romance-beats', 'isekai-subversion-comedy'];
fs.mkdirSync(output);
const app = path.join(output, 'application'), project = path.join(output, '工作区 😀');
fs.mkdirSync(project); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'writer', auto_index: false,
  models: [], api_max_retries: 0}));
const save = (name, value) => fs.writeFileSync(path.join(output, name), JSON.stringify(value, null, 2) + '\n');
const exits = []; let bridge;
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state');
}
async function close(label) {
  save(`events-${label}.json`, bridge.events); await bridge.request('shutdown');
  const exit = await bridge.closed; exits.push(exit); assert.equal(exit.code, 0); bridge = undefined;
}
function independentReadback() {
  const script = 'import fs from "node:fs";import crypto from "node:crypto";import path from "node:path";' +
    'const r=process.argv[1];console.log(JSON.stringify(fs.readdirSync(r).filter(n=>n.endsWith(".md")).map(n=>{' +
    'const p=path.join(r,n),b=fs.readFileSync(p);return{name:n,bytes:b.length,sha256:crypto.createHash("sha256").update(b).digest("hex"),mtime_ns:String(fs.statSync(p,{bigint:true}).mtimeNs)};})));';
  return JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script,
    path.join(app, '.reverie/wstyles')], {encoding: 'utf8'}));
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    driver_sha256: sha(fs.readFileSync(new URL(import.meta.url))), candidate_identity: path.resolve(identityPath),
    candidate_identity_sha256: sha(fs.readFileSync(path.resolve(identityPath))), git_reference: revision});
  const sources = cards.map(id => {
    const gitPath = `ReverieCli-py/reverie/writer/wstyle_cards/${id}.md`;
    const original = execFileSync('git', ['show', `${revision}:${gitPath}`], {cwd: repo});
    const input = identity.records.find(item => item.path.endsWith(`/resources/wstyle_cards/${id}.md`));
    assert(input, `Missing actual build input for ${id}`);
    const frozen = fs.readFileSync(input.frozen);
    assert.equal(sha(frozen), input.sha256); assert.deepEqual(frozen, original);
    return {id, git_path: gitPath,
      git_blob: execFileSync('git', ['rev-parse', `${revision}:${gitPath}`], {cwd: repo, encoding: 'utf8'}).trim(),
      bytes: original.length, sha256: sha(original), frozen_input: input.frozen};
  });
  const oldLicense = execFileSync('git', ['show', `${revision}:LICENSE`], {cwd: repo});
  assert(oldLicense.toString('utf8').startsWith('MIT License'));
  assert(oldLicense.toString('utf8').includes('Copyright (c) 2026 Raiden'));
  fs.writeFileSync(path.join(output, 'reference-LICENSE.txt'), oldLicense);
  await start();
  const session = (await bridge.request('createSession', {name: 'Bundled Card byte and inactive-default acceptance'})).session.id;
  const listed = await bridge.request('wstyleCommand', {sessionId: session, args: 'list --global'});
  save('first-list.json', listed); assert.equal(listed.success, true);
  assert.equal(listed.data.state.cards.length, 0);
  assert.equal(listed.data.items.length, 6); assert(listed.data.items.every(item => item.valid && !item.enabled));
  const installed = independentReadback();
  for (const item of sources) {
    const actual = installed.find(file => file.name === `${item.id}.md`); assert(actual);
    assert.equal(actual.sha256, item.sha256); assert.equal(actual.bytes, item.bytes);
  }
  await close('first'); await start();
  const current = await bridge.request('wstyleCommand', {sessionId: session, args: 'current --global'});
  save('restart-current.json', current); assert.equal(current.success, true);
  assert.equal(current.data.state.cards.length, 0); assert.deepEqual(independentReadback(), installed);
  await close('restart');
  save('report.json', {passed: true, sources, installed, independent_process_readback: true, exits,
    license: {reference: `${revision}:LICENSE`, sha256: sha(oldLicense), declared: 'MIT',
      source_note: 'resources/wstyle_cards/SOURCES.md identifies the six Cards as first-party assets',
      final_package_notice: 'OPEN: this development EXE test does not verify installer/package inclusion of license and attribution files'},
    finished: new Date().toISOString()});
  console.log(JSON.stringify({passed: true, exact_builtin_cards: sources.length, defaults_inactive: true, output}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {if (bridge && bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
