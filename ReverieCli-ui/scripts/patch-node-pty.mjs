// node-pty 1.1.0 leaves its conout worker alive after the output pipe closes.
// Preserve the dependency's drain-before-terminate behavior and MIT notices.
// Upstream tracking: https://github.com/microsoft/node-pty/issues/887
import {readFileSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const original = "        this._inSocket.setEncoding('utf8');";
const replacement = `${original}
        // Reverie: a closed output pipe has drained; release both remaining resources.
        this._outSocket.once('close', function () {
            _this._inSocket.destroy();
            _this._conoutSocketWorker.dispose();
        });`;

export function patchWindowsPtyAgent(source) {
  if (source.split(replacement).length === 2) return source;
  if (source.split(original).length !== 2 || source.includes('// Reverie: a closed output pipe')) {
    throw new Error('Unexpected node-pty Windows agent; review its lifecycle before patching.');
  }
  return source.replace(original, replacement);
}

function main() {
  const ui = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const dependency = path.join(ui, 'node_modules/node-pty');
  const {version} = JSON.parse(readFileSync(path.join(dependency, 'package.json'), 'utf8'));
  if (version !== '1.1.0') throw new Error(`Review the node-pty lifecycle patch for version ${version}.`);
  const file = path.join(dependency, 'lib/windowsPtyAgent.js');
  const source = readFileSync(file, 'utf8');
  const patched = patchWindowsPtyAgent(source);
  if (source !== patched) writeFileSync(file, patched);
  console.log(`node-pty ${version}: terminal worker cleanup ${source === patched ? 'verified' : 'patched'}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) main();
