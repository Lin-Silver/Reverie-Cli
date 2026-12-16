# Electron 询问生命周期补充实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 补验普通会话和 AiO 的明确回答、取消及等待期间重启；修复已复现的询问归属问题，并实现维护者确认的正常退出恢复语义。

**Architecture:** 沿用 renderer → preload → Electron executor → Rust userInput 的现有链路。使用独立临时项目与回环模型，保留真实请求、窗口结果、SQLite、程序身份与退出码；替身模型不证明模型质量。

**Tech Stack:** React、TypeScript、Vitest、Electron、Rust、SQLite、Node.js。

**Spec:** `tasks/rust-3.0/plan.md` 第 3.5 节及 `UNVERIFIED.md` 第 31 项。

## Global Constraints

- 总 Rust 3.0 Goal 保持 active；不把本批当成完整验收。
- 保留 main 的既有未提交修改、用户输入和历史证据；不提交、推送、发布、清理或另建工作树。
- 本批新增运行输出使用 `.runtime/rust-3.0/question-lifecycle-<UTC时间>/`，已有结果不覆盖。
- 不恢复 Defender 隔离项，不调整冻结评分；Context 只读限量诊断、AiO 等待空闲再观察的决定保持有效。
- 用户已授权连续实施；技能默认提交、删除工作区及再次确认计划的步骤不适用。

## Review Focus

1. AiO 和普通会话使用相同 session ID 时，回答不能跨 assistant 归属。
2. 取消允许空回答，只取消询问；模型收到明确取消结果，不等同批准其他工具。
3. 失败提交保留问题与草稿；成功后清除对应运行的问题缓存。
4. 等待问题时退出后，旧 ID 不能被当成新问题回答；不得静默重放已经执行的工作。
5. 重启后继续的结果必须依据持久状态和实际 Provider 调用核实，不能用旧截图替代。

## Task 1: 询问归属与取消

**Files:** `ReverieCli-ui/src/App.interaction.test.tsx`、`App.tsx`、`UserQuestionPanel.tsx`；新增 `scripts/verification/rust-electron-question-{smoke.mjs,probe.cjs}`。

**Interfaces:** 消费 `user.question` 的 `project_root/session_id/run_id/assistant_id`；经现有 `resolveUserInput` 回传准确归属；不修改 Rust 协议。

- [x] 在真实 App 组件补普通/AiO 回答与取消测试，核对错误保留、成功移除及 IPC 参数。
- [x] 运行聚焦测试，保存 RED 的具体失败；用真实 Electron 复现 AiO 路由失败。
- [x] 仅修正已复现的归属字段、runtime key 和类型，重跑 GREEN。
- [x] 真实 UI 构建并运行独立 Electron 回答、取消、再提问和 Strict 分离回归。

Expected: 聚焦测试及真实运行均通过；失败证据保留，程序与 UI 构建摘要绑定。

## Task 2: pending 问题退出与冷启动

**Files:** 复用上述独立 runner/probe，新增真实 SDK 退出回归；限定修改 `ReverieCli-rs/crates/cli/src/sdk.rs`、`core/src/host.rs`、必要的 `host/questions.rs`、RunControl 初始化和聚焦测试，以及 `core/src/session.rs` 的中断收尾；按证据增量更新本计划、`plan.md`、`UNVERIFIED.md` 和续接记录。

**Interfaces:** 消费 Task 1 的实际询问与持久 run/session 身份，在第二个 Electron 进程检查同一独立项目。

**维护者确认：** 正常退出时，仍等待回答的任务标记为 `interrupted`，旧问题 ID 失效；重启不自动继续。用户点击“继续任务”后以新 ID 重新呈现原问题，回答后继续现有上下文。用户主动停止仍为 `cancelled`；已接受的回答／取消不得被退出改写。保留已完成工具结果和副作用，不重新执行先前工具。AiO 重启、异常退出和物理输入不由本批局部证据推定通过。

- [x] 第一进程停在真实 waiting_user，保存问题、运行和 SQLite 状态后正常退出。
- [x] 补真实 SDK 的正常退出／显式停止对照，保存 RED；按确认语义最小修复，验证持久状态、新旧问题 ID、显式继续及先前工具不重放。
- [x] 第二进程检查历史保真、旧 ID 拒绝、自动恢复调用与显式继续的实际行为；若合同仍有实质歧义先询问维护者。
- [ ] 检查受影响测试、类型、构建和差异；独立审查本轮增量；所有未测项继续开放。

Expected: 重启阶段提供完整进程、调用和持久状态证据；未实现或被阻塞的恢复语义明确保持未验证。

### 真实恢复链补充（2026-12-03）

真实 Electron 重启复验发现两处 SDK 直连无法覆盖的集成缺口。第一处为会话读取缺少 durable task 状态，已用 `SessionStore::page()` 的只读返回投影修复并通过原生全套验证；第二处为点击继续后，新 run 已由 Electron 预登记，`begin_resumed_run()` 却一律拒绝既有 ID。失败运行 `runtime-final/case-K0JWiD/` 保留，不作通过证据。

本轮必要增量限定于 `core/src/session/context.rs` 和 `core/src/session/context/resume_tests.rs`：

- [x] 用 queued／running 两种真实预登记状态补 RED；检查原 task revision、创建时间、原用户消息和配置版本保留。`host-resume-red*` exit 101，四项中三项在旧逻辑拒绝处失败。
- [x] 仅接管归属／配置／原请求一致且尚未 native start 的 host 预登记恢复；拒绝终态、重复启动、普通新 prompt 和其他活动任务，SQL 失败必须回滚。`native-host-resume-focused*` 四项通过；真实 Electron 恢复仍须下一步验证。
- [x] 按新源码身份重跑聚焦测试、fmt check、Clippy、workspace 测试与 release build，再跑 SDK、Electron 冷启动／显式继续和 Strict 分离回归；输出使用新名字，不覆盖旧收据。

Expected: 必须由真实 Electron 点击继续后新 ID 重问、回答完成及持久状态核对共同证明；只有原生测试通过不得关闭此集成缺口。

### 本机功能链最终读回（2026-12-03）

证据根 `.runtime/rust-3.0/question-lifecycle-20261203T061735Z/`。最终 release SHA-256 为 `64024b4a52d553a37f7ec35513285323062a314c16e04a2cfbfa217e08655da9`（53,324,800 bytes）；823 项原生输入、9 项 UI/runner 输入和 109 项 UI 构建文件均无漂移。UI build ID `43080868d040e99d`。最终 workspace 389 passed／3 ignored，fmt、locked offline all-targets Clippy、release build、UI typecheck／core-types／build 均 exit 0；UI 全套 705 passed／1 skipped。

同一 release 的 SDK shutdown `case-GuLvRl` 为 6/6，七次产品进程正常退出；基础 release smoke 6/6。Electron `runtime-host-resume/case-t8fdio/report.json` 为 7/7，四个真实进程正常退出；普通/AiO 的回答、取消及错误 owner／run／审批／重复提交拒绝通过。普通 pending 问题正常退出后旧 ID 拒绝，冷启动无自动 Provider 请求，显式点击继续后新 run／question ID 重问原题，回答后 completed。Strict 回归 `strict-regression-host-resume/case-CNzyXU/report.json` 为 11/11、errors 空。

独立只读 `final-runtime-readback.json` 复核 SQLite integrity ok：原 pending run interrupted，新 run completed；PENDING 用户消息只有一条，10 条此前历史记录逐字节保留，只把原未完成 userInput 的结果替换为新回答，再附加最终 assistant 消息。SDK 夹具已完成的命令结果和实际 `effect.txt` 均只出现一次。该读回 SHA-256 为 `57a63d7e5c41927c817d25ea158a99d6998fe213de8a1de1cc8f85cf88aa96d7`。首版读回误把未完成询问结果也要求保持不变，失败脚本与 `readback-v1-failure.json` 保留；修正为严格核对唯一获准替换，不改产品或原始运行结果。

Task 1 的本机范围已验证。Task 2 的功能／构建／运行已验证，但最后一项仍未勾选：初次独立 reviewer 发现的 owner-switch 已修复并有 RED/GREEN；随后会话状态投影和 host 预登记接管两处集成修复仅完成作者检查及上述实际回归，没有新的独立复核。AiO pending 重启、异常退出、完整 TUI/EOF、物理剪贴板／IME、真实服务质量、跨平台、DPI 与最终实包继续开放。WStyle 深 TEMP 路径失败另记 UNVERIFIED 85，不以短 TEMP 全绿宣称深路径已修复。总 Goal active；本批未删除、暂存、提交、推送或发布。
