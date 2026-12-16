import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {spawnSync, execFileSync} from 'node:child_process';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-atlas-delivery-smoke.mjs <Rust-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-'));
const project = path.join(root, '交付工作区 😀'), app = path.join(root, 'application');
for (const folder of ['artifacts', 'evidence', 'source', 'inputs']) fs.mkdirSync(path.join(project, folder), {recursive: true});
fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const save = (relative, data) => fs.writeFileSync(path.join(project, relative), JSON.stringify(data, null, 2) + '\n');
const master = 'artifacts/Master Document.md', appendix = 'artifacts/Appendix evidence.md';
const criterion = 'Source-preserving inventory';
const source = Buffer.from('首行 😀\r\n第二行 证据\r\n', 'utf8');
fs.writeFileSync(path.join(project, 'inputs/原文 😀.txt'), source);
const inputHash = sha(source), requests = [], commands = [], checks = [];
let bridge, session, fixtureFailure;
const server = http.createServer(async (request, response) => {
  try {
    let raw = ''; for await (const bytes of request) raw += bytes;
    const body = JSON.parse(raw); requests.push({url: request.url, body});
    fs.writeFileSync(path.join(root, 'requests.json'), JSON.stringify(requests, null, 2));
    const last = body.messages.at(-1);
    const message = last.role === 'tool' ? {role: 'assistant', content: last.content} : {
      role: 'assistant', content: null, tool_calls: [{id: `atlas-${requests.length}`, type: 'function',
        function: {name: 'atlas_delivery_orchestrator', arguments: body.messages.findLast(item => item.role === 'user').content}}],
    };
    response.writeHead(200, {'content-type': 'application/json'});
    response.end(JSON.stringify({choices: [{message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop'}]}));
  } catch (error) {fixtureFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie-atlas', auto_index: false,
  stream_responses: false, api_max_retries: 0, active_model_source: 'standard', active_model_index: 0,
  models: [{profile_id: 'atlas-delivery-fixture', model: 'atlas-delivery-fixture', provider: 'openai-chat',
    api_key: 'SYNTHETIC_ATLAS', base_url: `http://127.0.0.1:${server.address().port}/v1`}],
  security: {permission_level: 'full_control', permission_mode: 'full_access'}}));
async function request(action, payload = {}) {
  const reply = await bridge.request(action, payload, 60000); assert.ifError(fixtureFailure); return reply;
}
async function start() {
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await request('initialize', {projectRoot: project})).type, 'state');
}
async function close() {
  if (!bridge) return;
  await request('shutdown'); assert.equal((await bridge.closed).code, 0);
  fs.writeFileSync(path.join(root, `events-${checks.length}.json`), JSON.stringify(bridge.events, null, 2)); bridge = undefined;
}
async function tool(args, expected = true) {
  const eventStart = bridge.events.length;
  const pending = request('runPrompt', {sessionId: session, prompt: JSON.stringify(args), noIndex: true});
  pending.catch(() => {});
  if (args.action === 'register_contract') {
    let question;
    for (const deadline = Date.now() + 15000; Date.now() < deadline && !question;) {
      question = bridge.events.slice(eventStart).map(item => item.event).find(event => event?.type === 'user.question');
      if (!question) await new Promise(resolve => setTimeout(resolve, 10));
    }
    assert(question, 'Contract registration must wait for its explicit option');
    assert.deepEqual(question.option_ids, ['confirm_contract', 'revise_contract', 'cancel']);
    assert.equal((await request('resolveUserInput', {questionId: question.question_id, runId: question.run_id,
      sessionId: session, selectedOptionId: 'confirm_contract'})).type, 'user.resolved');
  }
  const reply = await pending;
  assert.equal(reply.type, 'prompt.result', JSON.stringify(reply));
  assert.equal(reply.result.success, true, JSON.stringify(reply));
  const result = JSON.parse(reply.result.output_text);
  assert.equal(result.success, expected, JSON.stringify(result));
  return result.data;
}
function command(label, args, expected) {
  const started = new Date().toISOString();
  const result = spawnSync(process.execPath, args, {cwd: project, windowsHide: true, encoding: 'utf8'});
  assert.ifError(result.error);
  const receipt = {started, finished: new Date().toISOString(), command: [process.execPath, ...args],
    cwd: project, code: result.status, stdout: result.stdout, stderr: result.stderr};
  commands.push(receipt); save(`evidence/${label}.json`, receipt); assert.equal(result.status, expected, result.stderr);
  return receipt;
}
try {
  fs.writeFileSync(path.join(project, master), `# Delivery contract\n\n${criterion}: preserve original input bytes and report SHA-256, byte length, line count and Unicode non-whitespace count.\nNo network research is needed; sources are the explicit local original input and Node test assertions.\n`);
  fs.writeFileSync(path.join(project, appendix), '# Evidence sources\n\nAll command receipts are created by actual child processes; reported tool verification is checked independently.\n');
  await start(); session = (await request('createSession', {name: 'Complex native Atlas delivery'})).session.id;
  await tool({action: 'bootstrap_delivery', objective: criterion, master_document_path: master, appendix_paths: [appendix],
    contract_summary: 'Implement only this isolated inventory utility and verify its preserved input.',
    success_criteria: [criterion], constraints: ['Keep all original bytes and remain inside this isolated project.'],
    user_requested_implementation: true});
  await tool({action: 'register_contract'});
  await tool({action: 'plan_slices', slice_titles: ['Inspect explicit local sources', 'Implement inventory utility', 'Verify and deliver evidence']});
  for (const [slice, dependencies, target] of [['slice-001', [], 'evidence/research.json'],
    ['slice-002', ['slice-001'], 'source/inventory.mjs'], ['slice-003', ['slice-002'], 'evidence/test-green.json']]) {
    await tool({action: 'record_slice', slice_id: slice, dependencies, implementation_targets: [target],
      verification_plan: ['Run actual Node assertions; independently read original input and output.']});
  }
  const originalState = fs.readFileSync(path.join(project, 'artifacts/atlas/atlas_state.json'));
  await tool({action: 'record_slice', slice_id: 'slice-002', status: 'in_progress'}, false);
  assert.deepEqual(fs.readFileSync(path.join(project, 'artifacts/atlas/atlas_state.json')), originalState);
  command('research', ['--input-type=module', '-e', 'import fs from "node:fs";import crypto from "node:crypto";const b=fs.readFileSync("inputs/原文 😀.txt");console.log(JSON.stringify({bytes:b.length,sha256:crypto.createHash("sha256").update(b).digest("hex"),text:b.toString("utf8")}));'], 0);
  await tool({action: 'record_slice', slice_id: 'slice-001', status: 'completed', delivered_changes: [criterion + ': explicit input inspected.']});
  await tool({action: 'record_verification', slice_id: 'slice-001', summary: 'Actual source inspection receipt',
    passed: true, command: 'Node read and SHA-256 original input', evidence_paths: ['evidence/research.json']});
  const blocker = await tool({action: 'record_blocker', title: 'Implementation awaiting reviewed assertions', severity: 'high', impacted_slices: ['slice-002']});
  await tool({action: 'record_slice', slice_id: 'slice-003', status: 'in_progress'}, false);
  await tool({action: 'resolve_blocker', blocker_id: blocker.state.blockers[0].blocker_id, notes: 'Write and execute the assertions before the implementation.'});
  fs.writeFileSync(path.join(project, 'source/inventory.test.mjs'), `import assert from 'node:assert/strict';\nimport fs from 'node:fs';\nimport {inventory} from './inventory.mjs';\nconst file='inputs/原文 😀.txt';\nconst before=fs.readFileSync(file);\nassert.deepEqual(inventory(file),{sha256:'${inputHash}',bytes:${source.length},lines:2,non_whitespace:8});\nassert.deepEqual(fs.readFileSync(file),before);\n`);
  command('test-red', ['--test', 'source/inventory.test.mjs'], 1);
  await tool({action: 'record_slice', slice_id: 'slice-002', status: 'in_progress'});
  fs.writeFileSync(path.join(project, 'source/inventory.mjs'), `import fs from 'node:fs';\nimport crypto from 'node:crypto';\nexport function inventory(file){const bytes=fs.readFileSync(file);const text=bytes.toString('utf8');return {sha256:crypto.createHash('sha256').update(bytes).digest('hex'),bytes:bytes.length,lines:text.replace(/\\r\\n/g,'\\n').replace(/\\n$/,'').split('\\n').length,non_whitespace:[...text].filter(ch=>!(/\\s/u).test(ch)).length};}\n`);
  command('test-green', ['--test', 'source/inventory.test.mjs'], 0);
  await tool({action: 'record_slice', slice_id: 'slice-002', status: 'completed', delivered_changes: [criterion + ': real inventory utility implemented.']});
  await tool({action: 'record_verification', slice_id: 'slice-002', summary: 'Real RED/GREEN assertions', passed: true,
    command: 'node --test source/inventory.test.mjs', evidence_paths: ['evidence/test-red.json', 'evidence/test-green.json', 'source/inventory.mjs', 'source/inventory.test.mjs']});
  await tool({action: 'sync_documents'});
  await tool({action: 'checkpoint_delivery', focus: 'Final independent verification', summary: 'Implementation tested; third slice awaits a fresh process.',
    next_action: 'Restart Rust and execute final readback.', updated_docs: [master, appendix]});
  assert(fs.readFileSync(path.join(project, 'artifacts/atlas/resume_index.md'), 'utf8').includes('handoff_summary.md'));
  assert(fs.readFileSync(path.join(project, 'artifacts/atlas/handoff_summary.md'), 'utf8').includes('Final independent verification'));
  checks.push('Research, trusted contract, dependencies, blocker propagation and actual RED/GREEN implementation');
  await close(); await start();
  assert.equal((await tool({action: 'assess_completion'})).ready, false);
  const independent = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e',
    'import fs from "node:fs";import {inventory} from "./source/inventory.mjs";const state=JSON.parse(fs.readFileSync("artifacts/atlas/atlas_state.json"));console.log(JSON.stringify({inventory:inventory("inputs/原文 😀.txt"),confirmation:state.contract_confirmation,slices:state.slices.map(s=>({id:s.slice_id,status:s.status})),checkpoint:state.checkpoints.at(-1)}));'], {cwd: project, encoding: 'utf8'}));
  assert.equal(independent.inventory.sha256, inputHash); assert.equal(independent.inventory.non_whitespace, 8);
  assert.equal(independent.confirmation.selected_option_id, 'confirm_contract'); save('evidence/independent-readback.json', independent);
  await tool({action: 'record_slice', slice_id: 'slice-003', status: 'completed', delivered_changes: [criterion + ': independent new process verified actual output and recovery.']});
  await tool({action: 'record_verification', slice_id: 'slice-003', summary: 'Second-process disk and implementation readback',
    passed: true, command: 'Node fresh process imports inventory and reads native state', evidence_paths: ['evidence/independent-readback.json']});
  fs.appendFileSync(path.join(project, appendix), '\nActual implementation passed preserved RED/GREEN assertions and a second-process readback after a Rust restart.\n');
  await tool({action: 'sync_documents'});
  assert.equal((await tool({action: 'assess_completion'})).ready, true);
  await tool({action: 'prepare_final_report', strict: true});
  assert(fs.readFileSync(path.join(project, 'artifacts/atlas/final_delivery_report.md'), 'utf8').includes(criterion));
  const evidence = path.join(project, 'evidence/independent-readback.json'), before = fs.readFileSync(evidence);
  fs.appendFileSync(evidence, ' '); assert.equal((await tool({action: 'assess_completion'})).ready, false);
  await tool({action: 'prepare_final_report', strict: true}, false); fs.writeFileSync(evidence, before);
  assert.equal((await tool({action: 'assess_completion'})).ready, true);
  assert.deepEqual(fs.readFileSync(path.join(project, 'inputs/原文 😀.txt')), source);
  checks.push('All eleven actions, actual child commands, checkpoint/Rust restart, independent readback, strict report and changed-evidence rejection');
  await close();
  fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify({passed: true, checks, commands, executable,
    executable_sha256: sha(fs.readFileSync(executable)), script_sha256: sha(fs.readFileSync(new URL(import.meta.url))),
    time: new Date().toISOString(), root, project, app_root: app,
    limitation: 'Local authorized delivery exercise with a deterministic protocol model; actual utility/commands/disk effects are real. Does not prove external research accuracy or autonomous model judgment.'}, null, 2));
  console.log(JSON.stringify({passed: true, checks: checks.length, commands: commands.length, root}));
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({error: error.stack, checks, commands, fixture_failure: fixtureFailure?.stack}, null, 2)); throw error;
} finally {
  if (bridge) {bridge.child.stdin.end(); await bridge.closed;}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
