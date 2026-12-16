import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';

const [exeArg, outputArg] = process.argv.slice(2);
assert(exeArg && outputArg, 'Supply a native executable and a new evidence directory');
const executable = path.resolve(exeArg), output = path.resolve(outputArg);
assert(!fs.existsSync(output), 'Preserve earlier evidence');
const project = path.join(output, 'workspace'), database = path.join(output, 'context.sqlite3');
fs.mkdirSync(project, {recursive: true});
fs.writeFileSync(path.join(project, '中文.txt'), Array.from({length: 100}, (_, index) => `第${index}行 · 原始中文 😀 ${'可验证原文'.repeat(12)}`).join('\n'));
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const checks = [];
function run(args) {
  const result = spawnSync(executable, ['--context-engine', ...args], {encoding: 'utf8', windowsHide: true, timeout: 30000});
  assert.ifError(result.error); assert.equal(result.status, 0, result.stderr);
  return result.stdout;
}
try {
  run(['index', project, database]);
  for (const budget of [0, 1, 32, 64, 128, 512, 12000, undefined]) {
    const request = {query_type: 'file', query: '中文.txt', ...(budget === undefined ? {} : {max_tokens: budget})};
    const stdout = run(['lookup', database, JSON.stringify(request)]);
    const characters = Array.from(stdout).length, tokens = Math.floor(characters / 4), maximum = budget ?? 12000;
    fs.writeFileSync(path.join(output, `budget-${budget ?? 'default'}.txt`), stdout);
    assert(maximum === 0 ? characters === 0 : tokens <= maximum, `Final stdout exceeds max_tokens=${maximum}: ${characters} characters / ${tokens} estimated tokens`);
    if (stdout) {
      const parsed = JSON.parse(stdout);
      assert.equal(parsed.output_characters, characters);
      assert.equal(parsed.estimated_tokens, tokens);
      assert.equal(parsed.max_tokens, maximum);
      assert.equal(parsed.budget_scope, 'complete_output');
    }
    checks.push({budget: maximum, characters, estimated_tokens: tokens});
  }
  fs.writeFileSync(path.join(output, 'report.json'), JSON.stringify({passed: true, executable, sha256: hash(executable), source_sha256: hash(path.join(project, '中文.txt')), checks}, null, 2) + '\n');
  console.log(JSON.stringify({passed: true, checks: checks.length, output}));
} catch (error) {
  fs.writeFileSync(path.join(output, 'failure.json'), JSON.stringify({error: String(error.stack || error), executable, sha256: hash(executable), checks}, null, 2) + '\n');
  throw error;
}
