# Reverie CLI Rust workspace

The workspace version is **3.0.0-dev**, using Rust **1.96.0**, Edition 2024. The five crates are `protocol`, `core`, `context`, `platform` and `cli`. This is the current native implementation; the Python 2.5.5 branch is a frozen compatibility baseline.

Build and validation commands are maintained in the [development guide](../docs/DEVELOPMENT.md). The normal release output is `target/release/reverie` (`reverie.exe` on Windows), unless `CARGO_TARGET_DIR` overrides it. [CLI commands](../docs/CLI_COMMANDS.md), [storage](../docs/CONFIGURATION.md) and [Desktop](../ReverieCli-ui/README.md) describe the respective client boundaries.

## Source ownership

| Area | Owning source |
| --- | --- |
| Versioned UTF-8 JSONL requests, events, types and kernel identity | [protocol](crates/protocol/src/lib.rs) |
| Public action registration and dispatch | [core](crates/core/src/lib.rs) |
| Sessions, transcript, durable task and configuration state | [session](crates/core/src/session.rs), [config](crates/core/src/config.rs) |
| Native indexing, parsing and retrieval | [context](crates/context/src/lib.rs) |
| Provider transport and model requests | [provider](crates/core/src/provider.rs) |
| Terminal and headless executable parsing | [main](crates/cli/src/main.rs), [terminal](crates/cli/src/terminal/mod.rs) |
| Workspace commands and desktop/platform operations | [platform](crates/platform/src/lib.rs), [Computer Use](crates/core/src/host/computer.rs) |
| Skills and bundled resources | [skills](crates/core/src/skills.rs), [builtin resources](resources/builtin_skills) |
| Atlas, Writer and AiO workflows | [modes](crates/core/src/modes.rs) |

The SDK and TUI use this kernel, and Electron stages the same native binary. Runtime unsupported actions must be assessed through the actual dispatch/capability result. Registration, protocol types and a host UI control do not independently prove end-to-end behavior.

## Acceptance limits

Basic actual-process, loopback protocol and focused Windows verification records exist in the dated task documents. This documentation audit did not run new product builds, models or desktop interaction. [The task index](../tasks/rust-3.0/README.md) preserves complete 3.0 scope, current contracts, point-in-time reports and [unverified items](../tasks/rust-3.0/UNVERIFIED.md).

Gamer's full workflow, formal retrieval/MemoryOS quality and latency, complete model/service behavior, background computer control, unified GUI/TUI recovery, real DPI/IME, four native platform packages and final endurance/release evidence remain separate acceptance work. Official Live2D/Cubism was [removed from scope](../tasks/rust-3.0/live2d-scope-removal-20261212.md); removal is not a passed acceptance test.

First-party crates use the repository [MIT license](../LICENSE). Dependency versions are pinned in [Cargo.lock](Cargo.lock); component source notices and license files retain their own attribution. Final binary distribution needs the corresponding notices and source-bound release review.
