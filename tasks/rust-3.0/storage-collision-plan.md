# Project storage collision implementation plan

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制保持必需。Gamer 首发要求以后续[2026-12-13 范围决定](gamer-basic-release-scope-20261213.md)为准。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

> Execute inline with Superpowers executing-plans, systematic-debugging, test-driven-development and verification-before-completion. This is one part of the active full 3.0 Goal.

**Goal:** Preserve unambiguously owned legacy storage and isolate new colliding projects without moving or splitting historical data.

**Spec:** The maintainer-approved compatibility decision in `plan.md`, current continuation item 5: reuse clearly owned legacy directories, use a path-digest suffix only for a new colliding project, and reject mixed ownership. Unknown nonempty storage must not be silently claimed.

**Architecture:** Resolve storage before reading configuration, conversations or indexes. Serialize first claims with a native file lock in the common parent; inspect existing sidecar, conversation SQLite/legacy JSON and Rust context ownership without importing or mutating them. Reuse the current workspace identity algorithm unchanged, and share owner validation with model-source activation.

**Global constraints:** Current dirty main stays in place; no commit/push/publication. Frozen Python is reference-only. Preserve user inputs, existing history bytes, sidecars and failed evidence. No deletion. Keep evidence in `.runtime/rust-3.0/storage-collision-20261130/`. This plan does not close full product acceptance.

## Task 1: Unified collision-safe ownership and routing

Files: new `ReverieCli-rs/crates/core/src/project_storage.rs` and focused tests; scoped changes to `lib.rs`, `host.rs`, `session/defaults.rs`.

Interfaces: `resolve(parent: &Path, project: &Path) -> io::Result<PathBuf>` serves project and execution-index consumers; shared `owner(base, known)` validates both old and suffixed names for global provider freeze. `context_key_for` propagates resolver errors.

- [x] RED: kernel tests prove short sanitization and 120-character truncation collisions; stable reopen; preservation of legacy sidecar/history; unknown/mixed-owner refusal; workspace-config and execution-context separation; concurrent first claim.
- [x] Implement the resolver and route all three existing path consumers through it. Keep the existing `workspace_id` algorithm and old `project_name` unchanged.
- [x] GREEN: `cargo test --locked -p reverie-core storage_collision`; shared owner/global-freeze tests must pass for legacy and suffixed storage, including conflicts and Windows long paths.

Expected: each colliding project has exactly one stable directory; the old owner keeps the old name; the new owner has a bounded digest suffix; no unknown/mixed data is imported, overwritten or automatically split.

## Task 2: Build, process integration and evidence

- [x] Run `cargo fmt --all -- --check`, locked Clippy/workspace tests and release build with the existing D-drive target. Preserve failure output and report existing warnings separately.
- [x] Exercise the release JSONL process against two colliding projects: legacy import, persisted messages, config isolation, execution indexes, global source freeze and restart. Compare actual SQLite rows and original file bytes; include first-claim process concurrency and unknown/mixed-owner denial.
- [x] Record the new executable SHA-256, exact commands/results and changed-source hashes. Old NVIDIA/attachment results remain evidence for their old binary.
- [x] Review the scoped diff and update `plan.md`, `UNVERIFIED.md` and the persistent continuation ledger with verified boundaries and remaining work.

## Additional regression: Windows long configuration paths

The release ModelScope regression reached workspace split-provider activation after the collision fix, then failed with Windows error 3 while persisting `Providers/modelscope.json`. The directory exists and the fixture was written successfully; do not shorten paths or remove this branch from acceptance.

- [x] Reproduce atomic JSON creation/replacement past 260 characters in a focused native Windows test, preserving the RED output.
- [x] Trace the failing filesystem boundary and make the smallest fix without changing locking, backups, provider freezing or identity rules.
- [x] Rebuild and rerun the complete workspace and release process checks against the new executable identity, then reconcile all evidence below.

The new deeper evidence path also exposed the Node verifier's Windows child-process cwd boundary: the same 270-character project directory fails raw spawn with ENOENT/ENOTCONN but succeeds with `path.toNamespacedPath`. Preserve the failed case and normalize only the verifier's cwd; retain the full project path and all assertions.

## Review focus

- An already allocated suffixed directory must remain stable even if the old legacy directory is absent.
- A digest directory with foreign or inconsistent metadata must fail, never be overwritten or trigger an invented numbered alternative.
- Context-only legacy data and workspace-ID-only conversation rows must participate in ownership checks.
- A failed project switch must preserve the current kernel root/config/store.
- Native locking must arbitrate separate processes, not just a mutex inside one process.

Plan review: every approved compatibility requirement maps to Task 1 tests and Task 2 process checks. New claims are serialized; existing session/config locks remain responsible for their transactions. No additional product-policy decision is required.

## Verified Windows evidence, 2026-11-30

Evidence root: `.runtime/rust-3.0/storage-collision-20261130/`. `final-evidence-receipt-20261130.json` records readback of completed runs, current source/input hashes and fresh script syntax checks; this reconciliation did not rerun the suites. Release executable: `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`, SHA-256 `78d9e9bc412ae3bdb2b552bd7136005583b52c448fdb74567390eafeb381e2b5`.

- Storage regression: `red-compiled.log`, `red-expanded.log` and `red-review-cases.log` preserve 5/9/13 failing tests. `green-focused.log` records 13 passed. Atomic configuration regression preserves one expected failure in `atomic-long-path-red.log` and 14 passing configuration tests in `atomic-long-path-green.log`.
- `build-checks-long-path.json` records exact fmt, locked workspace/all-target Clippy with `-D warnings`, locked workspace tests and release-build commands, all exit 0. Workspace: 347 passed, 3 ignored; existing ts-rs warnings remain recorded. The six product Rust files and both original inputs still match the saved source identities.

| Release process check | Groups / HTTP | Report under `long-path-final/` |
| --- | --- | --- |
| Storage collision and restart | 7 / 7 | `storage/case-3ApRp9/report.json` |
| ModelScope freeze and failure/retry | 12 / 40 | `modelscope/case-b52Ygk/report.json` |
| NVIDIA requests and media | 16 / 24 | `nvidia/case-A9WtUf/report.json` |
| Attachments, fresh and resume | 11 / 25 | `attachments/case-5Sgyu6/report.json` |
| MCP media | 5 / 21 | `mcp-media/case-wi2PCF/report.json` |
| NVIDIA native ConPTY | 5 / not counted here | `nvidia-terminal/case-nYw1Jn/report.json` |
| Full native TUI | 19 / not counted here | `tui/case-OQ2BCx/report.json` |

All seven reports contain `passed:true` and the same release hash. The ModelScope verifier first proved its three fixture directories collided (`modelscope-fixture-red.log`), then assigned independent legacy/digest fixture owners. Its partial-freeze test retains the original one-conversation-before-failure assertion by allocating the blocked legacy directory before the digest directory, matching the production sorted scan. Intermediate count failure remains in `modelscope-fixture-green.log`; final receipt is `modelscope-fixture-ordered-green-receipt.json`. Unknown-owner denial remains a negative fixture.

The first TUI run failed while the verifier opened the 256-character SQLite path. `tui-sqlite-path-probe.json` isolates plain-path failure versus namespaced-path success on the same database. Only the verifier's SQLite path was normalized; `continuation-tui-namespaced-20261130.json` records the complete passing rerun. The original `continuation-terminal-checks-20261130.json` still records that first TUI exit 1. The bridge helper similarly normalizes child-process cwd; no acceptance path or assertion was shortened or removed.

`continuation-native-fixtures-20261130.json` separately records three native Cargo ignored tests, all exit 0: OAuth 11 groups/56 requests (`oauth/case-5tzmrJ/report.json`), LSP 8 groups with no surviving fixture processes (`lsp/case-PyfpUn/report.json`), MCP 3 transport groups (`mcp/case-3HyGl2/report.json`). These exercise actual Windows vault, stdio/HTTP/SSE and process lifecycle through local fixtures, not the release executable or external production services. The default workspace result remains 3 ignored.

Remaining boundaries: no new packaged acceptance for this release hash; the source-dist Electron functional check below is separate, and earlier Electron `1f2402e2` evidence and older packaged kernels retain their own identities. Real vendors/model quality, other OSes, full Context/extensions/markets/Cubism/Gamer, physical DPI/multiple displays, endurance and the checkpoint commit prerequisite remain open in the full plan. Frozen Python has no diff. No deletion, commit, push or publication was performed. Preserve the evidence and its original media/SQLite/VM dependencies as described in [runtime retention](runtime-retention.md). Full Goal remains active.

Reconciliation review: scoped script/document `git diff --check` returned 0; the global check still reports the existing unrelated extra EOF blank line in `continuation-20261128.md:72`. No unrelated whitespace repair was made. This is an inline self-review, not an independent review or full product sign-off.

## Subsequent Electron check on the same release

Executed the production Electron renderer/preload/main with release kernel 78d9e9bc and unchanged UI dist build 50f7524d703858d3. `electron-new-kernel-20261130.json` records exit 0; `long-path-final/electron-nvidia/case-t63RfR/report.json` contains passed:true, 6 check groups, no renderer errors and the exact release hash. Three actual loopback HTTP requests cover the authenticated catalog plus xhigh/high inference. Native pointer/keyboard/text interactions verify 12 profiles, environment reference without persisted credentials, source refresh without activation, conversation/default scope isolation, new-session inheritance, old snapshots and exactly-once SQLite user rows.

Opened nvidia-settings.png, nvidia-defaults.png and nvidia-result.png. The settings top AiOPanel and configuration scope remain unstyled; preserve that product-quality issue. `electron-new-kernel-readback-20261130.json` records fresh report/executable/build checks and the three screenshot hashes. This does not certify a packaged candidate, external NVIDIA account or model quality. No source change or repeated suite was needed for this additional native run.
