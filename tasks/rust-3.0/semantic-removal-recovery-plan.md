# Semantic removal recovery implementation plan

> **For agentic workers:** Use `superpowers:executing-plans` in this session. Do not create agents, stage, commit, push or publish.

**Goal:** Preserve committed deactivation and make failed filesystem cleanup visible and explicitly retryable by the original manifest digest after restart. Keep the full Rust 3.0 Goal active.

**Architecture:** Persist a backward-compatible private `pending_cleanup` map in the activation record before renaming. Retain original digest, quarantine name and display metadata when rename/delete fails. Startup only reads the record; explicit removal retries validate revision, leases and managed paths before deleting. Keep mapped-runtime `pending_removal` separate.

**Tech Stack:** Rust release SDK, Node.js verifier, Windows file sharing and file attributes.

**Spec:** `tasks/rust-3.0/plan.md` sections 2.4/2.5; `UNVERIFIED.md` items 47/50/76.

## Global constraints

- Keep the full Rust 3.0 Goal active; this investigation cannot complete the overall scope.
- Preserve all prior successes, failures, inputs, dirty changes and frozen Python.
- Do not repeat completed unchanged-source builds or long benchmarks. The investigation used release `489b6a9c5576fc6d97be965f949cc5abcc0402980ea49b5fdfcf4663ff0a86e2`; build a fresh release only after the repair changes source.
- Store small fixtures and evidence in `.runtime/rust-3.0/semantic-removal-recovery-20261130`; do not copy real models.
- Maintainer approved the traceable, explicit-retry policy on 2026-11-30. Never delete automatically on restart or roll back committed deactivation.
- Keep the pending `ignore 0.4.25` dependency decision separate.

## Review focus

- Directory rename denied: distinguish committed deactivation from actual file removal.
- Recursive deletion denied: preserve the identity and content of any remaining directory.
- Restart: report persisted state without implying recovery that did not occur.
- Retry: use the current revision and original manifest identity; record errors honestly.
- Fixture faults: release only test-owned handles and record process exits; preserve all generated evidence.

## Task 1: Characterize committed removal failures

**Files:** Read `ReverieCli-rs/crates/core/src/semantic_resources.rs` and `scripts/verification/rust-semantic-removal-smoke.mjs`; create only the evidence probe and receipts under the evidence directory.

**Interfaces:** The probe calls `removeSemanticResources` with `manifestSha256`, `expectedRevision` and `confirmed: true`, and reads `getSemanticResources` before/after restarting the actual SDK process.

- [x] Reuse tiny fixtures and native handles. Read-only files did not cause deletion failure; keep that observation separate.
- [x] Characterize rename denial and real after-rename deletion denial with complete SDK receipts.
- [x] Restart and retry: rename denial remained retryable; after-rename denial left an unaddressable random directory. Evidence: `sdk-after-rename/case-X3GyAi/observations.json` under the evidence directory.

Verification: `node .runtime/rust-3.0/semantic-removal-recovery-20261130/probe.mjs <release-exe> <evidence-output>`. A completed probe establishes only the observed failure and retry behavior; any failed assertion remains failed.

## Task 2: Reconcile findings and decide the next implementation

**Files:** Update this plan, `tasks/rust-3.0/plan.md`, `UNVERIFIED.md` and the ongoing `progress.md` only with observed results.

- [x] Compare the two failure stages, restart inventory and retry results against the existing lifecycle contract.
- [x] Obtain explicit maintainer approval for traceable cleanup and user-initiated retry only.
- [x] Read back the approved contract and inspect scoped source, receipts and Git state; the overall Goal is active. Final documentation readback is recorded below.

Verification: receipt identities must match the actual executable and source; no claim of a repaired defect or full acceptance without implementation and fresh verification.

## Task 3: Implement and verify recovery

**Files:** `ReverieCli-rs/crates/core/src/semantic_resources.rs`, `ReverieCli-ui/src/ContextEngineView.tsx`, its focused test, `ReverieCli-ui/src/i18n.tsx`, the existing SDK verifier, and `scripts/verification/rust-electron-semantic-removal-{smoke.mjs,probe.cjs}`.

**Contract:** An accepted initial removal or explicit retry advances revision once. Clearing the cleanup record after successful deletion uses that same revision under the writer lock. Failed pre-commit/cancelled/stale/leased operations preserve the prior record and files. A successful delete followed by a failed final record write remains explicitly retryable when neither directory exists. Reject traversal, links and ambiguous double directories; never adopt old unmapped `removing-*` directories. Block activation/reinstallation of a digest with pending cleanup.

- [x] Add and run focused Rust RED regressions before implementation: real Windows rename denial, partial deletion without manifest, restart visibility/no automatic cleanup, cancelled/stale/leased retry, missing-directory reconciliation, path/link guards and ordinary revision semantics.
- [x] Implement the private persistent mapping and explicit retry with existing lease/commit safeguards.
- [x] Add UI RED coverage and display cleanup distinctly from kernel-restart removal; require explicit confirmation for retry.
- [x] Extend the actual SDK verifier for both post-commit failure stages, restart preservation and original-digest retry; preserve the previous five checks.
- [x] Run native regressions, core/workspace suites, fmt/Clippy, UI suites/typecheck/build and a new release build. The workspace run remains RED only at the two known Context gitfile tests; this checkbox records execution, not a green workspace.
- [x] Run the new EXE through real SDK checks and inspect the changed Electron interaction; no new packaged build was made.
- [x] Reconcile the main plan, UNVERIFIED and continuous progress with actual evidence; full Goal remains active.

## Task 4: Verify the existing terminal retry path

**Files:** Add `scripts/verification/rust-tui-semantic-removal-smoke.mjs`; retain its fixtures, raw terminal output, SQLite and receipts under `tui` in the same evidence directory. Update this record, the main plan, UNVERIFIED and the ongoing ledger after reading actual results.

**Interfaces:** Reuse the exact verified release and native Windows ConPTY through the existing node-pty/xterm dependencies. Seed only a new, tiny persisted partial-cleanup fixture. `/context status` must expose the original digest and `cleanup_pending`; `/context remove <digest>` must default to cancellation and reuse the current registry revision. No model call is needed.

- [x] Run the existing release through startup/status, cancellation with unchanged registry and remaining bytes, normal exit, a second launch, and explicit confirmation. Require revision 7 to become 8 only after confirmation, no remaining managed directories/map, no chat messages or task runs, and clean process exits.
- [x] Preserve the two terminal transcripts/screens and SQLite integrity results, compare executable/product/input hashes, run syntax and scoped whitespace checks, then reconcile the documentation. Do not rerun unchanged Rust/UI builds or call this full terminal acceptance.

Ruling: this is additional acceptance of already implemented behavior, not a new product design or implementation. Follow the existing inline/no-commit/no-cleanup constraints. Do not manufacture a RED result if existing behavior is correct; if a product defect is found, retain the failure and follow RED-to-GREEN before editing production code. The five-file original baseline and completed `verification-readback.json` remain historical; later evidence gets a separate readback.

## Task 4 verification record

The exact release passed the native Windows ConPTY check in `tui-final/case-cJ0bwl/report.json`: five checks, two normal exit-0 terminal launches, zero model requests/messages/task runs, the original conversation identity and SQLite integrity `ok`. Startup/status retained the original digest and pending bytes. Default Enter cancellation preserved the registry byte-for-byte; a fresh status response still reported revision 7. The second launch required Down+Enter confirmation, removed the tiny remaining fixture/map, and displayed empty records with revision 8 before quitting. Raw output, full screen/viewport snapshots, SQLite and the command/exit/script-hash receipt are retained. The verifier is `scripts/verification/rust-tui-semantic-removal-smoke.mjs`.

Two harness failures remain preserved: `tui` incorrectly expected initialize to create a session, and `tui-session-fixture` searched a rendered sentence split by line wrapping. The harness now explicitly creates its isolated session and waits for the existing banner/conversation/input state; no product source or timeout changed. The intermediate `tui-readiness` pass is preserved. Review then strengthened fresh-cancellation-status and final-result-delivery checks; the final run above passes those assertions. These are harness corrections and acceptance of existing behavior, not a product RED-to-GREEN claim.

TUI terminal source, the resource manager, bridge, user inputs and release remained unchanged. No Rust/UI suite, build, package or long benchmark was repeated. `tui-verification-readback.json` separately records final identities, documentation, syntax/whitespace checks, process exits and retention; the earlier `verification-readback.json` is preserved. The complete 3.0 Goal remains active.

## Tasks 1–3 verification record

The private activation record now retains `pending_cleanup` by original digest, including a validated quarantine name and display metadata. Both original-directory and partially deleted quarantine states remain addressable after restart. A final record-write failure after all files are gone is also explicitly retryable. Inventory does not delete files or clear pending records. Each accepted removal/retry advances revision once; final successful bookkeeping keeps that revision. Existing record files without this optional map remain readable. Downgrading an older executable while a nonempty new map exists has not been certified.

The GUI distinguishes “等待重试删除” from mapped-runtime “等待内核重启”, disables activation and requires “重试删除剩余资源？” confirmation. Cancel leaves the persistent record and partial files unchanged. Unknown legacy quarantine directories, traversal, links/Junctions and ambiguous double directories remain preserved and rejected rather than adopted.

All paths below are relative to `.runtime/rust-3.0/semantic-removal-recovery-20261130` unless stated otherwise.

| Check | Actual result and evidence |
| --- | --- |
| Native RED | `red-native.log`: 2 passed / 5 failed, exit 101. Eight cleanup regressions are covered by the final core run. |
| UI RED → GREEN | The initial jsdom `showModal` harness failure is preserved separately. With a test-only polyfill, `red-ui.log` has 1 failed / 1 passed; `green-ui.log` has 2 passed, exit 0. |
| Rust core | `cargo test --locked --manifest-path ReverieCli-rs/Cargo.toml -p reverie-core`: 323 passed / 3 ignored / 0 failed, exit 0. |
| Rust workspace | `cargo test --locked --workspace --manifest-path ReverieCli-rs/Cargo.toml`: exit 101; CLI 9 passed, Context 11 passed / 2 failed, then stopped. Failures are the two gitfile cases documented in UNVERIFIED 75; no tests or assertions were weakened. |
| Formatting / lint / release | `cargo fmt --all --manifest-path ReverieCli-rs/Cargo.toml -- --check`, locked workspace/all-targets Clippy with `-D warnings`, and `cargo build --locked --release --manifest-path ReverieCli-rs/Cargo.toml -p reverie-cli` each exit 0. Existing ts-rs parser messages remain in the logs. |
| Full UI | The first concurrent run had 10 failed / 652 passed / 1 skipped and one unhandled rejection. The independent `npm test` rerun kept the original workers and 15000 ms timeout: 82 files passed / 1 skipped, 662 tests passed / 1 skipped, exit 0 in 85.21 s. First-run failures remain preserved; their cause is not established by the passing rerun. |
| UI types / build | `npm run typecheck`, `npm run check:core-types`, `npm run build`: exit 0; i18n resolves 1308 translations / 86 templates. UI build `62ead7d83166fc31`. |
| Actual SDK | `green-sdk/case-jyAEQH/report.json`: 11 checks, exit 0. The previous five lease/cancellation checks and three new Windows fault groups each test failure, restart preservation and explicit original-digest retry. Revisions are 1 after committed deactivation and 2 after retry. |
| Actual Electron | `green-electron/case-0BxDL0/report.json`: cancel and confirm in two independent production Electron launches, both exit 0 with no recorded renderer errors. Native pointer input, startup preservation, cancel/refresh, restart and confirmed cleanup through the real SDK are exercised. Confirmation and removed-state screenshots were visually inspected. Revision is 7 before retry and 8 afterwards. |

Verified executable: `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`, SHA-256 `437fd00e812c922e8856e0ad0f55fa0a9f12f9b55619c7c2dda933bb27b561f7`. The release receipt records semantic source SHA-256 `0186088eef1092018bfa68affa3816191ab74d6036bdb4b80e25156a983da137`; SDK and Electron reports identify the same executable. Commands, timestamps and exit codes remain in the individual receipts. Final source/input/build/report hashes and repository/retention snapshots are in `verification-readback.json`.

Final review: scoped author self-review of registry validation, lease/commit order, revision semantics, activation guards, recovery path boundaries, GUI confirmation and verifier isolation. No independent reviewer was used, following this plan's no-agent constraint. No additional material source finding was identified in that pass; this is not an independent product sign-off.

Ruling: preserve the successful and failed evidence directories and work in the existing authorized main checkout without staging or committing — the project plan explicitly requires preserving the dirty tree and all acceptance evidence. Do not apply the generic skill's workspace-deletion/commit steps; deleting this record would destroy continuation evidence.

Scope remains local Windows file lifecycle with tiny fixtures and production UI dist plus the exact release kernel. This does not certify real ONNX health/inference, all mapped-runtime cases, full concurrency/fault matrices, a new packaged installer, other native platforms or the full 3.0 release. The dependency patch decision and checkpoint commit prerequisite remain separate; no cleanup, staging, commit, push or publication was performed. The complete Rust 3.0 Goal stays active.

## Task 5: Verify real inference and mapped-runtime recovery

**Files:** Add `scripts/verification/rust-semantic-runtime-removal-smoke.mjs`; preserve independent evidence under `.runtime/rust-3.0/semantic-runtime-removal-20261130`. Reconcile this plan, the main plan, UNVERIFIED and the continuous ledger only after actual results.

**Interfaces:** Use the unchanged verified release `437fd00e` and original Windows INT8 bundle `f87fd5c838935dfdb5ede89886d9896000aa76a4a9592d9cdb8553abeb3f7d91`. Seed a new isolated managed store using same-volume hard links after verifying every source asset; never modify the source bundle. Call actual `indexSemanticWorkspace`/hybrid retrieval and observe the mapped ORT module, then use the same confirmed removal/revision actions as Task 3.

- [x] Verify real E5/BGE CPU inference and this SDK's mapped DLL. Unload sessions and require explicit removal to leave a mapped-runtime record at revision 8, preserving files and basic retrieval.
- [x] Restart without automatic deletion. With a test-owned native no-delete-share handle on the fixture DLL, explicitly remove and verify committed deactivation plus original-digest cleanup at revision 9; release the test handle and close normally.
- [x] Restart again without automatic cleanup. Reject stale revision 8, then confirm revision 9 and require exactly revision 10, empty managed versions and cleared records. Check all three exits, SQLite integrity, unchanged session/zero messages/tasks/model requests, source bytes/link counts and executable/product/input hashes.
- [x] Read back the command/exit receipt, reports and source identities, then update the acceptance records. Reuse unchanged Rust/UI builds; retain all failures and report any product defect before a RED-to-GREEN repair.

Ruling: this adds evidence for the existing approved lifecycle contract, without a new product decision, installer, paused benchmark, general cleanup or third-party dependency change. Task 3/4 historical evidence and collectors remain untouched. Source hard links save space but are never mutated; only this new managed fixture is offered to the product's explicit removal action. Full concurrency/quality/platform gates and the overall Goal remain open.

Task 5 harness finding: the first run (`semantic-runtime-removal-20261130/case-Sizre6`, driver `driver-4240143181004f2c859eacd72538308e`) completed all three SDK exits and lifecycle stages but failed the final database check because the verifier expected a `sessions` table. Read-only inspection of the actual schema and the existing TUI verifier confirms the table is `conversations`; the database has one conversation, zero messages/task runs and integrity `ok`. Correct only the verifier's table reference, retaining the original failure, native receipts and `sqlite-diagnosis.json`. This is a harness correction, not a product fix or a passing final acceptance.

## Task 5 verification record

The corrected verifier passed all 6 checks in `semantic-runtime-removal-20261130/case-pPZ6Rh/report.json`, driven by `driver-90703b60c44a476287f219b82f725268` (command and exit receipts, exit 0). Verifier SHA-256 is `b7b7aaae0c0eee7d4accc0ca7b42b20bf60a76615198afc012111982be39faf0`; release remains `437fd00e812c922e8856e0ad0f55fa0a9f12f9b55619c7c2dda933bb27b561f7`, manifest remains `f87fd5c838935dfdb5ede89886d9896000aa76a4a9592d9cdb8553abeb3f7d91`.

Actual CPU embedding and BGE reranking returned the Chinese `saving.md` for the English progress-restoration question; result sources were `semantic` and `neural_rerank`. The SDK process module list identified the fixture's actual `runtime/onnxruntime.dll`. Model-session unloading retained the mapped library; removal persisted pending restart at revision 8 and basic retrieval still worked. A second process preserved that record; a native handle refusing delete sharing caused real `Access is denied (os error 5)` after the directory rename, leaving the original digest mapped to quarantine at revision 9. After releasing that handle, a third process still did not delete automatically. Revision 8 was rejected unchanged; explicit revision 9 cleanup removed the fixture and map at revision 10.

All three SDK processes and the native guard exited 0 with empty stderr. Three SQLite databases have integrity `ok`; the original conversation remains and messages/task_runs/model HTTP calls are zero. All original resource bytes and hard-link counts, product/input hashes and executable identity match the preflight. Only this new isolated managed fixture was removed through the explicit product API; no general cleanup or original-asset deletion occurred. Product source, frozen Python, Rust/UI builds and Task 3/4 collectors are unchanged. Separate `runtime-verification-readback.json` records this later observation without replacing historical receipts. Full matrix, product/platform gates and overall Goal remain open; no independent reviewer or formal package is claimed.
