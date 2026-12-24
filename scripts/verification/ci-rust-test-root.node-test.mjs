import assert from 'node:assert/strict';
import fs from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const script = fileURLToPath(new URL('./ci-rust-test-root.mjs', import.meta.url));

function runHelper() {
  const workspace = fs.mkdtempSync(path.join(tmpdir(), 'ci-rust-test-root-node-test-'));
  const runnerTemp = fs.mkdtempSync(path.join(workspace, 'runner-'));
  const githubEnv = path.join(workspace, 'github.env');
  fs.writeFileSync(githubEnv, 'PREEXISTING=value\n', 'utf8');
  const result = spawnSync(process.execPath, [script], {
    env: { ...process.env, RUNNER_TEMP: runnerTemp, GITHUB_ENV: githubEnv },
    encoding: 'utf8',
  });
  return { githubEnv, result, runnerTemp, workspace };
}

function readExports(file) {
  return Object.fromEntries(fs.readFileSync(file, 'utf8').trimEnd().split(/\r?\n/).map((line) => {
    const index = line.indexOf('=');
    return [line.slice(0, index), line.slice(index + 1)];
  }));
}

test('creates physical isolated roots and usable RATS fixtures', () => {
  const context = runHelper();
  try {
    assert.equal(context.result.status, 0, context.result.stderr || context.result.stdout);
    const exports = readExports(context.githubEnv);
    assert.equal(exports.PREEXISTING, 'value');
    const root = exports.REVERIE_PLUGIN_RUNTIME_TEST_ROOT;
    const runnerTemp = fs.realpathSync.native(context.runnerTemp);
    assert.equal(root, fs.realpathSync.native(root));
    const relativeRoot = path.relative(runnerTemp, root);
    assert.ok(relativeRoot && !relativeRoot.startsWith('..') && !path.isAbsolute(relativeRoot));
    for (const key of ['TMP', 'TEMP', 'TMPDIR', 'REVERIE_TEST_TEMP', 'REVERIE_MEMORY_TEST_ROOT']) assert.equal(exports[key], root);

    const ratsData = exports.REVERIE_RATS_TEST_ROOT;
    const ratsPe = exports.REVERIE_RATS_PE_FIXTURE_ROOT;
    assert.notEqual(ratsData, root);
    assert.notEqual(ratsPe, root);
    assert.equal(path.dirname(ratsData), root);
    assert.equal(path.dirname(ratsPe), root);
    fs.writeFileSync(path.join(ratsData, 'probe.txt'), 'usable\n', 'utf8');
    assert.equal(fs.readFileSync(path.join(ratsData, 'probe.txt'), 'utf8'), 'usable\n');

    if (process.platform === 'win32') {
      const names = ['fixture-engine.exe', 'fixture-engine.terminal.exe', 'fixture-impostor.exe'];
      for (const name of names) {
        const file = path.join(ratsPe, name);
        assert.ok(fs.statSync(file).isFile());
        assert.ok(fs.statSync(file).size > 0);
      }
      const paths = names.map((name) => "'" + path.join(ratsPe, name).replaceAll("'", "''") + "'").join(', ');
      const metadata = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
        '@(' + paths + ') | ForEach-Object { (Get-Item -LiteralPath $_).VersionInfo.ProductName }'],
      { encoding: 'utf8', timeout: 5000, windowsHide: true });
      assert.equal(metadata.status, 0, metadata.stderr || metadata.stdout);
      assert.deepEqual(metadata.stdout.trim().split(/\r?\n/), [
        'Reverie Engine', 'Reverie Engine Terminal', 'Unrelated Fixture',
      ]);
      const engine = spawnSync(path.join(ratsPe, 'fixture-engine.exe'), { input: 'exit\n', encoding: 'utf8', timeout: 5000 });
      assert.equal(engine.status, 0, engine.stderr || engine.stdout);
      assert.match(engine.stdout, /^synthetic-rats-identity-ready\r?\n/);
    }
  } finally {
    fs.rmSync(context.workspace, { recursive: true, force: true });
  }
});

test('fails before writing when required CI variables are missing', () => {
  const env = { ...process.env };
  delete env.RUNNER_TEMP;
  delete env.GITHUB_ENV;
  const result = spawnSync(process.execPath, [script], { env, encoding: 'utf8' });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /RUNNER_TEMP and GITHUB_ENV are required/);
});
