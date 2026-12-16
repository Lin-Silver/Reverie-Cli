# AiO saved question restart continuation

Overall Rust 3.0 Goal remains active. This batch implements the maintainer-confirmed pending-question contract; it does not establish complete AiO or Rust 3.0 acceptance.

Evidence: `.runtime/rust-3.0/aio-question-restart-20261203T085424Z/`.

## Confirmed failure and boundaries

- Actual Electron `case-FHUkAE` preserves the old mainline history, rejects the dead question ID, interrupts the old run and makes no cold-start Provider calls. Explicit Continue fails at the native AiO resume prohibition. Earlier harness/setup failures remain separate evidence.
- Both `host/context.rs::resumed_user` and `session/context.rs::begin_resumed_run` reject AiO. Existing source/user/configuration/revision and host-registration checks must remain effective when this prohibition is corrected.
- Generic Electron resume creates another isolated worktree. A continuation must retain the original managed task bytes and original incorporation base; it must not silently substitute a clean worktree.
- Scheduler-created branches require their original acceptance/runType and AiO task state/owner wrapper. Mainline evidence cannot cover that branch path.

## Execution and verification

- [x] Preserve pre-fix source snapshots and actual RED runtime evidence; verify disk space and staged paths.
- [ ] Add focused native AiO resume tests, observe RED, then make the smallest ownership-preserving native correction. Verify original user/history/configuration and one-time host registration.
- [ ] Add real Git isolation continuation tests and desktop route tests, observe RED, then preserve the registered original worktree/base while keeping new run/ref identities. Missing or mismatched recovery evidence must fail explicitly.
- [ ] Extend AiOHost with a separately tested explicit branch-resume wrapper; retain task revision, controls, original acceptance and runType. Route only the trusted IPC entry through this wrapper.
- [ ] Build the changed native/UI candidate, run affected suites and actual independent Electron pending/restart/Continue scenarios for mainline and scheduler branch. Read SQLite, HTTP, side-effect bytes, task states and identities independently.
- [ ] Record exact commands, source/program identities, failed attempts and limits; update UNVERIFIED/continuation only from observed results. Keep all external and broader acceptance gates open.

The original preparation batch authorized none of cleanup, staging, commit, push, publication, baseline/threshold changes, Defender recovery or system-security changes. The approved repository-root Plan.md now permits verified dependency-complete local commits; push/publication and all other listed restrictions remain in force.

## 2026-12-03 统一候选续验

Native AiO resume、原 worktree/base 恢复和显式 scheduler resume 已进入本机实现及测试；真实执行证据和逐次失败以 continuation-20261203.md 为当前入口。CLI d03ab05e 的同源 fmt/workspace395 passed/3ignored/Clippy/release 及受影响 SDK/TUI 通过。验收 child 的 decision事件保留 native run ID，Composer Stop 从已校验 parent owner 路由到 child，取消状态在 native parent/child/scheduler 一致。

UI0249bd18 的真实 Answer/Cancel 已分别通过12检查并独立读回；同UI Stop 的持久化和停止边界正确，但 Sidebar误显示失败，原case-GHXIby保留。结构化state优先修正后UIa276804d全套758passed/1skipped，实际Stop11检查通过；截图又发现自动验收开始推进history boundary导致回复重复，补强实际断言后case-qmZjeE得到2!==1的RED。该新显示缺陷仍在修复，最终统一候选不能提前核销；旧通过也不代表完整产品／四平台／真实模型／最终包或稳定性。
