import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';
import {startSenseNovaRelay} from './rust-live-sensenova-relay.mjs';

const [binary, continuityDirectory, destination, operation = 'both', startLine, endLine] = process.argv.slice(2);
if (!binary || !continuityDirectory || !destination) throw Error('Usage: node rust-wstyle-live-editorial.mjs <Rust-exe> <completed-continuity-output> <new-evidence> [both|review|extract] [review-start-line review-end-line]');
assert(['both', 'review', 'extract'].includes(operation));
if (startLine || endLine) assert(/^\d+$/.test(startLine) && /^\d+$/.test(endLine) && Number(startLine) > 0 && Number(endLine) >= Number(startLine));
if (!process.env.SENSENOVA_API_KEY) throw Error('The authorized environment reference is required; its value is never recorded.');
const executable = path.resolve(binary), fixture = path.resolve(continuityDirectory), output = path.resolve(destination);
fs.mkdirSync(output);
const project = path.join(fixture, 'project'), app = path.join(fixture, 'app'), novel = 'water-station-native';
const managed = path.join(project, 'novels', novel), reader = path.join(project, 'novel', novel);
const sha = value => crypto.createHash('sha256').update(value).digest('hex');
const save = (file, value) => fs.writeFileSync(path.join(output, file), JSON.stringify(relay.sanitized(value), null, 2) + '\n');
const configPath = path.join(app, '.reverie/config.json'), originalConfig = fs.readFileSync(configPath);
const runtimeConfig = JSON.parse(originalConfig);
const priorSession = JSON.parse(fs.readFileSync(path.join(fixture, 'evidence/session-readback.json')));
const session = priorSession.session.id;
const files = [path.join(app, '.reverie/config.json'), path.join(managed, 'tracking/state.json'),
  ...fs.readdirSync(managed).filter(name => name.endsWith('.md')).map(name => path.join(managed, name)),
  ...fs.readdirSync(path.join(managed, 'chapters')).map(name => path.join(managed, 'chapters', name)),
  ...fs.readdirSync(reader).filter(name => name.endsWith('.txt')).map(name => path.join(reader, name))];
const relay = await startSenseNovaRelay(path.join(output, 'live-wire.json'));
runtimeConfig.sensenova.api_url = relay.origin;
const runtimeConfigBytes = Buffer.from(JSON.stringify(runtimeConfig));
fs.writeFileSync(configPath, runtimeConfigBytes);
const before = files.map(file => ({file, sha256: sha(fs.readFileSync(file))}));
const checks = [], results = [];
let bridge;
async function request(args) {
  const start = bridge.events.length;
  const reply = relay.sanitized(await bridge.request('wstyleCommand', {projectRoot: project, sessionId: session, args}, 90000));
  const events = bridge.events.slice(start);
  const record = {args, reply, events}; results.push(record); save('operations.json', results);
  assert.equal(reply.type, 'wstyle.result', JSON.stringify(reply));
  const started = events.map(event => event.event).find(event => event?.type === 'wstyle.started');
  assert(started?.diagnostics_path, 'An actual dedicated call must preserve diagnostics identity');
  const diagnostics = started.diagnostics_path;
  save(`request-${results.length}.json`, JSON.parse(fs.readFileSync(path.join(diagnostics, 'request.json'))));
  if (!reply.success) {
    assert(fs.existsSync(path.join(diagnostics, 'failure.json')), 'Model rejection/timeout must preserve failure diagnostics');
  }
  assert.equal(reply.success, true, JSON.stringify(reply));
  for (const entry of before) assert.equal(sha(fs.readFileSync(entry.file)), entry.sha256, 'Editorial calls must not rewrite sources/configuration: ' + entry.file);
  assert(!events.some(event => ['tool.started', 'tool.finished'].includes(event.event?.type)), 'Editorial models must not execute tools');
  return {reply, diagnostics};
}
try {
  save('identity.json', {started: new Date().toISOString(), executable, exe_sha256: sha(fs.readFileSync(executable)),
    script_sha256: sha(fs.readFileSync(new URL(import.meta.url))), source: 'sensenova', model: 'sensenova-6.8-flash',
    session, project, app, source_hashes: before, operation, review_range: startLine ? [Number(startLine), Number(endLine)] : null,
    authorization: 'Maintainer authorized modes real tests without token cap'});
  bridge = startBridge(executable, project, app); await bridge.ready;
  assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state');
  if (operation !== 'extract') {
  const review = await request(`review ${novel} --chapter 3${startLine ? ` --start-line ${startLine} --end-line ${endLine}` : ''}`);
  const reviewInput = JSON.parse(fs.readFileSync(path.join(review.diagnostics, 'request.json')));
  assert.equal(reviewInput.chapter, 3);
  assert(reviewInput.previous_chapters.every(chapter => chapter.chapter < 3));
  assert(reviewInput.prose.reduce((n, line) => n + [...line.text].length, 0) <= 16000);
  if (startLine) assert(reviewInput.prose.every(line => line.line >= Number(startLine) && line.line <= Number(endLine)));
  const report = review.reply.data.report;
  assert.equal(report.schema, 'reverie.writer.editorial-review.v1');
  for (const issue of report.model_review.issues) {
    const line = reviewInput.prose.find(line => line.line === issue.line_start);
    assert(line?.text.includes(issue.quote), 'Every accepted model quote must match the exact submitted source line');
  }
  save('model-opinion-review.json', {classification: 'Model opinion, not independent reader assessment', report});
  checks.push('Real bounded review validates numbered quotations and earlier chapters while preserving complete original prose');
  }
  if (operation !== 'review') {
  const sampleRelative = `novel/${novel}/chapter-0001.txt`;
  const sample = fs.readFileSync(path.join(project, sampleRelative), 'utf8');
  const lines = sample.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
  if (lines.at(-1) === '') lines.pop(); // Rust str::lines excludes the final terminator.
  let end = 0, characters = 0;
  for (const line of lines) {const next = characters + [...line].length + (end ? 1 : 0); if (next > 12000) break; characters = next; end++;}
  assert(end > 0 && characters > 0, 'Choose a complete explicit line range; do not truncate a source line');
  save('extraction-range.json', {sample: sampleRelative, file_sha256: sha(Buffer.from(sample)), start_line: 1, end_line: end, characters});
  const extracted = await request(`extract original-water-station-principles --sample ${sampleRelative} --start-line 1 --end-line ${end} --layer prose --source-note "Maintainer-authorized original continuity sample; limited mechanism analysis"`);
  assert.equal(extracted.reply.data.enabled, false);
  const cardPath = extracted.reply.data.path;
  assert(fs.existsSync(cardPath));
  save('extracted-card.json', {path: cardPath, sha256: sha(fs.readFileSync(cardPath)), result: extracted.reply.data});
  checks.push('Real extraction uses an explicit original UTF-8 line range, validates evidence and installs a disabled Card');
  }
  assert.equal(relay.records.length, results.length, 'Editorial requests must not retry');
  for (const [index, record] of relay.records.entries()) {
    assert.equal(record.status, 200); assert.equal(record.state, 'complete');
    assert.equal(record.request.max_tokens, results[index].args.startsWith('review ') ? 4096 : 6144);
    assert(!record.request.tools?.length);
    assert.equal(record.request.messages.length, 1, 'Anthropic editorial wire has one explicit-source user message plus its dedicated system');
  }
  await bridge.request('shutdown'); const exit = await bridge.closed; assert.equal(exit.code, 0);
  save('report.json', {checks, actual_auxiliary_calls: results.length, exit, finished: new Date().toISOString(),
    limits: {review_tokens: 4096, extract_tokens: 6144, timeout_seconds: 60, automatic_api_retries: 0},
    independent_literary_reading: 'Separate human/agent reading required; model opinions are labelled'});
  console.log(JSON.stringify({checks: checks.length, output}));
} catch (error) {save('failure.json', {error: error.stack, successful_operations: results.filter(result => result.reply.success).length}); throw error;}
finally {
  if (bridge) {save('sdk-events.json', bridge.events); if (bridge.child.exitCode === null) {bridge.child.stdin.end(); await bridge.closed;}}
  if (fs.readFileSync(configPath).equals(runtimeConfigBytes)) fs.writeFileSync(configPath, originalConfig);
  else save('config-restore-conflict.json', {expected_sha256: sha(runtimeConfigBytes), actual_sha256: sha(fs.readFileSync(configPath)), restored: false});
  await relay.close();
}
