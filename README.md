# Reverie CLI

Reverie is an AI workspace assistant with a Rust kernel, terminal interface and Electron desktop. The current source version is **3.0.0-dev**. Rust 3.0.0 is under development; a build, registered API or older Python release does not establish full product acceptance.

[中文文档与使用导航](docs/README.md) · [Development](docs/DEVELOPMENT.md) · [CLI reference](docs/CLI_COMMANDS.md) · [Configuration](docs/CONFIGURATION.md) · [Complete 3.0 plan](tasks/rust-3.0/README.md)

## Current scope

The native workspace contains `protocol`, `core`, `context`, `platform` and `cli` crates. The terminal and Desktop use the same Rust kernel; Desktop communicates through the versioned JSONL SDK bridge. The source contains workspace tools, persisted conversations, model transports, Context Engine retrieval, Skills, extensions and mode-specific workflows. Their current source boundaries and remaining acceptance are documented in the [Rust workspace guide](ReverieCli-rs/README.md) and [unverified ledger](tasks/rust-3.0/UNVERIFIED.md).

General Reverie, Atlas, Writer and AiO have native implementation paths. Gamer's complete workflow and four required works remain release work. Full background computer control, formal quality/performance, real DPI, four platform packages and the required AiO endurance run also require final candidate evidence. Official Live2D/Cubism, including native kernel integration and distribution, was removed from 3.0 scope by the maintainer; see the [scope decision](tasks/rust-3.0/live2d-scope-removal-20261212.md).

## Build and run the Rust CLI

Use the pinned Rust **1.96.0** toolchain. Run from the repository root:

```powershell
cargo build --manifest-path ReverieCli-rs/Cargo.toml --release --locked
.\ReverieCli-rs\target\release\reverie.exe --version
.\ReverieCli-rs\target\release\reverie.exe --help
.\ReverieCli-rs\target\release\reverie.exe --project .
```

On Linux/macOS the executable is `ReverieCli-rs/target/release/reverie`. A configured `CARGO_TARGET_DIR` changes the output directory. Model calls need an available configured endpoint and its required credentials. In the interactive terminal, `/model` selects a model and `/help` lists the implemented commands. See the [native command reference](docs/CLI_COMMANDS.md) before reusing Python flags.

For a single prompt:

```powershell
.\ReverieCli-rs\target\release\reverie.exe --prompt "Explain this project" --project . --no-index --json
```

Headless execution reports unresolved questions or approvals; it does not fabricate user answers. Data defaults to `.reverie` beside the executable, or the root selected by `REVERIE_APP_ROOT`. Back up the core, workspace and Desktop locations described in the [storage guide](docs/CONFIGURATION.md).

## CLI, TUI, and Desktop GUI

The native executable opens the TUI in an interactive terminal and also supplies headless, Context Engine and SDK entry points. Desktop adds project/session navigation, attachments, review and local terminal surfaces through the same kernel. GUI and terminal commands have different dispatch surfaces; a command listed in a historical Python catalog is not automatically available in either Rust client.

Use Node.js 24 and the locked desktop dependencies:

```powershell
npm ci --prefix ReverieCli-ui
npm run build:kernel --prefix ReverieCli-ui
npm run start --prefix ReverieCli-ui
```

`build:kernel` builds and stages the native kernel and its resources. [Desktop development](ReverieCli-ui/README.md) describes packages and local data. The root `build.bat` still invokes Python packaging and is a legacy entry point; use the Rust commands in the [development guide](docs/DEVELOPMENT.md) for 3.0.

## Releases and the Python archive

The [GitHub Releases page](https://github.com/Lin-Silver/Reverie-Cli/releases) distinguishes historical Python packages and plugin assets. The [Rust candidate workflow](.github/workflows/build-core-release.yml) builds four platform/architecture candidates and uploads CI artifacts; it has read-only repository permissions and does not publish a stable Rust Release. No formal Rust 3.0.0 release is asserted here.

Python 2.5.5 is the frozen compatibility baseline on [Reverie-Cli-py](https://github.com/Lin-Silver/Reverie-Cli/tree/Reverie-Cli-py). Start with its [source guide](ReverieCli-py/README.md), [historical command/configuration manuals](docs/legacy/README.md), and [release verification](docs/releases/v2.5.5-verification.md). Download availability changes: on 2026-12-12 the v2.5.5 Release listed 13 assets, with the four former standalone CLI assets absent. The [release note](docs/releases/v2.5.5.md) records that distinction from the original 17-asset verification.

## Documentation and contribution

The [documentation index](docs/README.md) separates current source guides, compatibility material and historical records. The [task index](tasks/README.md) identifies active Rust contracts and dated plans. Historical pass counts certify only their recorded source, program and environment; final acceptance requires matching current evidence.

Run the [documented checks](docs/DEVELOPMENT.md#documentation-maintenance) after changing documentation. Preserve user data, independent work and third-party provenance. First-party code is licensed under [MIT](LICENSE); bundled dependencies and optional runtimes retain their own licenses. Report vulnerabilities according to [SECURITY.md](SECURITY.md).
