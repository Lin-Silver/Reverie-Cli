import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import http from 'node:http';
import {createRequire} from 'node:module';
import {spawn} from 'node:child_process';
import {stripVTControlCharacters} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';
import {DatabaseSync} from 'node:sqlite';
import {startBridge} from './rust-bridge-client.mjs';

const require = createRequire(import.meta.url);
const pty = require(path.resolve('ReverieCli-ui/node_modules/node-pty'));
const {Terminal} = require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
const display = new Terminal({allowProposedApi: true, cols: 84, rows: 26, scrollback: 1000});
const conptyResources = () => Object.fromEntries(['MessagePort', 'PipeWrap'].map(name => [name, process.getActiveResourcesInfo().filter(value => value === name).length]));
// The Node driver can lazily allocate its own stdout/stderr pipes, e.g.
// when node-pty starts a worker or the first warning is printed.
void process.stdout;
void process.stderr;
const conptyBaseline = conptyResources();
const coreOnly = process.argv.includes('--core-only');
function screenText() {
  const buffer = display.buffer.active;
  return Array.from({length: buffer.length}, (_, index) => buffer.getLine(index).translateToString(true)).join('\n');
}
function viewportText() {
  const buffer=display.buffer.active;
  return Array.from({length:display.rows},(_,index)=>buffer.getLine(buffer.viewportY+index)?.translateToString(true)||'').join('\n');
}
const executable = path.resolve(process.argv[2] || `ReverieCli-rs/target/release/reverie${process.platform === 'win32' ? '.exe' : ''}`);
const directory = path.resolve(process.argv[3] || '.runtime/rust-3.0/tui-smoke');
fs.mkdirSync(directory, {recursive: true});
const root = fs.mkdtempSync(path.join(directory, 'case-'));
const project = path.join(root, '工作区😀');
const appRoot = path.join(root, 'application');
fs.mkdirSync(project, {recursive: true});
fs.mkdirSync(path.join(appRoot, '.reverie'), {recursive: true});
fs.writeFileSync(path.join(project, 'terminal-command.mjs'), "console.log('COMMAND_TERMINAL_PROGRESS😀'); setTimeout(()=>console.log('COMMAND_TERMINAL_FINISHED'),1000);\n");
fs.writeFileSync(path.join(project, 'terminal-context.md'), '# terminal_context_marker\n共享 Rust 内核返回的终端证据。\n');
fs.mkdirSync(path.join(project, '.agents/skills/tui-native-skill'), {recursive:true});
fs.writeFileSync(path.join(project, '.agents/skills/tui-native-skill/SKILL.md'), '---\nname: tui-native-skill\ndescription: Native terminal fixture.\n---\nTUI_SKILL_BODY中文😀\n');
fs.writeFileSync(path.join(project, '.agents/skills/tui-native-skill/reference.md'), 'TUI_REFERENCE中文😀\n');
const marketSource = path.join(root, 'terminal market source😀');
fs.mkdirSync(path.join(marketSource, '.claude-plugin'), {recursive:true});
const marketManifest = {name:'terminal-native-fixture',plugins:Array.from({length:35},(_,index)=>({name:`tui-entry-${String(index).padStart(2,'0')}`,description:`Native terminal entry ${index}`,source:`./plugins/entry-${index}`}))};
const marketManifestBytes = JSON.stringify(marketManifest);
fs.writeFileSync(path.join(marketSource, '.claude-plugin/marketplace.json'), marketManifestBytes);
const prompts = [];
const requests = [];
const checks = [];
let terminal;
let cursorRepliesEnabled = true;
const displayReplies = display.onData(bytes => {
  if (!cursorRepliesEnabled && /^\x1b\[\d+;\d+R$/.test(bytes)) return;
  terminal?.write(bytes);
});
let output = '';
let terminalExit;
let held;
let namedCredential = 'terminal-only-test-key';
let releaseNamedQuestion;
const activationRoutes = [];
const heldMarkets = new Set();
let serverFailure;
function frame(response, data) {response.write(`data: ${JSON.stringify(data)}\n\n`);}
function finish(response, text) {
  frame(response, {choices: [{delta: {content: text.slice(0, 5)}}]});
  frame(response, {choices: [{delta: {content: text.slice(5)}, finish_reason: 'stop'}]});
  response.end('data: [DONE]\n\n');
}
const server = http.createServer(async (request, response) => {
  if (request.url?.startsWith('/opencode-fixture') && request.method === 'GET') {
    response.writeHead(200, {'content-type':'application/json'});
    response.end(JSON.stringify({data:[]}));
    return;
  }

  try {
    if (request.method==='GET'&&new URL(request.url,'http://127.0.0.1').pathname==='/market-hold') {
      heldMarkets.add(response);
      response.once('close',()=>heldMarkets.delete(response));
      return;
    }
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    requests.push(body);
    const lastPrompt = Array.isArray(body.messages) ? body.messages.at(-1)?.content : undefined;
    if (['VERIFY_CURRENT_ROUTE', 'VERIFY_OLDER_ROUTE', 'VERIFY_NEW_ROUTE'].includes(lastPrompt)) {
      const older = lastPrompt === 'VERIFY_OLDER_ROUTE';
      assert.equal(request.url, older ? '/v1/chat/completions' : '/named/v1/chat/completions');
      assert.equal(body.model, older ? 'tui-fixture' : 'Qwen/Qwen3.8-27B');
      assert.equal(request.headers.authorization, 'Bearer ' + (older ? 'TUI_FIXTURE_KEY' : namedCredential));
      activationRoutes.push({prompt: lastPrompt, path: request.url, model: body.model});
      response.writeHead(200, {'content-type': 'text/event-stream'});
      finish(response, lastPrompt + '_CONFIRMED');
      return;
    }
    if (body.model === 'Qwen/Qwen3.8-27B') {
      assert.equal(request.url, '/named/v1/chat/completions');
      assert.equal(request.headers.authorization, 'Bearer '+namedCredential);
      assert.equal(body.reasoning_effort,'low');
      assert.deepEqual(body.chat_template_kwargs,{enable_thinking:true});
      response.writeHead(200, {'content-type':'text/event-stream'});
      if (body.messages.at(-1).content === 'KEY_DURING_QUESTION') {
        releaseNamedQuestion = () => {
          frame(response,{choices:[{delta:{tool_calls:[{index:0,id:'named-modal',function:{name:'userInput',arguments:JSON.stringify({question:'Named model question',options:['Continue','Cancel']})}}]},finish_reason:'tool_calls'}]});
          response.end('data: [DONE]\n\n');
        };
        return;
      }
      finish(response,'TUI_MODELSCOPE_CONFIRMED');
      return;
    }
    if (body.model === 'shared-tui-model' || request.url.includes('/models/shared-tui-model:')) {
      const url = new URL(request.url,'http://127.0.0.1');
      const protocol = url.pathname.endsWith('/messages') ? 'anthropic' : url.pathname.endsWith('/responses') ? 'openai-responses'
        : url.pathname.includes('/models/') ? 'gemini' : 'openai-chat';
      const text = 'TRANSPORT_RECEIVED_' + protocol;
      const key = request.headers[protocol==='anthropic'?'x-api-key':protocol==='gemini'?'x-goog-api-key':'authorization'];
      assert.equal(key,(protocol.startsWith('openai')?'Bearer ':'')+'terminal-only-test-key');
      let reply;
      if (protocol === 'anthropic') {
        assert.equal(url.pathname,'/v1/messages'); assert(Array.isArray(body.messages));
        reply={type:'message',role:'assistant',content:[{type:'text',text}],stop_reason:'end_turn'};
      } else if (protocol === 'openai-responses') {
        assert.equal(url.pathname,'/v1/responses'); assert(Array.isArray(body.input));
        reply={type:'response',status:'completed',output:[{type:'message',role:'assistant',content:[{type:'output_text',text}]}]};
      } else if (protocol === 'gemini') {
        assert.equal(url.pathname,'/v1/models/shared-tui-model:streamGenerateContent'); assert(Array.isArray(body.contents));
        reply={candidates:[{content:{role:'model',parts:[{text}]},finishReason:'STOP'}]};
      } else {
        assert.equal(url.pathname,'/v1/chat/completions'); assert(Array.isArray(body.messages));
        reply={choices:[{message:{role:'assistant',content:text},finish_reason:'stop'}]};
      }
      response.writeHead(200,{'content-type':'application/json'}); response.end(JSON.stringify(reply));
      return;
    }
    response.writeHead(200, {'content-type': 'text/event-stream'});
    const last = body.messages.at(-1);
    if (last.role === 'tool') {
      const result = JSON.parse(last.content);
      finish(response, `UI_REPLY:\n${result.success ? result.output : result.error}`);
      return;
    }
    const prompt = body.messages.findLast(message => message.role === 'user').content;
    prompts.push(prompt);
    if (prompt === 'HOLD') {
      frame(response, {choices: [{delta: {content: 'PARTIAL_UI_REPLY😀'}}]});
      held = response;
      response.once('close', () => {held = undefined;});
    } else if (prompt === 'QUESTION' || prompt === 'HEADLESS_QUESTION') {
      frame(response, {choices: [{delta: {tool_calls: [{index: 0, id: `question-${requests.length}`, function: {name: 'userInput', arguments: JSON.stringify({question: 'Choose an implementation', reason: 'fixture-question', options: ['Option A', 'Option B', 'Option C']})}}]}, finish_reason: 'tool_calls'}]});
      response.end('data: [DONE]\n\n');
    } else if (prompt === 'COMMAND') {
      frame(response, {choices: [{delta: {tool_calls: [{index: 0, id: `command-${requests.length}`, function: {name: 'command_exec', arguments: JSON.stringify({command: `"${process.execPath}" terminal-command.mjs`, timeout: 5})}}]}, finish_reason: 'tool_calls'}]});
      response.end('data: [DONE]\n\n');
    } else if (prompt === 'WRITE') {
      frame(response, {choices: [{delta: {tool_calls: [{index: 0, id: `write-${requests.length}`, function: {name: 'create_file', arguments: JSON.stringify({path: 'must-not-exist.txt', content: 'denied fixture'})}}]}, finish_reason: 'tool_calls'}]});
      response.end('data: [DONE]\n\n');
    } else finish(response, `UI_REPLY:\n${prompt}`);
  } catch (error) {serverFailure = error; response.destroy(error);}
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
fs.writeFileSync(path.join(appRoot, '.reverie/config.json'), JSON.stringify({mode: 'reverie', models: [{model: 'tui-fixture', profile_id: 'tui-profile', provider: 'openai-chat',
  base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'TUI_FIXTURE_KEY'}], active_model_source: 'standard', active_model_index: 0, stream_responses: true, auto_index: false,
  opencode: {api_url: 'http://127.0.0.1:'+server.address().port+'/opencode-fixture'},
  security: {permission_level: 'full_control', permission_mode: 'default'}}));
// Isolate the verification driver's service traffic from external providers.
const blockedProxy='http://127.0.0.1:1';
const environment = {...process.env, HTTP_PROXY:blockedProxy, HTTPS_PROXY:blockedProxy,
  ALL_PROXY:blockedProxy, http_proxy:blockedProxy, https_proxy:blockedProxy, all_proxy:blockedProxy,
  OPENCODE_API_KEY:'', OPENCODE_TOKEN:'',
  MODELSCOPE_API_KEY:'', MODELSCOPE_TOKEN:'', MODELSCOPE_ACCESS_TOKEN:'', REVERIE_TUI_MISSING_REFERENCE:'', REVERIE_APP_ROOT: appRoot, REVERIE_TUI_MODEL_KEY:'terminal-only-test-key', NO_PROXY: [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',')};
function markPhase(label) {
  fs.writeFileSync(path.join(root, 'last-phase.txt'), label);
  if (process.env.CI) console.log('Terminal check: ' + label);
}
function openTerminal(sessionId) {
  terminalExit = undefined;
  cursorRepliesEnabled = true;
  const args = ['--project', project, '--no-index'];
  if (sessionId) args.push('--session', sessionId);
  terminal = pty.spawn(executable, args, {name: 'xterm-256color', cols: display.cols, rows: display.rows, cwd: project, env: environment, useConptyDll: process.platform === 'win32'});
  terminal.onData(bytes => {output += bytes; display.write(bytes);});
  terminal.onExit(value => {terminalExit = value;});
}
async function wait(condition, label) {
  markPhase(label);
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {if (condition()) return; await delay(20);}
  throw new Error(`Timed out: ${label}; terminal exit=${JSON.stringify(terminalExit)}`);
}
function headless(args) {
  return new Promise((resolve, reject) => {
    const prompt = args[args.indexOf('--prompt') + 1];
    markPhase('headless ' + prompt);
    const child = spawn(executable, args, {cwd: project, env: environment, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'], timeout: 30000});
    let stdout = ''; let stderr = '';
    child.stdout.on('data', bytes => {stdout += bytes.toString();});
    child.stderr.on('data', bytes => {stderr += bytes.toString();});
    child.on('error', reject);
    child.on('close', (code, signal) => {
      if (signal) reject(new Error(`Headless fixture ${prompt} stopped by ${signal}: ${stderr}`));
      else resolve({code, stdout, stderr});
    });
    child.stdin.end();
  });
}
let database, report;
try {
  const bridge = startBridge(executable, project, appRoot);
  markPhase('SDK initialization');
  await bridge.ready;
  const state = (await bridge.request('initialize', {projectRoot: project})).state;
  await bridge.request('shutdown');
  markPhase('SDK shutdown');
  assert.equal((await bridge.closed).code, 0);
  database = new DatabaseSync(path.toNamespacedPath(path.join(state.workspace.project_data_dir, 'conversations.sqlite3')), {readOnly: true});
  const messageRows = () => database.prepare('SELECT payload FROM messages ORDER BY rowid').all().map(row => JSON.parse(row.payload));
  const completedCount = () => database.prepare("SELECT count(*) AS count FROM task_runs WHERE state='completed'").get().count;
  markPhase('opening pseudoterminal');
  openTerminal();
  await wait(() => stripVTControlCharacters(output).includes('Use /help for commands') && screenText().includes('Reverie CLI'), 'native terminal startup');
  assert(!output.includes('\x1b[?1049h'));
  // A busy bracketed-paste parser can withhold CPR. The renderer must keep its
  // known cursor instead of synchronously querying the input channel mid-run.
  cursorRepliesEnabled = false;
  checks.push('Actual scrolling viewport without an alternate screen');
  terminal.write('/skill tui-native-skill\r');
  await wait(() => screenText().includes('Skill pinned: tui-native-skill'), 'conversation skill pin');
  terminal.write('/skills inspect tui-native-skill\r');
  await wait(() => screenText().includes('TUI_SKILL_BODY中文😀'), 'complete native skill instructions');
  terminal.write('/skills resource tui-native-skill reference.md\r');
  await wait(() => screenText().includes('TUI_REFERENCE中文😀'), 'native packaged skill resource');
  checks.push('Native /skills pin, complete instructions and packaged resources through the shared kernel');
  const marketRequestsBefore=requests.length;
  terminal.write('/markets list\r');
  await wait(()=>screenText().includes('Markets: 4 sources')&&['Anthropic official plugins','Anthropic Skills','OpenAI Plugins','MCP Registry'].every(name=>screenText().includes(name)),'four native terminal markets');
  const marketCatalogPath=path.join(appRoot,'.reverie/extensions/markets/catalog.json');
  const marketCatalog=()=>fs.existsSync(marketCatalogPath)?JSON.parse(fs.readFileSync(marketCatalogPath,'utf8')):null;
  terminal.write(`/markets add directory "Terminal native market😀" "${marketSource.replaceAll('\\','/')}"\r`);
  await wait(()=>marketCatalog()?.sources.some(source=>source.name==='Terminal native market😀')&&screenText().includes('Market added:'),'explicit native terminal source add');
  const localMarketId=marketCatalog().sources.find(source=>source.name==='Terminal native market😀').id;
  terminal.write(`/markets refresh ${localMarketId}\r`);
  await wait(()=>marketCatalog()?.sources.find(source=>source.id===localMarketId)?.entry_count===35&&screenText().includes('Native terminal entry 0'),'native terminal catalog refresh');
  assert.equal(marketCatalog().sources.find(source=>source.id===localMarketId).content_sha256,crypto.createHash('sha256').update(marketManifestBytes).digest('hex'));
  let marketOutputStart=output.length;
  terminal.write(`/markets show ${localMarketId} 30\r`);
  await wait(()=>stripVTControlCharacters(output.slice(marketOutputStart)).includes('Native terminal entry 34')&&screenText().includes('offset 30'),'native terminal cache pagination');
  marketOutputStart=output.length;
  terminal.write(`/market search ${localMarketId} tui-entry-34\r`);
  await wait(()=>stripVTControlCharacters(output.slice(marketOutputStart)).includes('Native terminal entry 34'),'native terminal cached search alias');
  assert(!stripVTControlCharacters(output.slice(marketOutputStart)).includes('Native terminal entry 0'));
  checks.push('Four lazy markets, explicit directory add, native manifest SHA-256, cache pagination and /market search alias');
  terminal.write(`/markets add manifest "Terminal pending market" "http://127.0.0.1:${server.address().port}/market-hold"\r`);
  await wait(()=>marketCatalog()?.sources.some(source=>source.name==='Terminal pending market'),'native terminal pending source add');
  const pendingMarketId=marketCatalog().sources.find(source=>source.name==='Terminal pending market').id;
  for (const cancelInput of ['/markets stop\r','\x03']) {
    terminal.write(`/markets refresh ${pendingMarketId}\r`);
    await wait(()=>heldMarkets.size===1&&viewportText().includes('Refreshing market'),'actual pending terminal catalog request');
    marketOutputStart=output.length;
    terminal.write('/markets list\r');
    await wait(()=>stripVTControlCharacters(output.slice(marketOutputStart)).includes('Markets: 6 sources'),'responsive terminal during market refresh');
    assert.equal(heldMarkets.size,1,'A read-only market listing cancelled the active refresh');
    terminal.write(cancelInput);
    await wait(()=>heldMarkets.size===0&&!viewportText().includes('Refreshing market')&&viewportText().includes('tui-fixture'),'actual terminal market cancellation');
  }
  terminal.write(`/markets disable ${localMarketId}\r`);
  await wait(()=>marketCatalog()?.sources.find(source=>source.id===localMarketId)?.enabled===false,'native terminal source disable');
  terminal.write(`/markets enable ${localMarketId}\r`);
  await wait(()=>marketCatalog()?.sources.find(source=>source.id===localMarketId)?.enabled===true,'native terminal source enable');
  terminal.write(`/markets remove ${pendingMarketId}\r`);
  await wait(()=>!marketCatalog()?.sources.some(source=>source.id===pendingMarketId),'native terminal source removal');
  assert.equal(requests.length,marketRequestsBefore,'Terminal market management invoked a model');
  checks.push('Actual pending HTTP catalog keeps terminal commands responsive, /markets stop and Ctrl+C release it, source enable/disable/remove and no model request');
  const pasted = 'PASTED_FIRST😀\nPASTED_SECOND';
  const checkTab = process.platform === 'win32' && coreOnly;
  const input = checkTab ? pasted + '\r\n01234567\r\n\tX' : pasted;
  const expected = checkTab ? pasted + '\n01234!567\n\tX' : pasted;
  terminal.write(`\x1b[200~${input}\x1b[201~`);
  if (checkTab) {
    await wait(() => viewportText().split('\n').includes('    X'), 'paste shows four tab columns');
    assert.equal(requests.length, marketRequestsBefore, 'Tab paste submitted before Enter');
    terminal.write('\x1b[A!');
    await wait(() => viewportText().includes('01234!567'), 'Up aligns on the visible column after a tab');
    assert.equal(requests.length, marketRequestsBefore, 'Editing submitted a pasted prompt');
  } else {
    await delay(200);
  }
  assert.equal(prompts.length, 0, `Paste submitted before Enter: ${JSON.stringify(prompts)}`);
  terminal.write('\r');
  await wait(() => completedCount() === 1, 'pasted prompt completion');
  assert.equal(prompts[0], expected);
  const pastedMessages = messageRows();
  assert.equal(pastedMessages.filter(message => message.role === 'Reverie').at(-1).content, `UI_REPLY:\n${expected}`);
  if (checkTab) {
    const persisted = pastedMessages.findLast(message => message.role.toLowerCase() === 'user');
    assert.equal(persisted?.content, expected);
    checks.push('ConPTY paste keeps literal Tab in the request and database, with four-cell display and aligned Up navigation');
  }
  checks.push('Bracketed paste preserves CJK/emoji and multiple lines until explicit Enter');
  const splitHostMarkers = process.env.REVERIE_TUI_SPLIT_HOST_MARKERS === '1';
  const markerDelay = splitHostMarkers ? Number(process.env.REVERIE_TUI_SPLIT_MARKER_DELAY_MS ?? 20) : 20;
  assert(Number.isInteger(markerDelay) && markerDelay >= 0 && markerDelay <= 250);
  const literalPrefix = '0~';
  terminal.write(splitHostMarkers ? '\x1b[20' : '\x1b[200~');
  await delay(markerDelay);
  terminal.write(`${splitHostMarkers ? '0~' : ''}${literalPrefix}PASTED_中文😀\r\n`);
  terminal.write(`SECOND_CRLF${splitHostMarkers ? '\x1b[201' : ''}`);
  await delay(markerDelay);
  terminal.write(splitHostMarkers ? '~' : '\x1b[201~');
  await delay(200);
  assert.equal(prompts.length, 1, 'Fragmented CRLF paste submitted before Enter');
  terminal.write('\r');
  await wait(() => completedCount() === 2, 'fragmented CRLF prompt completion');
  assert.equal(prompts[1], literalPrefix + 'PASTED_中文😀\nSECOND_CRLF');
  checks.push(`${splitHostMarkers ? 'Fragmented host paste markers' : 'Fragmented paste body'} and CRLF preserve text without an automatic action`);
  terminal.write('QUESTION\r');
  await wait(() => screenText().includes('Write a custom answer'), 'three-option question panel');
  const requestsBeforeReply = requests.length;
  terminal.write('\x1b[200~CUSTOM_REPLY😀\nSECOND_REPLY\x1b[201~');
  await delay(200);
  assert.equal(requests.length, requestsBeforeReply, 'Pasted question answer was submitted implicitly');
  terminal.write('\r');
  await wait(() => completedCount() === 3, 'custom question completion');
  assert.match(messageRows().filter(message => message.role === 'Reverie').at(-1).content, /CUSTOM_REPLY😀/);
  checks.push('Three options and a fourth custom answer through the shared kernel');
  terminal.write('COMMAND\r');
  await wait(()=>screenText().includes('Approve command_exec?'),'Normal approval before starting the terminal command');
  terminal.write('\r');
  await wait(() => screenText().includes('COMMAND_TERMINAL_PROGRESS😀'), 'actual command progress in terminal scrollback');
  assert.equal(completedCount(), 3, 'Command output was only shown after completion');
  await wait(() => completedCount() === 4, 'native terminal command completion');
  checks.push('Actual command output reaches terminal scrollback before completion');
  if (!coreOnly) {
    terminal.write('/model\r');
    await wait(() => viewportText().includes('Choose model'), 'model panel');
    terminal.write('\x1b');
    await wait(() => !viewportText().includes('Choose model'), 'model panel cancellation');
  }
  terminal.write('/permission strict\r');
  await wait(() => JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().metadata).runtime_config.settings.security.permission_mode === 'strict', 'strict mode change');
  terminal.write('WRITE\r');
  await wait(() => screenText().includes('Approve create_file?'), 'approval panel');
  terminal.write('PLEASE_DO_NOT_WRITE\r');
  await wait(() => completedCount() === 5, 'custom approval denial');
  assert(!fs.existsSync(path.join(project, 'must-not-exist.txt')));
  assert.match(messageRows().filter(message => message.role === 'Reverie').at(-1).content, /PLEASE_DO_NOT_WRITE/);
  await wait(()=>viewportText().includes('tui-fixture')&&!viewportText().includes('Approve create_file?')&&!viewportText().includes('Reverie is working'),'terminal result delivery after approval');
  checks.push(coreOnly ? 'Per-conversation Strict and custom denial without file writes' : 'Model panel, per-conversation Strict and custom denial with no file side effect');
  display.resize(42, 12);
  const beforeResize=output.length;
  terminal.resize(42, 12);
  await wait(()=>output.length>beforeResize&&viewportText().includes('Enter send'),'actual terminal redraw after resize');
  terminal.write('HOLD\r');
  await wait(() => Boolean(held), 'pending HTTP request');
  await wait(() => screenText().includes('PARTIAL_UI_REPLY😀') && database.prepare("SELECT group_concat(content, '') AS content FROM stream_chunks WHERE kind='assistant'").get().content === 'PARTIAL_UI_REPLY😀', 'native partial reply displayed and persisted before cancellation');
  terminal.write('\x03');
  await wait(() => database.prepare("SELECT count(*) AS count FROM task_runs WHERE state='cancelled'").get().count === 1 && !held, 'actual Ctrl+C cancellation');
  assert.equal(database.prepare("SELECT group_concat(content, '') AS content FROM stream_chunks WHERE kind='assistant'").get().content, 'PARTIAL_UI_REPLY😀');
  terminal.write('/context status\r');
  await wait(() => screenText().includes('resource_not_installed'), 'terminal resource state');
  terminal.write('/context index\r');
  await wait(() => screenText().includes('"structure_ready": true'), 'terminal background structural index');
  const modelRequests = requests.length;
  terminal.write('/context search terminal_context_marker\r');
  await wait(() => screenText().includes('Retrieval: basic') && screenText().includes('共享 Rust 内核返回的终端证据。'), 'actual terminal context evidence');
  assert.equal(requests.length, modelRequests, 'Context management invoked the remote model');
  checks.push('Terminal resources, cancellable background indexing and actual shared-kernel evidence without a model request');
  if (!coreOnly) {
  display.resize(100,26); terminal.resize(100,26);
  const configFile=path.join(appRoot,'.reverie/config.json');
  const baseUrl='http://127.0.0.1:'+server.address().port+'/v1';
  const originalConfig=fs.readFileSync(configFile);
  terminal.write('/model add invalid '+baseUrl+' --provider invalid-test\r');
  await wait(()=>screenText().includes('invalid-test is not yet migrated'),'unsupported transport refused before saving');
  assert.deepEqual(fs.readFileSync(configFile),originalConfig);
  terminal.write('\x15'); // Ctrl+U clears the rejected command retained for correction.
  for(const protocol of ['openai-chat','anthropic','openai-responses','gemini']) {
    const option=protocol==='openai-chat'?'':' --provider '+protocol;
    terminal.write('/model add shared-tui-model '+baseUrl+' REVERIE_TUI_MODEL_KEY'+option+'\r');
    await wait(()=>{
      const row=JSON.parse(fs.readFileSync(configFile)).models.at(-1);
      const selected=JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().metadata).runtime_config.model_ref;
      return row.model==='shared-tui-model' && row.provider===protocol && row.api_key_env==='REVERIE_TUI_MODEL_KEY' && selected.profile_id===row.profile_id;
    },'added and selected exact '+protocol+' profile');
    terminal.write('CHECK_TRANSPORT\r');
    await wait(()=>messageRows().some(m=>m.role==='Reverie' && m.content==='TRANSPORT_RECEIVED_'+protocol),'terminal reply over '+protocol);
    await wait(()=>!viewportText().includes('Reverie is working'),'terminal ready after '+protocol);
  }
  terminal.write('/model\r');
  await wait(()=>viewportText().includes('shared-tui-model (anthropic)'),'same-name profiles with transport labels');
  terminal.write('\x1b[B\x1b[B\r');
  const anthropicId=JSON.parse(fs.readFileSync(configFile)).models.find(m=>m.provider==='anthropic').profile_id;
  await wait(()=>JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().metadata).runtime_config.model_ref.profile_id===anthropicId,'model panel chose the exact same-name profile');
  terminal.write('CHECK_PANEL_SELECTION\r');
  await wait(()=>messageRows().filter(m=>m.role==='Reverie' && m.content==='TRANSPORT_RECEIVED_anthropic').length===2,'request after choosing the earlier Anthropic profile');
  assert(!fs.readFileSync(configFile,'utf8').includes(environment.REVERIE_TUI_MODEL_KEY));
  checks.push('Added four same-name profiles in the real terminal, selected each exact profile, and received replies over all four authenticated HTTP protocols');
  await wait(()=>!viewportText().includes('Reverie is working'),'terminal ready for ModelScope');
  const namedUrl='http://127.0.0.1:'+server.address().port+'/named';
  terminal.write('/modelscope url '+namedUrl+'\r');
  await wait(()=>JSON.parse(fs.readFileSync(configFile)).modelscope?.api_url===namedUrl,'stored ModelScope URL');
  terminal.write('/modelscope key-env REVERIE_TUI_MODEL_KEY\r');
  await wait(()=>JSON.parse(fs.readFileSync(configFile)).modelscope.api_key_env==='REVERIE_TUI_MODEL_KEY','stored ModelScope key reference');
  terminal.write('/modelscope model Qwen/Qwen3.8-27B low\r');
  await wait(()=>JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().metadata).runtime_config.provider_settings.reasoning_effort==='low','selected ModelScope reasoning');
  terminal.write('CHECK_NAMED_SOURCE\r');
  await wait(()=>messageRows().some(m=>m.role==='Reverie' && m.content==='TUI_MODELSCOPE_CONFIRMED'),'authenticated ModelScope turn and terminal reply');
  checks.push('Native PTY saved ModelScope URL and key reference, selected Qwen low reasoning and received its authenticated reply');
  await wait(()=>!viewportText().includes('Reverie is working'),'named model turn complete');
  const config=()=>JSON.parse(fs.readFileSync(configFile));
  terminal.write('/modelscope check\r');
  await wait(()=>screenText().includes('API key: environment') && screenText().includes(namedUrl+'/v1'),'status resolves the configured environment credential and URL');
  terminal.write('/modelscope baseurl default\r');
  await wait(()=>config().modelscope.api_url==='','endpoint reset');
  terminal.write('/modelscope endpoint\r');
  await wait(()=>viewportText().includes('restores the default') && viewportText().includes('api-inference.modelscope.cn'),'current endpoint editor');
  terminal.write('\x15'+namedUrl+'\r');
  await wait(()=>config().modelscope.api_url===namedUrl,'edited endpoint persisted');
  const secrets = ['literal-tui-modelscope-fixture','cancelled-private-fixture','inline-private-fixture'];
  function privateOutput() {
    for(const secret of secrets) {
      assert(!stripVTControlCharacters(output).includes(secret),'Fixture credential in terminal output');
      assert(!screenText().includes(secret),'Fixture credential in terminal scrollback');
      assert(!JSON.stringify(messageRows()).includes(secret),'Fixture credential in conversation');
      assert(!JSON.stringify(requests).includes(secret),'Fixture credential in model request body');
    }
  }
  terminal.write('/modelscope APIKEY '+secrets[2]+'\r');
  await wait(()=>viewportText().includes('Use /modelscope'),'inline secret rejected');
  terminal.write('\x1b[A');
  await wait(()=>viewportText().includes('/modelscope endpoint'),'invalid secret command excluded from recall');
  terminal.write('\x15/modelscope LOGIN\r');
  await wait(()=>viewportText().includes('Input masked'),'literal credential editor');
  terminal.write(secrets[0]);
  await wait(()=>viewportText().includes('********'),'credential is masked');
  privateOutput();
  terminal.write('\r');
  await wait(()=>config().modelscope.api_key===secrets[0] && !config().modelscope.api_key_env,'literal credential saved without old reference');
  namedCredential=secrets[0];
  const replies=()=>messageRows().filter(m=>m.role==='Reverie' && m.content==='TUI_MODELSCOPE_CONFIRMED').length;
  terminal.write('CHECK_LITERAL_KEY\r');
  await wait(()=>replies()===2,'authenticated chat using the saved literal');
  terminal.write('/permission full_access\r');
  await wait(()=>JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().metadata).runtime_config.settings.security.permission_mode==='full_access','question can run without an approval dialog');
  terminal.write('KEY_DURING_QUESTION\r');
  await wait(()=>!!releaseNamedQuestion,'loopback model waiting before asking question');
  terminal.write('/modelscope key\r');
  await wait(()=>viewportText().includes('Input masked'),'open credential editor during model request');
  terminal.write(secrets[1]); await wait(()=>viewportText().includes('********'),'in-flight credential masked');
  releaseNamedQuestion();
  await wait(()=>database.prepare("SELECT count(*) AS n FROM task_runs WHERE state='waiting_user'").get().n===1,'running model reached its user question while editing the key');
  assert(viewportText().includes('Input masked'));
  privateOutput();
  terminal.write('\x1b');
  await wait(()=>viewportText().includes('Named model question'),'question delivered after cancelling credential change');
  terminal.write('\r');
  await wait(()=>replies()===3,'original running task completes after question');
  assert.equal(config().modelscope.api_key,secrets[0]);
  terminal.write('/modelscope api-key\r');
  await wait(()=>viewportText().includes('Input masked'),'masked environment reference');
  terminal.write('ENV:REVERIE_TUI_MODEL_KEY\r');
  await wait(()=>config().modelscope.api_key_env==='REVERIE_TUI_MODEL_KEY' && !config().modelscope.api_key,'environment reference replaces the literal');
  namedCredential='terminal-only-test-key';
  terminal.write('CHECK_REFERENCE\r');
  await wait(()=>replies()===4,'real request after changing credential source');
  privateOutput();
  checks.push('ModelScope status, endpoint reset and editor, masked literal and environment reference, private history and an actual question during credential entry');
  await wait(()=>!viewportText().includes('Reverie is working'),'ready for ModelScope activation');
  const activeId=database.prepare('SELECT id FROM conversations WHERE deleted=0 ORDER BY updated_at DESC LIMIT 1').get().id;
  const admin=startBridge(executable,project,appRoot,environment);
  await admin.ready;
  const sdk=async (action,payload={})=>{
    const response=await admin.request(action,{projectRoot:project,...payload});
    assert.notEqual(response.type,'error',response.error);
    return response;
  };
  try {
    await sdk('initialize');
    const existing=(await sdk('createSession',{name:'Existing independent standard conversation'})).session.id;
    const readSnapshot=async id=>(await sdk('getConversationConfig',{sessionId:id})).configuration;
    const preserved=await readSnapshot(existing);
    assert.equal(preserved.model_ref.source,'standard');
    terminal.write('/model tui-fixture\r');
    const activeRef=()=>JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE id=?').get(activeId).metadata).runtime_config.model_ref;
    await wait(()=>activeRef().source==='standard','current conversation returned to standard');
    terminal.write('/modelscope key-env REVERIE_TUI_MISSING_REFERENCE\r');
    await wait(()=>config().modelscope.api_key_env==='REVERIE_TUI_MISSING_REFERENCE','unavailable environment reference stored');
    terminal.write('/modelscope activate\r');
    await wait(()=>viewportText().includes('Input masked'),'activation requests a missing credential');
    terminal.write(secrets[1]+'\x03');
    await wait(()=>!viewportText().includes('Input masked'),'Ctrl+C cancelled activation');
    assert.equal(activeRef().source,'standard');
    assert.equal(config().active_model_source,'standard');
    assert.equal(config().modelscope.api_key_env,'REVERIE_TUI_MISSING_REFERENCE');
    terminal.write('/modelscope use\r'); await wait(()=>viewportText().includes('Input masked'),'retry activation using alias');
    terminal.write('env:REVERIE_TUI_MODEL_KEY\r');
    await wait(()=>activeRef().source==='modelscope' && config().active_model_source==='modelscope','current conversation and workspace default activated');
    assert.deepEqual(await readSnapshot(existing),preserved);
    async function sendFrom(sessionId, caption, prompt) {
      await wait(() => viewportText().includes(caption), 'model and conversation in footer: ' + caption);
      terminal.write(prompt + '\r');
      const saved = database.prepare("SELECT 1 FROM messages WHERE session_id=? AND json_extract(payload,'$.role')='Reverie' AND json_extract(payload,'$.content')=?");
      await wait(() => saved.get(sessionId, prompt + '_CONFIRMED'), 'authenticated reply saved to ' + sessionId);
      await wait(() => viewportText().includes(caption), 'ready for the next conversation switch');
    }
    await sendFrom(activeId, 'Qwen3.8-27B · New conversation', 'VERIFY_CURRENT_ROUTE');
    const index = (await sdk('listSessions')).sessions.items.findIndex(item => item.id === existing);
    assert(index >= 0);
    terminal.write('/sessions\r');
    await wait(() => viewportText().includes('Choose conversation'), 'session picker after activation');
    terminal.write('\x1b[B'.repeat(index) + '\r');
    await sendFrom(existing, 'tui-fixture · Existing independent standard conversation', 'VERIFY_OLDER_ROUTE');
    terminal.write('/session new After named provider activation\r');
    const findFuture = database.prepare("SELECT id FROM conversations WHERE name='After named provider activation' AND deleted=0");
    await wait(() => findFuture.get(), 'new conversation created from the terminal');
    const future = findFuture.get().id;
    assert.deepEqual((await readSnapshot(future)).model_ref,activeRef());
    await sendFrom(future, 'Qwen3.8-27B · After named provider activation', 'VERIFY_NEW_ROUTE');
    assert.equal(activationRoutes.length, 3);
    terminal.write('/new "Alias session" 后续\r');
    const aliasSession = database.prepare("SELECT id FROM conversations WHERE name='Alias session 后续' AND deleted=0");
    await wait(() => aliasSession.get(), '/new preserves the complete quoted conversation name');
    assert.deepEqual((await readSnapshot(aliasSession.get().id)).model_ref, activeRef());
    await sdk('selectModel',{source:'standard',modelId:'tui-fixture',profileId:'tui-profile'});
    checks.push('Cancelled activation preserved current and default sources; successful activation updated both and a new session inherited it, leaving the older session snapshot intact');
    checks.push('The terminal footer and authenticated requests match each selected conversation after activation: current ModelScope, older standard, newly created ModelScope');
    privateOutput();

    const addProfile = async (model, provider = 'openai-chat') => (await sdk('addStandardModel', {
      model: {model, provider, base_url: baseUrl, api_key_env: 'REVERIE_TUI_MODEL_KEY'},
    })).profile_id;
    const profiles = () => config().models.map(model => model.profile_id);
    const prefix = await addProfile('temporary-first');
    const target = await addProfile('deletion-twin');
    const twin = await addProfile('deletion-twin', 'anthropic');
    const beforeInvalid = fs.readFileSync(configFile);
    for (const [command, diagnostic] of [
      ['/model delete 0', 'positive standard model number'],
      ['/model delete ' + (profiles().length + 1), 'number is out of range'],
    ]) {
      terminal.write(command + '\r');
      await wait(() => viewportText().includes(diagnostic), 'invalid deletion number rejected');
      terminal.write('\x15');
      assert.deepEqual(fs.readFileSync(configFile), beforeInvalid);
    }
    async function openDeletion(id, verb = 'delete') {
      const number = profiles().indexOf(id) + 1;
      assert(number > 0);
      terminal.write('/model ' + verb + ' ' + number + '\r');
      await wait(() => viewportText().includes('Delete standard model #' + number + '?'), 'confirm numbered standard profile ' + id);
    }
    await openDeletion(target, 'remove');
    const beforeCancel = fs.readFileSync(configFile);
    terminal.write('\r');
    await wait(() => !viewportText().includes('Delete standard model #'), 'default choice cancelled deletion');
    assert.deepEqual(fs.readFileSync(configFile), beforeCancel);
    await openDeletion(target);
    await sdk('deleteStandardModel', {profileId: prefix});
    terminal.write('\x1b[B\r');
    await wait(() => !profiles().includes(target), 'confirmed deletion used the original profile after a row moved');
    assert(profiles().includes(twin));
    const vanished = await addProfile('disappearing-profile');
    await openDeletion(vanished);
    await sdk('deleteStandardModel', {profileId: vanished});
    const afterDisappearance = fs.readFileSync(configFile);
    terminal.write('\x1b[B\r');
    await wait(() => viewportText().includes('Model profile not found') && !viewportText().includes('Delete standard model #'), 'stale removal closed the dialog and reported the missing target');
    assert.deepEqual(fs.readFileSync(configFile), afterDisappearance);

    const chosen = await addProfile('terminal-selected-profile');
    terminal.write('/model terminal-selected-profile\r');
    const aliasId = aliasSession.get().id;
    const savedRef = () => JSON.parse(database.prepare('SELECT metadata FROM conversations WHERE id=?').get(aliasId).metadata).runtime_config.model_ref;
    await wait(() => savedRef().profile_id === chosen, 'temporary profile selected in the current conversation');
    await openDeletion(chosen);
    terminal.write('\x1b[B\r');
    await wait(() => !profiles().includes(chosen) && viewportText().includes('Choose a model with /model'), 'removed selection leaves an actionable footer');
    assert.equal(savedRef().profile_id, chosen);
    const requestCount = requests.length;
    const denied = await admin.request('runPrompt', {sessionId:aliasId, projectRoot:project, prompt:'missing profile', noIndex:true});
    assert.equal(denied.type, 'error');
    assert.match(denied.error, /unavailable or ambiguous/);
    assert.equal(requests.length, requestCount);
    await sdk('getSession', {sessionId:aliasId});
    assert.equal((await sdk('getState')).state.workspace.active_model, null);
    terminal.write('/quit\r');
    await wait(() => terminalExit !== undefined, 'first terminal exited with the unresolved selection');
    assert.equal(terminalExit.exitCode, 0);
    const restartOffset = output.length;
    openTerminal(aliasId);
    await wait(() => stripVTControlCharacters(output.slice(restartOffset)).includes('Use /help for commands.')
      && viewportText().includes('Choose a model with /model'), 'restarted terminal reopened the original conversation');
    cursorRepliesEnabled = false;
    terminal.write('/mode writer\r');
    await wait(() => viewportText().includes('Conversation mode: writer'), 'enter Writer with a missing saved model');
    terminal.write('/wstyle list\r');
    await wait(() => screenText().includes('WStyle cards: 6'), 'offline Writer cards without a model profile');
    terminal.write('/wstyle extract missing-model-check --sample terminal-context.md\r');
    await wait(() => viewportText().includes('Saved conversation model profile is unavailable'), 'online Writer command needs a replacement model');
    terminal.write('/mode reverie\r');
    await wait(() => viewportText().includes('Conversation mode: reverie'), 'leave Writer while offline');
    assert.equal(savedRef().profile_id, chosen);
    assert.equal(requests.length, requestCount);
    checks.push('A restarted conversation with a deleted profile can enter Writer and list its cards offline; extraction preserves the saved selection and sends zero requests');
    terminal.write('/model\r');
    await wait(() => viewportText().includes('Choose model'), 'replacement picker in the affected conversation');
    terminal.write('\r');
    await wait(() => savedRef().profile_id === 'tui-profile', 'explicit replacement selected');
    terminal.write('RECOVERED_PROFILE\r');
    await wait(() => messageRows().some(m => m.content === 'UI_REPLY:\nRECOVERED_PROFILE'), 'real model reply after profile recovery');
    assert(requests.some(r => r.model === 'tui-fixture' && r.messages?.at(-1)?.content === 'RECOVERED_PROFILE'));
    checks.push('Confirmed standard model deletion by stable profile, numeric range, default cancellation, concurrent moves and disappearance, no fallback request, and an authenticated reply after explicit selection in a restarted terminal');
  } finally {
    await admin.request('shutdown'); assert.equal((await admin.closed).code,0);
  }
  }
  terminal.write('/quit\r');
  await wait(() => terminalExit !== undefined, 'normal terminal exit');
  assert.equal(terminalExit.exitCode, 0);
  assert(output.includes('\x1b[?2004l'));
  checks.push('Resize, Ctrl+C, retained partial text and normal terminal cleanup');
  const jsonRun = await headless(['--project', project, '--prompt', 'CLI_JSON', '--no-index', '--json']);
  assert.equal(jsonRun.code, 0, jsonRun.stderr);
  assert.equal(JSON.parse(jsonRun.stdout).result.output_text, 'UI_REPLY:\nCLI_JSON');
  assert(!jsonRun.stdout.includes('TUI_FIXTURE_KEY'));
  const question = await headless(['--project', project, '--prompt', 'HEADLESS_QUESTION', '--no-index', '--json']);
  assert.equal(question.code, 1);
  assert.equal(JSON.parse(question.stdout).result.state, 'cancelled');
  checks.push('Native single-prompt JSON entry and no implicit headless authorization');
  if (serverFailure) throw serverFailure;
  report = {schema: 'reverie.rust-tui-smoke.v1', passed: true, verified_at: new Date().toISOString(), executable,
    executable_sha256: crypto.createHash('sha256').update(fs.readFileSync(executable)).digest('hex'), root, platform: process.platform, mode: coreOnly ? 'core-only' : 'full', checks, activationRoutes,
    scope: 'Actual native executable and pseudoterminal input/output, shared Rust kernel, SQLite transcript and loopback model fixture; not physical keyboard/IME, GUI, DPI or full terminal acceptance.'};
} catch (error) {
  console.error(JSON.stringify({error:String(error),terminalExit,prompts,terminal_tail:stripVTControlCharacters(output).slice(-3500)}));
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({passed: false, checks, prompts, error: String(error), stack: error.stack, terminalExit}, null, 2) + '\n');
  fs.writeFileSync(path.join(root, 'fixture-requests.json'), JSON.stringify(requests, null, 2) + '\n');
  throw error;
} finally {
  markPhase('disposing terminal display');
  fs.writeFileSync(path.join(root, 'terminal.txt'), output);
  fs.writeFileSync(path.join(root, 'screen.txt'), screenText());
  displayReplies.dispose();
  display.dispose();
  database?.close();
  if (terminal && !terminalExit) terminal.kill();
  markPhase('closing loopback server');
  const closed = new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
  held?.destroy();
  for(const response of heldMarkets)response.destroy();
  server.closeAllConnections();
  await closed;
}
markPhase('terminal, database and server closed');
try {
  await wait(() => {const current=conptyResources();return Object.keys(conptyBaseline).every(name=>current[name]<=conptyBaseline[name]);}, 'ConPTY MessagePort/PipeWrap returned to baseline');
} catch (error) {
  fs.writeFileSync(path.join(root, 'failure.json'), JSON.stringify({
    passed:false, mode:coreOnly?'core-only':'full', checks, terminalExit,
    error:String(error), resources:{baseline:conptyBaseline, after:conptyResources()},
  }, null, 2) + '\n');
  throw error;
}
report.resources = {baseline: conptyBaseline, after: conptyResources()};
fs.writeFileSync(path.join(root, 'report.json'), JSON.stringify(report, null, 2) + '\n');
console.log(JSON.stringify({passed: true, checks: checks.length, report: path.join(root, 'report.json')}));
