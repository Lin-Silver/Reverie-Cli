# Context Engine completion and acceptance plan — 2026-12-05

> **For agentic workers:** Use `superpowers:executing-plans` in this session. Preserve all existing changes and evidence. Do not commit, push, tag, publish, stop another task, or change frozen inputs.

**Goal:** Complete and verify the already confirmed Rust 3.0.0 Context scope (P09–P11 and the Context portion of P12), with implementation and acceptance reported separately.

**Architecture:** Retain the current Rust Context index, self-developed Git metadata adapter, local E5/BGE inference, transactional semantic generations, and explicit resource lifecycle. Fill missing contracts through focused vertical slices. Keep the general session lifecycle, Provider transports, and UI presentation with their respective owners.

**Tech stack:** Rust 1.96, locked Cargo dependencies, SQLite/FTS5, Tree-sitter, FastEmbed/ORT 1.31.0, HNSW, Node verification drivers, Windows native processes.

**Spec:** This chat's 2026-12-05 Context assignment; `phase0B.md`, the frozen Python baselines, `status-inventory-20261205.md` P09–P12, and applicable later maintainer decisions.

## Global constraints

- Initial main HEAD: `d3bfcd1983572b29fc43f2b49ae35c310bd760da`. Dirty/untracked code is part of the starting state; HEAD alone does not identify it.
- Read-only Python source: `070fa25b07692c90c56a6b00a9a969ff2abb7804`. Product functionality must remain native Rust.
- Keep the 48 questions × 30 trials, original corpus, scorer, 72-line evidence cap, 12,000-token Unicode-character estimator, exact quality thresholds, and original performance gates.
- Four native platforms remain required. Windows evidence cannot certify Linux or either Mac.
- Keep raw project memory separate from derived indexes, session history and AiO memory. Real user stores must not be migrated implicitly during inspection.
- Keep committed resource deactivation, pending_removal, pending_cleanup, manifest identity, explicit retry, and startup read-only behavior.
- User explicitly authorized coordination with all three peer chats. Messages were delivered on 2026-12-05; the core owner confirmed function-level ownership below.
- Evidence root: `.runtime/rust-3.0/context-completion-20261205T124048Z`. Isolated build/projection root: `.runtime/ctx-1205`. These are this chat's paths; preserve other tasks' outputs.

## Initial verified baseline

- Windows reference hardware matches: AMD Ryzen 5 5600X, 6 physical / 12 logical cores, 25,653,493,760 bytes RAM. G: had 170,640,510,976 bytes free at initial observation.
- At initial observation GUI/TUI chat `01a245fb-b850-7e51-b41e-3960f64abcbb`, core/SDK chat `01a2460d-544a-7810-b2ae-3cd1c14351c0` and Provider chat `01a24629-f801-7143-a5a7-9ab3559e36d5` were active. Authorized coordination was subsequently sent; core uses `.runtime/kst-1205/w` plus its own target. Modes and extensions ownership was also explicitly coordinated.
- Existing dirty Context work includes `context/src/scan.rs`, untracked `scan/git.rs`, `core/src/context_watch.rs`, `semantic_resources.rs`, `host/context.rs`, `session/context.rs`, and `cli/src/terminal/context.rs`.
- `host/catalog.rs` advertises only symbol/file/search/dependencies/outline/explore/task. Frozen Python advertises those plus memory/lsp.
- `host.rs` dispatches codebase-retrieval, codebase_retrieval, retrieve_codebase and repo_context to native lookup. This proves alias dispatch exists, not that every advertised option works.
- `context/src/inspect.rs` task/explore explicitly report history and memory unavailable. The public include_history/include_memory fields are not used there.
- `core/src/lsp.rs` already declares workspace_symbols/document_symbols/definitions/diagnostics/status. Its presence does not prove main-tool reachability.
- Current historical reports are limited to their original source, binary and environment. Their failures remain evidence; no old pass is promoted to this candidate.

## Acceptance matrix (implementation and acceptance are independent)

| ID / dimension | Requirement / source | Frozen Python behavior | Current evidence / gap | Owner and dependency | Verification / candidate |
|---|---|---|---|---|---|
| A01 functionality | Git scan, identities, metadata replacement, root boundaries; P09.3 | Frozen scan plus intentional Rust Git-standard difference | Custom gitfile/commondir adapter and prior Windows receipts exist; current-source edge matrix not yet accepted | Context | Native scanner + actual Git/SDK watcher, independent SQLite/restart |
| A02 functionality | Full declared language/config/doc/novel/game structures; P09.1 | Frozen parsers and original corpus | Native grammar list and extension list exist; construct coverage inventory pending | Context | Per-format construct/reference/body/hash fixtures + actual CLI |
| A03 functionality | Queries, dependencies, hints, complete budget; P09.2 | 9 query types, bounded task assembly | Seven structural types exist; task dependencies/history/memory/complete assembled budget require tracing | Context; shared tool dispatch | Focused regression, CLI, JSONL SDK, real model tool HTTP |
| A04 functionality | Project memory, history, instruction discovery; P09.2 / memory doc | Remember/recall/answer/correct/conflicts/status, persistent metadata, bounded injection | Ordinary Rust project memory and history not yet demonstrated; AiO does not certify them | Context; core request hook | Frozen-format copies, import/backup, correction/deletion, second-process readback and actual request |
| A05 functionality | LSP trust/version/cancellation; frozen tool | 5 lsp_action values | Native runtime exists; main-tool schema and dispatch missing | Context adapter; core LSP infrastructure | Trusted local fixture through public tool, unavailable/error/cancel/version cases |
| B01 public contracts | 14 listed Context SDK actions plus compact/usage lifecycle | Frozen SDK declarations + actual Python behavior | Native action/job entrypoints found; each payload/event/error/cancel/ownership path needs audit | Context; core owns compact/lifecycle | Actual JSONL action matrix, final generated type and consumer check |
| B02 callers | CLI/TUI/Electron/Agent and applicable modes | Frozen actual callers | Native CLI and terminal resource commands exist; per-caller availability not accepted | Context contracts; UI/core owners | Independent instance/ports/output, actual interactions and request capture |
| C01 process/integration | Snapshot/watcher/concurrency/cancel/recovery; P09.4–5 | Frozen storage/watch contracts | Prior local slice receipts exist; current full failure matrix remains open | Context | Real file changes, second process, restart, fault injection and lifecycle readback |
| C02 semantics | Actual CPU E5/BGE, pinned model/tokenizer/ORT, GPU fallback; P10 | Fixed semantic contract | Local inference implementation and real historical receipts exist; new candidate not accepted | Context | Actual local sessions/inference, device failures and resource digests |
| C03 resources | Install/import/verify/activate/rollback/disable/remove/warm/unload; P10.1–2 | Confirmed Rust lifecycle decisions | Explicit cleanup recovery implemented historically; complete current matrix open | Context; UI owns presentation | Cross-process leases, real DLL mapping, native faults, restart and explicit retry |
| D01 formal quality | Full 1,588-file corpus, 48×30, Recall and observed nDCG; P11.1–3 | Frozen JSON complete precision | Historical corpus missing-file blocker must be rechecked; 50%/27.3438% is diagnostic only | Context; missing-file restoration requires user | Hash every file; frozen scorer on actual product return, raw outputs and domains |
| D02 quantization/ANN | Default general INT8 versus FP32 and exact-versus-HNSW; P11.4–5 | Pinned E5/BGE resources | N04 alone showed ANN loss; no global acceptance follows | Context | Fixed full workload and same-snapshot exact comparison; no answer-specific tuning |
| E01 formal performance | Full indexes and 16-question batches, cold/warm ×30; P12.1–3/5 | Final pure-Python 2.5.5 bound baselines | Hardware verified; active Cargo means current load is unsuitable for formal measurements | Context; quiet window with peer tasks | Uninstrumented release wall time, fixed work/output/cache, phase diagnostics separately |
| E02 joint performance | Startup/idle process tree/package/no-index startup; P12.4 | Bound desktop and package baseline | Joint acceptance remains open | Core + GUI/TUI + Context | Same integrated candidate; do not close entire P12 from this chat |
| F01 platforms/distribution | Win x64/Linux x64/macOS arm64/x64 and resource provenance; P10.3–5 | Four-platform obligation | This host is Windows. Fixed Intel ORT source/build/ABI/inference and native devices need current evidence | Context + main platform owner | Official source/dependency/license/hash/signature evidence and real native inference per platform |

## Shared write and resource arrangement

- Context-owned source: `crates/context/**`, `core/src/context_jobs.rs`, `context_watch.rs`, `semantic_resources.rs`; inspect existing deltas before each edit.
- MemoryOS is a separate complete work package led and accepted by this chat, per the user's supplemental instruction. The native base was frozen, independently read back and transferred; this chat is its sole subsequent writer. v1, event-readback, v2 and v3 immutable deltas are integrated into main. Core registers the module and uniquely integrates shared Host hooks. Full behavior/wiring/acceptance inventory is in `memoryos-completion-20261205.md`.
- Shared ownership confirmed by the core chat: it alone writes `host.rs`, `host/catalog.rs`, `host/context.rs`, `session/context.rs` general hooks/lifecycle. This chat supplies independent `host/retrieval.rs`, tests and exact hook deltas. Core integrates the codebase branch/module, tool definitions and actual request-refresh hooks. General compact/handoff/frequency/usage remains with core.
- GUI/TUI files remain with their active owner. Deliver required fields and behavior, then validate an independent candidate without taking their window/focus/output.
- No borrowed target, Electron instance, port, resource deletion, user-store mutation, security changes, or automatic package publication.

## Review focus

- A complete response can exceed the budget even when individual bodies fit.
- Deleted/renamed/replaced source and old semantic generations must never become current evidence.
- LSP and stored memory are data with explicit provenance and trust, not privileged instructions.
- A committed deactivation must survive subsequent cleanup failure and process restart.
- Corpus/platform/load blockers must remain visible while independent implementation continues.

## Implementation sequence with verification

1. [ ] **Baseline and scope identity.** Preserve current source/dependency hashes, initial diff, required contract inputs, script identities, corpus integrity and available platform/resource evidence. Result: reproducible baseline and precise blockers.
2. [ ] **Structural/query identity slice.** Initial document regression is 0/3 RED → 3/3 GREEN in the isolated projection (section body/parent/fences, RST/chapters/restart, exact Unicode anchors/stale source). Full suite, safe main integration and actual process checks remain open. Repair declared flags, evidence selection and complete assembly budget; verify native tests, release CLI/SDK and source freshness after actual edits/restart.
3. [ ] **Memory/history/instructions slice.** Read frozen format/tool/request behavior; resolve any persistence/retention decision; implement compatible native storage and public tool/request hooks; verify import backups, scoped correction/delete/expiry and second-process actual model injection.
4. [ ] **LSP slice.** Reuse trusted native runtime; expose the five frozen main-tool actions without changing trust or auto-install semantics; verify all actions, stale/version/error/cancel behavior through actual Agent calls.
5. [ ] **Semantic/resources slice.** Audit manifests, actual local inference and generation identity, lifecycle/concurrency faults and all public actions; repair with focused RED→GREEN; verify actual resource mappings and restart readback.
6. [ ] **Index/watch/recovery slice.** Complete current-source scanner/parser/graph/watch/concurrency and fault matrix, reusing unchanged historical evidence only within its proven identity.
7. [ ] **Formal quality/ANN/quantization.** Only with full corpus integrity, capture 48×30 actual product outputs, frozen Recall/nDCG, ANN exact comparison and INT8/FP32 quality/cost; preserve any failure and reverify full quality after optimization.
8. [ ] **Formal performance.** Obtain controlled idle window, fixed input/outputs/cache and release identity; run cold/warm ×30 full indexes and 16-query batches plus CPU semantic N=16 p95; join startup/memory/package metrics with owners.
9. [ ] **Final integrated candidate/platform receipt.** Run appropriate fmt check, locked Clippy/tests/release build and actual CLI/SDK/model/TUI/Electron checks; record all four native platforms, ORT source/ABI/inference and distribution limitations. Close only criteria with applicable evidence.

The ledger in the evidence root records actual commands, failures, repairs, receipts and the next unfinished slice. No percentage or acceptance completion is asserted by this plan.

## Current verified slices (implementation is not whole-package acceptance)

- Documents: native RED→GREEN, full Context 28/28 and release workspace build; Windows CLI/SDK/Agent/two aliases/SQLite/restart/edit readback on EXE `BFDC147E3AEF157E73C5D571974651D70A86583DCF0F084346E990F5D8B6EC22`. Basic22, linked15 and ignore-watch19 process checks also passed on that candidate.
- Complete output budget: `bounded_output` counts full serialized JSON by Unicode characters/4, exact deduplication and stable order; 4/4 focused tests. Main helper integrated; shared Host and CLI hooks require final binary verification.
- Real CPU semantic smoke: E5/BGE inference, HNSW/hybrid/restart/stale/deleted evidence passed 7 checks on the documents candidate. This is not formal quality, performance, ANN/exact or INT8/FP32 acceptance.
- MemoryOS v3: 37/37 focused actual product-source native tests, 0 ignored and no source drift; facade, store, events, deterministic extraction, retrieval, assembly, feedback, conservative imports, CAS confirmation and execution-root checks are implemented. Immutable manifests preserve the main pre/post SHA chain. Core Host integration is ongoing. The real Agent verifier `rust-memoryos-smoke.mjs` correctly fails on the old candidate's missing memory tools; no Host completion is asserted.
- LSP authorization: user approved project/config/executable identity grants. Actual workspace release authorization tests passed 3/3 after a recorded approval-reuse RED. Runtime revalidation, public main-tool wiring and process/UI acceptance remain open. New authorization source is still private pending that integration contract.

## Corpus authorization and current result

Initial audit found exactly the original missing 68,771-byte `框架漏洞.md`, with all other 1,587 entries matching. The user then explicitly authorized restoration of only the fixed original bytes into this task's isolated corpus. Git blob `b72001015309d3ff869edbdf441245616169d570` matched SHA-256 `27c4743dc671f2ae9441d87f809a64f8978cfdaeeaa940f632c23937160f1c3c` before writing. New corpus final readback matched 1,588/1,588 entries (`corpus-restoration.json`). The old C: corpus and the main checkout's missing resource were not changed. Security settings were not changed. This resolves this isolated corpus's integrity prerequisite only; no formal quality/performance pass is implied.

## Current receipts through Memory02

- Memory v4 nested delivery, v5 existing-only store, and v6 current injection are integrated by immutable source manifests; focused native product-source suite progressed to 40 passed, 0 failed, 0 ignored, with input_drift=[]. These are implementation/underlying-case receipts, not the entire MemoryOS acceptance.
- Memory v6 first delivery stopped after one source write because the backup helper flattened two assembler basenames. Failure and partial write were preserved, then exact before/after SHAs verified; only memory-v6-current-injection-retry/source-manifest.json (SHA 1e764aa103434a21f41133c20506d442a9c3f11cec5293e0c9a87328a440e654) is the complete two-path handoff.
- Memory01 actual product RED is retained: superseded evidence reappeared via the recent-tool-results block. v6 excludes old MemoryOS/evolution/codebase retrieval packages from that extra retrieval projection while preserving durable raw history and normal file-operation tail.
- Independent Memory02 actual process GREEN: .runtime/rust-3.0/context-completion-20261205T124048Z/memory-process-v2-independent/case-jz70ih/report.json; EXE SHA 04af374e2fa29419f83abd1e1d70bd5d64dfd4f1c75f8a8d502957ca15ea15ad; script SHA 281377872fa88127300c8d41303532ec12dabb588c7cf6197f2210b0b90f6a17; 6 checks, 23 captured loopback Provider requests and three native processes exit0. Confirms event-to-consolidation, next-request correction/deletion, raw-history preservation, source/version, session/project scope, sanitized/duplicate-free SQLite and second-process restart for this fixed Host slice only.
- LSP v1 authorization (manifest 37eb078c2950f95b36578908e464c32a290540f1efc3b8b302106f1293f1295c) and retrieval v1 memory/LSP adapter (ae79429b6abaad8257de3951d85a34582ee28592251189e81eb4f83255b5da78) are main-integrated independent leaves. Core uniquely registers/routes shared hooks. Authorization release tests 4/4; retrieval integration 4/4 with no source drift. Actual public LSP lifecycle/UI remains open.
- JSON/glTF structural object/key/array spans and syntax status are main-integrated in configurations-v1-json (manifest 73ba7ed8d9f4770815158de2301c73346be9d61d1e02b2f15ca0371f2b6e85f3), analysis_version 3 to 4, database schema unchanged. New tests RED 0/2 to GREEN 2/2; full Context suite 34 passed, 0 ignored. Broad inventory drift was only core/tests/assembler.rs; exact Context/protocol/lock inputs were independently matched. Arrays remain opaque as the frozen parser; full game schema/remaining formats are not certified.
- Open: MemoryIndexer layout decision, complete legacy/fault/process matrices, actual final main union and all callers, formal quality/ANN/quantization, controlled performance and other three native platforms. Nothing here closes P12 or authorizes publication.
