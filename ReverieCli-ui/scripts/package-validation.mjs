// Installable validation packages never infer or contact a publication target.
import { chmodSync, constants, copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build, Platform, Arch } from 'electron-builder';
import { assertPackageTarget, verifyBundledKernel } from './package-kernel.mjs';

export function isPackagePathLocal(ui, candidate) {
  const resolved = path.resolve(candidate);
  const root = [path.join(path.dirname(ui), '.runtime'), path.join(ui, 'release')]
    .find(directory => resolved === directory || resolved.startsWith(directory + path.sep));
  if (!root) return false;
  // A new output directory may be several levels below an existing junction.
  for (let current = resolved; ; current = path.dirname(current)) {
    const stat = lstatSync(current, { throwIfNoEntry: false });
    if (stat && !stat.isDirectory()) return false;
    if (current === root) return true;
  }
}

export function normalizeLinuxPayload(root) {
  const visit = (entry) => {
    const stat = lstatSync(entry);
    if (stat.isSymbolicLink()) return;
    if (stat.isDirectory()) {
      chmodSync(entry, 0o755);
      for (const child of readdirSync(entry)) visit(path.join(entry, child));
    } else if (stat.isFile()) {
      // Keep executable and special bits; shipped code/assets must be readable
      // by the installing machine's users, regardless of the build umask.
      chmodSync(entry, (stat.mode & 0o7000) | ((stat.mode & 0o111) ? 0o755 : 0o644));
    }
  };
  visit(realpathSync(root));
}

export function stageLinuxIconFile(source, output) {
  if (!lstatSync(source).isFile()) throw new Error('Linux icon must be a regular image file');
  mkdirSync(output, { recursive: true });
  const directory = mkdtempSync(path.join(output, '.linux-icon-'));
  chmodSync(directory, 0o755);
  const target = path.join(directory, path.basename(source));
  copyFileSync(source, target, constants.COPYFILE_EXCL);
  // FPM adds the icon separately from appOutDir, so afterPack's payload
  // normalization cannot reach it. Never change the checkout's source mode.
  chmodSync(target, 0o644);
  return target;
}

// @electron/get normally refreshes SHASUMS256.txt even for a cache hit. Use
// the checksums shipped with the exact locked Electron dependency offline.
export function offlineElectronDownload(ui, metadata, platform, arch) {
  const electron = path.join(ui, 'node_modules', 'electron');
  const { version } = JSON.parse(readFileSync(path.join(electron, 'package.json'), 'utf8'));
  if (version !== metadata.devDependencies.electron) throw new Error('Installed Electron version differs from the package pin');
  const filename = 'electron-v' + version + '-' + platform + '-' + arch + '.zip';
  const checksums = JSON.parse(readFileSync(path.join(electron, 'checksums.json'), 'utf8'));
  if (!/^[0-9a-f]{64}$/.test(checksums[filename])) throw new Error('Missing pinned Electron checksum: ' + filename);
  // force selects the builder's ElectronGetOptions branch, retaining checksums.
  return { force: false, checksums: { [filename]: checksums[filename] } };
}

async function main() {
  if (process.platform !== 'win32') process.umask(0o022);
  const args = process.argv.slice(2);
  const options = {};
  for (let i = 0; i < args.length; i += 2) {
    if (!['--prepackaged', '--output', '--arch', '--targets'].includes(args[i]) || !args[i + 1]) {
      throw new Error('Usage: package-validation.mjs --output PATH [--prepackaged PATH] [--arch x64|arm64] [--targets deb|AppImage|dmg|nsis]');
    }
    options[args[i]] = args[i + 1];
  }
  if (!options['--output']) throw new Error('--output is required');
  const ui = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const output = path.resolve(ui, options['--output']);
  if (!isPackagePathLocal(ui, output)) throw new Error('Keep validation output under .runtime or release');
  const architecture = options['--arch'] ?? process.arch;
  assertPackageTarget(process.platform, architecture);
  if (architecture !== process.arch) throw new Error('Package architecture must match the native host');
  const platform = process.platform === 'win32' ? Platform.WINDOWS : process.platform === 'darwin' ? Platform.MAC : Platform.LINUX;
  const names = options['--targets']?.split(',') ?? (process.platform === 'linux' ? ['AppImage', 'deb'] : process.platform === 'darwin' ? ['dmg'] : ['nsis']);
  const allowed = process.platform === 'linux' ? ['AppImage', 'deb'] : process.platform === 'darwin' ? ['dmg'] : ['nsis'];
  if (!names.length || names.some(name => !allowed.includes(name))) throw new Error('Target does not match native OS');
  const prepackaged = options['--prepackaged'] ? realpathSync(path.resolve(ui, options['--prepackaged'])) : undefined;
  if (prepackaged && !isPackagePathLocal(ui, prepackaged)) throw new Error('Prepackaged payload must remain repository-local');
  const metadata = JSON.parse(readFileSync(path.join(ui, 'package.json'), 'utf8'));
  const target = { platform: process.platform, arch: architecture, version: metadata.version };
  if (prepackaged) {
    if (output === prepackaged || output.startsWith(prepackaged + path.sep)) {
      throw new Error('Keep package output outside the prepackaged payload');
    }
    verifyBundledKernel(process.platform === 'darwin' ? path.join(prepackaged, 'Contents') : prepackaged, target);
    if (process.platform === 'linux') normalizeLinuxPayload(prepackaged);
  }
  let linuxIcon;
  if (process.platform === 'linux') {
    if (typeof metadata.build?.linux?.icon !== 'string') throw new Error('Linux packaging requires an explicit icon file');
    linuxIcon = stageLinuxIconFile(path.resolve(ui, metadata.build.linux.icon), output);
  }
  await build({ projectDir: ui, prepackaged, publish: 'never',
    targets: platform.createTarget(names, architecture === 'x64' ? Arch.x64 : Arch.arm64),
    config: { publish: null, compression: 'normal', directories: { output },
      ...(!prepackaged && process.env.ELECTRON_BUILDER_OFFLINE === 'true'
        ? { electronDownload: offlineElectronDownload(ui, metadata, process.platform, architecture) } : {}),
      ...(linuxIcon ? { linux: { icon: linuxIcon } } : {}),
      afterPack: async context => {
        const directory = process.platform === 'darwin'
          ? path.join(context.appOutDir, context.packager.appInfo.productFilename + '.app', 'Contents')
          : context.appOutDir;
        verifyBundledKernel(directory, target);
        if (context.electronPlatformName === 'linux') normalizeLinuxPayload(context.appOutDir);
      },
    },
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
