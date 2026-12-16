# Development guide — Rust 3.0

Current source version: **3.0.0-dev**. Commands below run from the repository root unless stated otherwise. The pinned manifests and scripts define the build; successful commands must still be recorded against the actual source and program before reporting verification.

## Setup and native build

- Rust/Cargo **1.96.0**, pinned by [rust-toolchain.toml](../rust-toolchain.toml); Edition 2024.
- Node.js **24** and the locked npm dependencies for Desktop/Node verification.
- Platform-native build dependencies; Windows desktop PTYs may require the native `node-pty` build toolchain.

```powershell
cargo build --manifest-path ReverieCli-rs/Cargo.toml --release --locked
.\ReverieCli-rs\target\release\reverie.exe --kernel-info
.\ReverieCli-rs\target\release\reverie.exe --project .
```

The default output directory is `ReverieCli-rs/target`; honor an explicit `CARGO_TARGET_DIR`. On Unix use `reverie` without `.exe`. [Native CLI](CLI_COMMANDS.md) describes supported arguments; [configuration](CONFIGURATION.md) describes app-root selection. Isolate validation data using a project-local `REVERIE_APP_ROOT` rather than a live user profile.

## Desktop development and packages

```powershell
npm ci --prefix ReverieCli-ui
npm run build:kernel --prefix ReverieCli-ui
npm run typecheck --prefix ReverieCli-ui
npm run start --prefix ReverieCli-ui
```

[build-kernel.mjs](../ReverieCli-ui/scripts/build-kernel.mjs) builds Rust, checks kernel/protocol/version/platform identity, prepares the pinned native Computer Use resource and stages `.kernel/reverie-rust`, builtin Skills and license files. It records the actual program digest and source state. Native build resources and first-time component preparation can require network access; no API credential is needed merely to compile.

```powershell
npm run pack --prefix ReverieCli-ui
npm run dist:win --prefix ReverieCli-ui
npm run dist:linux --prefix ReverieCli-ui
npm run dist:mac --prefix ReverieCli-ui
```

Choose the command appropriate for the native host. The [package scripts](../ReverieCli-ui/package.json) produce unpacked output, Windows NSIS/portable, Linux AppImage/deb or macOS DMG. They are candidate packaging paths, not proof of four-platform product acceptance. Building renderer/main alone does not refresh the native kernel; use `build:kernel` when its source changes.

The root [build.bat](../build.bat) still invokes Python PyInstaller and an old external-kernel path before Desktop packaging. It is a **legacy Python entry point**, and this audit does not certify it as a coherent Rust 3.0 release build. Historical Python setup, optional tree-sitter/TTI dependencies and packaging details are in [Python development](legacy/python-development.md); do not combine a frozen Python kernel with current Rust Desktop scripts.

## Quality and actual runtime checks

```powershell
cargo fmt --manifest-path ReverieCli-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path ReverieCli-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path ReverieCli-rs/Cargo.toml --workspace --locked
npm run check:core-types --prefix ReverieCli-ui
npm test --prefix ReverieCli-ui
npm run typecheck --prefix ReverieCli-ui
npm run build --prefix ReverieCli-ui
```

Run affected actual-process checks against the intended executable, for example:

```powershell
node scripts/verification/rust-smoke.mjs
node scripts/verification/rust-session-smoke.mjs
node scripts/verification/rust-context-smoke.mjs
node scripts/verification/rust-run-smoke.mjs
node scripts/verification/rust-skills-smoke.mjs
node scripts/verification/rust-tui-smoke.mjs
```

Inspect each helper's arguments/environment before using an isolated target directory. Loopback fixtures verify protocol and local effects; they do not establish live provider availability, literary quality, real keyboard/IME/DPI, background desktop control, installation lifecycle or final platform performance. Do not overlap shared builds, production-data writes or native desktop interaction with another active verification session.

## Release boundary

[Test CI](../.github/workflows/test.yml) includes documentation, Desktop and Rust jobs. [Build Rust release candidates](../.github/workflows/build-core-release.yml) builds Windows x64, Linux x64, macOS arm64 and macOS x64 with read-only repository permissions, and uploads candidate artifacts. It does not create a stable GitHub Release or prove all final acceptance gates. The [complete plan](../tasks/rust-3.0/README.md) owns scope and evidence requirements.

## Documentation maintenance

```powershell
node scripts/verification/check-docs.mjs
node --test scripts/verification/check-docs.node-test.mjs
python -X utf8 scripts/verification/check_docs.py
```

The Node checker is the CI entry. The Python checker remains a compatibility command. Checks cover the first-party README entry points, `docs`, `tasks`, the plugin verification note and the two evaluation/fixture README files. They resolve local file links and Markdown heading anchors, exclude exact preimage folders and separately report local build/runtime artifacts. They do not validate external HTTP responses, prose truth or runtime behavior.

Use [docs/README.md](README.md) for navigation, [tasks/README.md](../tasks/README.md) for active/historical work and [DOCUMENTATION_AUDIT.md](DOCUMENTATION_AUDIT.md) for this consolidation's scope. Maintain one authoritative guide per topic, update incoming links before deletion, and preserve unique decisions, failures, licenses, upstream resources and test corpora. Source facts must cite their owning implementation; a historical pass needs its date, candidate and limits. New runtime evidence belongs with that run, not in a second competing “current status” manual.

### Changelog writing contract

Write [changelog.md](changelog.md) in English by default. Use one `## vX.Y.Z — date` heading per version, or `— Unreleased` for the development target. Optional `###` headings group related changes, such as Added, Fixed, Changed, Removed, Desktop or Runtime.

Each bullet is one concise sentence on one physical line, starting with an action such as `Added`, `Fixed`, `Changed`, `Improved` or `Removed`. Describe one user-relevant change; merge duplicate entries within the same version and keep historical version/date qualifications in [release-history provenance](legacy/README.md#release-history).

```markdown
## v3.0.0 — Unreleased

### Fixed

- Fixed conversation history disappearing after a model switch.
```

Keep test commands, pass counts, build hashes, acceptance reports, implementation walkthroughs and schedules in their owning task or release records. A planned feature must be explicitly labeled `Planned` under the unreleased version until implemented; documentation of a requirement does not justify an `Added` feature claim. Preserve meaningful history and incoming anchors when shortening older entries.
