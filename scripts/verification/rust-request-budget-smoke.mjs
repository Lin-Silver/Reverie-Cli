import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import {startBridge} from './rust-bridge-client.mjs';

const [binary, destination] = process.argv.slice(2);
if (!binary || !destination) throw Error('Usage: node rust-request-budget-smoke.mjs <release-exe> <new-output>');
const executable = path.resolve(binary), output = path.resolve(destination);
fs.mkdirSync(output, {recursive: true});
const root = fs.mkdtempSync(path.join(output, 'case-')), requests = [], checks = [], replies = [], exits = [];
const save = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value, null, 2));
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
let bridge;
const server = http.createServer(async (request, response) => {
  let body = ''; for await (const bytes of request) body += bytes;
  requests.push(JSON.parse(body)); save('provider-requests.json', requests);
  response.writeHead(200, {'content-type': 'application/json'});
  response.end(JSON.stringify({choices: [{message: {role: 'assistant', content: 'The oversized request reached the Provider.'}, finish_reason: 'stop'}]}));
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
try {
  save('identity.json', {executable, executable_sha256: sha(executable), script_sha256: sha(new URL(import.meta.url))});
  for (const scenario of ['tool-schema', 'output-reserve']) {
    const project = path.join(root, scenario, 'project'), app = path.join(root, scenario, 'app');
    fs.mkdirSync(project, {recursive: true}); fs.mkdirSync(path.join(app, '.reverie'), {recursive: true});
    fs.writeFileSync(path.join(app, '.reverie/config.json'), JSON.stringify({mode: 'reverie', auto_index: false, stream_responses: false,
      api_max_retries: 0, max_context_tokens: 4096, models: [{model: 'budget-fixture', profile_id: 'budget-fixture',
        provider: 'openai-chat', base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key: 'SYNTHETIC_REQUEST_BUDGET',
        max_context_tokens: 4096, ...(scenario === 'output-reserve' ? {tool_calling: false, max_output_tokens: 4096} : {})}],
      active_model_source: 'standard', active_model_index: 0,
      security: {permission_level: 'workspace_write', permission_mode: 'full_access'}}));
    bridge = startBridge(executable, project, app); await bridge.ready;
    assert.equal((await bridge.request('initialize', {projectRoot: project})).type, 'state');
    const before = requests.length;
    const reply = await bridge.request('runPrompt', {prompt: 'Check the final actual request budget.', noIndex: true}, 60000);
    replies.push({scenario, reply}); save('sdk-replies.json', replies);
    if (requests.length !== before) {
      assert.equal(requests.length, before + 1, 'Fixture must not enter compaction/handoff');
      assert.equal(requests.at(-1).messages.at(-1).content, 'Check the final actual request budget.');
      assert.equal(requests.at(-1).tools?.length > 0, scenario === 'tool-schema');
    }
    assert.equal(requests.length, before, `${scenario}: an oversized actual request must be rejected before network delivery`);
    assert.equal(reply.type, 'prompt.result'); assert.equal(reply.result.success, false);
    assert.match(reply.result.error, /context capacity/i);
    await bridge.request('shutdown'); exits.push(await bridge.closed); assert.equal(exits.at(-1).code, 0); bridge = undefined;
    checks.push(scenario);
  }
  save('report.json', {passed: true, checks, requests: requests.length, exits, scope: 'Windows release SDK final request preflight; local text counter with estimated envelopes and media, not exact vendor tokenization.'});
  console.log(JSON.stringify({passed: true, checks: checks.length, root}));
} catch (error) {save('failure.json', {error: error.stack}); throw error;}
finally {
  if (bridge) {save('sdk-events.json', bridge.events); bridge.child.stdin.end(); await bridge.closed;}
  server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
}
