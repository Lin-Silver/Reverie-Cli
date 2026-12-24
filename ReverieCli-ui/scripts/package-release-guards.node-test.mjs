import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const manifest = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
const packager = readFileSync(new URL('./package-validation.mjs', import.meta.url), 'utf8');

test('all platform distribution scripts use the local no-publish validation packager', () => {
  const scripts = manifest.scripts;
  assert.match(scripts['dist:win'], /package-validation\.mjs --output release --arch x64 --targets nsis/);
  assert.match(scripts['dist:win'], /build-portable\.mjs/);
  assert.match(scripts['dist:linux'], /package-validation\.mjs --output release --arch x64 --targets AppImage,deb/);
  assert.match(scripts['dist:mac'], /package-validation\.mjs --output release --targets dmg/);
  for (const name of ['dist:win', 'dist:linux', 'dist:mac']) {
    assert.doesNotMatch(scripts[name], /electron-builder --/);
  }
  assert.match(packager, /publish: 'never'/);
  assert.match(packager, /publish: null/);
});

test('the installer validation packager only accepts its native platform targets', () => {
  assert.match(packager, /process\.platform === 'linux' \? \['AppImage', 'deb'\]/);
  assert.match(packager, /process\.platform === 'darwin' \? \['dmg'\]/);
  assert.match(packager, /: \['nsis'\]/);
});
