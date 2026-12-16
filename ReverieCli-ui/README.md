# Reverie Desktop

Reverie Desktop is the Electron host for the **3.0.0-dev Rust kernel**. It starts the native program with `--sdk-bridge`, verifies its identity and exchanges versioned JSONL requests/events. The [Desktop guide](../docs/DESKTOP_GUIDE.md) documents user surfaces and their migration limits; [CLI/TUI and GUI](../README.md#cli-tui-and-desktop-gui) explains the shared kernel.

## Development and packages

Use Node.js 24, npm and the pinned Rust 1.96.0 toolchain. From the repository root:

```powershell
npm ci --prefix ReverieCli-ui
npm run build:kernel --prefix ReverieCli-ui
npm run typecheck --prefix ReverieCli-ui
npm run start --prefix ReverieCli-ui
```

`build:kernel` builds Rust and stages `.kernel/reverie-rust`, native Computer Use and builtin Skills; it does not build a Python `ui-onedir` kernel. `start` rebuilds Electron/renderer and starts the app. Run `build:kernel` again when native source changes. The root Python `build.bat` is a legacy path; current commands and runtime checks are in [development](../docs/DEVELOPMENT.md).

```powershell
npm run pack --prefix ReverieCli-ui
npm run dist:win --prefix ReverieCli-ui
npm run dist:linux --prefix ReverieCli-ui
npm run dist:mac --prefix ReverieCli-ui
```

Choose the native host's command. Packaging creates candidate artifacts under `release` and the portable script's recorded destination; it does not publish them. The [package configuration](package.json) and [kernel builder](scripts/build-kernel.mjs) own the actual payload and output rules. Full platform/install/update/uninstall acceptance remains in the [Rust plan](../tasks/rust-3.0/README.md).

## Runtime and data

The host provides projects/sessions, attachments, task/approval/question controls, Git review, local previews and session-owned PTYs. Source controls and menus do not establish every migrated core action. The kernel action registry, Electron [response contract](electron/core-actions.ts) and actual program results must agree.

The shared execution pool is constructed with four slots. Its default worker idle timeout is currently 30 seconds in [worker-pool.ts](electron/worker-pool.ts); a 301-second Provider catalog TTL test is a different contract and must not be described as this worker timeout.

Development Electron state stays under `.runtime`. Portable builds resolve data beside the original executable, distinct from the unpacked application cache. The core app root, workspace `.reverie` and Electron profile contain different records; see [configuration and backup](../docs/CONFIGURATION.md) before migrating any one directory.

Run `npm test`, `npm run typecheck` and `npm run build` in this directory for source validation. Actual Electron interaction, kernel/host identity, shutdown, cold recovery, keyboard/IME/DPI and final packages require their own source-bound evidence; this README does not report those gates as passed.
