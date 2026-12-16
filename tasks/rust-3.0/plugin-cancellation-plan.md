# 扩展操作取消与激活提交 Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans inline; no new agents, staging, commits, pushes or publication.

**Goal:** 完成主计划 3.4／UNVERIFIED 30 的取消合同：操作在等待激活写锁或提交前已取消时，不能在解除占用后继续改变激活记录。

**Architecture:** 沿用现有独立版本目录和原子 active.json；将既有 operation cancellation 传到实际注册、激活和控制写入，在写锁等待、校验和最终提交边界检查。保留同步 PluginStore 调用的兼容入口，不增加依赖或改变协议。原子提交完成后收到停止，不回滚已提交操作或谎报取消成功。

**Tech Stack:** 现有 Rust std 文件锁、CancellationToken、SDK bridge、Node 实际进程验收。

**Spec:** `plan.md` 3.4／权限与生命周期、`UNVERIFIED.md` 29–30；延续当前自主执行授权。

## Global Constraints

- 保留 main dirty tree、冻结 Python、输入与所有历史证据；不清理其他目录，不构建 Electron 实包，不重启暂停的长期基准。
- Cargo target 继续使用 D:\Reverie-Cli-build\3.0-u1\target；证据写入项目 `.runtime/rust-3.0/plugin-cancellation-20261130`。
- 总 3.0 Goal 保持 active；checkpoint 的待答前置决定独立，不擅自更改。
- 当前只读发现是待复现假设；只有实际失败才称 RED。不用接口 cancelled=true 代替磁盘未提交和任务结束的证据。

## Review Focus

- 等锁取消必须在锁仍被占用时结束；不能只在外部解锁后返回错误。
- prepare／update 注册与 activate／控制操作均使用相同取消边界。
- 取消、stale revision、校验失败不改 active.json；原版本与原目录保留。
- 正常同 revision 并发写只能一个成功；取消后重试仍须满足精确内容与 profile 批准。
- 提交后的停止不能伪造取消或反向修改已提交记录。

## Task 1: 真实 SDK 与原生 RED

- [x] 新增独立 SDK 脚本，以外部原生进程持有 activation.lock，开始实际操作、取消、确认在解锁前结束，再读回记录与版本目录。
- [x] 覆盖 prepare／update／activate 及全部六个 control 入口；保存旧 release 身份、事件和每项结果。
- [x] 追加聚焦原生回归，验证已取消调用和最终提交点；观察预期失败后再修改产品。

## Task 2: 最小修复

- [x] 修改 core plugins/store.rs、plugins/sources.rs、host/extensions.rs 和 config.rs 的最小取消入口，只传递取消并修正等待／提交及原子替换重试边界。正常同步 atomic_json 调用仍使用不可取消的兼容入口。
- [x] 原生定向 GREEN；fmt、locked Clippy、完整 workspace tests、release build。所有失败单独保留，不能降低门槛。

## Task 3: 运行、并发与交付读回

- [x] 同一新 release 实跑全部取消场景、正常重试、两个 SDK 的同 revision 竞争、重启和无残留进程。
- [x] 复验已有扩展回退 SDK；只复验受影响链路，不重复未变 UI 构建或旧长期套件。
- [x] 作者自审、源码／EXE／输入摘要与 Git／空间读回，更新主计划、UNVERIFIED、保留说明和总台账。

## Execution Ledger

- 2026-11-30: 最终 EXE SHA-256 `1b3671456f54f89a3794f6d6df16eb94d5d737bb7ab95d54396ca50a9b21fd89`；replacement-final-build-receipts.json 的 fmt、locked Clippy、workspace、release 均 exit 0，workspace 375 passed／3 ignored／0 failed，聚焦 plugins 17 passed。final-runtime-receipts.json 五个完整 driver 均 exit 0：final-sdk 19 检查／21 正常进程、final-commit-sdk 4 检查／6 正常进程、final-rollback-sdk 7 检查、final-surfaces 两次 Electron／两次 ConPTY、final-rollback-surfaces 三次 Electron／三次 ConPTY。最后一组同时补齐历史 -1 父 driver 的正常退出证据；不改写旧收据。
- 2026-11-30: 最终两组 Electron 的十张截图逐张检查，确认取消后旧版、重试候选、重启状态、回退审阅、恢复及损坏目标拒绝。取消和拒绝仍显示原底层英文错误；该 GUI 文案问题进入后续产品质量工作，不据此声明完整 GUI 签核。限定范围作者自审见 author-review.md；1166 项基线、五组报告、SQLite、Git／进程／空间的独立读回见 final-readback.json。无独立 reviewer，不新开代理或提交；总 Goal active。
- 2026-11-30: 审查追加 Windows 实际 FILE_SHARE_DELETE 缺失的激活记录占用：原生 cancellation_during_replacement_retry_does_not_commit 在取消后仍提交（exit 101），3996f144 EXE 的 red-replacement-sdk/case-kfnDbB 两项也明确重现 stop.cancelled=true 后控制／注册继续落盘（driver exit 1）。Ruling: 最终提交点必须覆盖 atomic_json 的每次 persist 重试，而非仅进入 atomic_json 前；新增 crate 内 cancellable 入口，原同步 API 仍传 false，成功 persist 后立即返回，不反向撤回。
- 2026-11-30: 3996f144 的 green-surfaces-retry/case-Cp4Qvj 完整 driver exit 0，两个 Electron／两个 ConPTY 均正常退出，等锁取消 115／61 ms，正常重试及重启通过。首张重启截图捕获了导航前 compositor 帧；仅在 capture 前同步两个 animation frame，独立 electron-restart-paint 的再次启动 exit 0，截图确认 2.0.0 候选，旧截图保留。green-rollback-surfaces/case-kovQk4 三个 Electron／三个 ConPTY 和完整父 driver 均 exit 0，0 模型 HTTP；这是 3996f144 的中间二进制结果，新增提交重试修复后须用最终 EXE 复验受影响链路。
- 2026-11-30: Surface harness Ruling: green-surfaces/case-RYH9Yk 的 Electron 等锁取消已结束且磁盘无变更，但正常重试后的候选数量断言错误；store.state 明确排除 active，故两个注册版本应显示一个 2.0.0 非 active 候选。仅修脚本断言并增加重启 UI 读回；保留该次 exit 1 与证据，不放宽磁盘版本数、current 或 revision 门槛。
- 2026-11-30: 旧 abf530d9 EXE 的 red-sdk-events/case-RMLrzq 明确复现全部九个入口取消后仍等锁、解锁后提交；driver exit 1。首次 red-sdk 仅为事件层级读取错误，单独保留，不算产品 RED。原生 red-native 编译成功，activation/removal 两项预期失败、preparation 一项通过；该通过不证明最终注册边界正确。
- Task 2: Ruling: 注册会在写入 active.json 之前发布版本目录；采用同一写锁覆盖发布与提交，并在提交前取消/失败时仅将本次新发布目录返回 staging，避免取消后留下未注册版本。已存在的版本目录不撤回；提交成功后不再检查取消或回滚。
- 2026-11-30: 最小传递修复后 green-native-initial 三项通过。另加两个最终提交测试，暂时禁用最终取消检查形成 mutation RED：red-commit-guard-valid-fixture 两项均因取消仍提交失败；首次 red-commit-guard 中注册夹具缺少组件声明的错误独立保留。最终检查已恢复，待完整 GREEN。首次 cargo fmt 未指定 --all，虚拟 workspace 提示 Failed to find targets；后续使用 --all，不将该失败算通过。
- 2026-11-30: 新发现 store.change 使用不可取消的阻塞锁；host 的控制分支未传 CancellationToken，prepare 的最终 persist 同样缺少令牌。先复现，尚未修改产品。
- Ruling: 用户已要求自主完成既有合同；本次是原扩展生命周期的缺陷复现与修复，不新增产品设计或恢复策略。通用 skill 的新增提交／清理／代理步骤受项目明确边界覆盖。
