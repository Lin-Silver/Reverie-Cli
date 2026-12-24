import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const developmentOnly = new Set(['reverse-skill', 'reverse-skill.zip', 'reverse-skill-archive.json']);

export function verifyBuiltinDistribution(directory) {
  const names = fs.readdirSync(directory);
  assert(!names.some(name => developmentOnly.has(name.toLowerCase())), 'Development-only resources found in builtin_skills staging');
  const manifest = JSON.parse(fs.readFileSync(path.join(directory, 'reverie-builtin-skills.json'), 'utf8'));
  assert(Array.isArray(manifest), 'Invalid builtin skills manifest');
  for (const entry of manifest) {
    const relative = typeof entry === 'string' ? entry : entry?.archive;
    assert(typeof relative === 'string', 'Invalid builtin skills entry');
    assert(!developmentOnly.has(relative.split(/[\\/]/, 1)[0].toLowerCase()), 'Development-only resource registered in builtin skills manifest');
  }
  return manifest;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [directory] = process.argv.slice(2);
  assert(directory, 'Supply a staged builtin_skills directory');
  const manifest = verifyBuiltinDistribution(directory);
  assert(manifest.some(entry => entry === 'reverie-motion/SKILL.md'), 'Expected supported skill was not staged');
  console.log(JSON.stringify({passed:true, supportedSkillPresent:true, developmentOnlyAbsent:true}));
}
