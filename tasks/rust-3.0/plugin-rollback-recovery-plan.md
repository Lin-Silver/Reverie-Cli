# 扩展损坏版本回退恢复计划

> 按 Superpowers executing-plans 与 TDD 在当前会话执行；每步保留实际命令、退出码和失败证据。

**Goal:** 按主计划 §3.4 验证并修复当前扩展内容损坏后无法回退到已验证上一版本的问题；完整 3.0 Goal 保持 active。
**Architecture:** 复用单一激活记录、revision 锁和已有 previous 内容校验／权限批准，不重构安装或扩展格式。回退仅依赖被选择的上一版本通过完整性与批准校验；受损当前版本继续保留，禁止作为执行或下一次回退目标使用。
**Tech Stack:** 现有 Rust PluginStore、JSONL SDK、Node 独立夹具和 Windows release。
**Spec:** tasks/rust-3.0/plan.md §3.4；UNVERIFIED 29／30／78。原 control 在分派 rollbackPlugin 前先 verify 当前版本；原生、SDK 与 Electron RED 已确认回退及冷启动两处恢复阻断，现已作下述定向修复与验证。

## 边界与检查标准

- 在已有授权 main dirty tree 内工作；不暂存／提交／推送／发布、不新开代理、不改冻结 Python、不删除原证据或用户输入。
- 使用 D:\Reverie-Cli-build\3.0-u1\target；新证据仅写 .runtime/rust-3.0/plugin-rollback-recovery-20261130。低空间下不生成新 Electron 实包或恢复暂停的长期基准。
- 只修复损坏当前 package 内容阻断显式回退的根因；不绕过上一版内容、descriptor、profile 或 stale-revision 校验，不引入自动恢复政策。
- 不更改待确认的 ignore 依赖策略；已知两个 Context gitfile RED 与完整 workspace 状态如实保留。

## Review Focus

- 当前正文损坏，上一版健康：显式回退成功，revision 只 +1。
- 上一版也被篡改：拒绝回退，registry 字节不变。
- 旧 revision：拒绝且字节不变。
- 上一版执行 profile 不同：继续要求具体 profile 批准，并关闭 Hooks。
- 原任务／重启：旧 lease 保持固定正文，新任务使用恢复后的版本；重启不自动变更记录。

## Task 1: 复现与最小恢复

**Files:** core/src/plugins/store.rs、core/src/plugins/tests.rs；新 scripts/verification/rust-plugin-rollback-recovery-smoke.mjs。
**Interfaces:** 沿用 PluginStore::control(action, PluginControlRequest)、PluginLease::text 和真实 preparePlugin／activatePlugin／rollbackPlugin SDK，不更改协议或 UI。

- [x] 新增 SDK verifier，以独立目录创建两个同 profile 候选，损坏当前正文后用真实 release 请求回退，保存原始失败与事件。
- [x] 增加两项原生回归：健康 previous 恢复以及不同 previous profile 的精确批准；验证 stale／损坏目标拒绝和 lease 正文。先运行并保存 RED。
- [x] 只调整 rollback 分支的校验依赖，保留所有已有目标校验、锁及事务语义；聚焦测试与完整 core 通过。
- [x] fmt、locked Clippy 和真实 release 构建；记录新增源码与 EXE 身份。workspace 若仍因已知 Context 两项 RED 失败，保留原样，不放宽测试。
- [x] 同一新 release 运行 SDK verifier：显式回退、stale、被篡改上一版拒绝和顺序重启；运行固定版本另由原生回归核对。零模型 HTTP，registry／SQLite／正常退出读回。
- [x] 同一新 release 与当前 UI build 的三个 Electron、三个 ConPTY 产品进程断言及各自退出通过，含审阅、取消、确认、损坏目标拒绝及重启。父 Node driver 的挂起与人工终止单独保留，不能把产品进程结果称作完整 driver exit 0；详见下方诊断。硬件键盘／IME 与新实包另计。
- [x] 更新主计划、UNVERIFIED、本计划及持续台账；独立 startup-verification-readback.json 通过，4 库、1160 项基线及进程已读回。完整矩阵与完整 Goal 开放，不把当前 GUI dist 或旧实包当作新内核认证。

Ruling: 沿用已授权自主执行方式，无需为修复既有明确合同重新确认；通用 skill 的 commit／workspace 删除／新 reviewer 步骤受上面的项目边界覆盖。仅推进此定向恢复，不声称整个扩展或 3.0 完成。

## Task 2: 修复实际冷启动恢复入口

**Files:** core/src/skill_actions.rs、core/src/plugins/tests.rs；扩展现有本批 SDK／界面 verifier，产品 UI 不变。

- [x] 保存实际 Electron 启动失败和同 EXE 的 SDK 边界诊断；新增 initialize 原生回归并取得内容校验错误的 RED。
- [x] 只读 skills_state 在扩展发现失败时返回本地技能及 Plugin issue，不缓存部分执行目录；任务原严格刷新不变。扩展 7 项原生回归与完整 core 326 passed／3 ignored，fmt 和 locked workspace/all-targets Clippy exit 0。
- [x] 重新构建 release；同一新 EXE 的真实 SDK 七项检查及三个 Electron／三个 ConPTY 产品进程通过。带损坏 current 冷启动可管理，真实 runPrompt 在写入消息／task 和模型 HTTP 前被拒绝，显式恢复后技能恢复。父 driver 正常退出的限制另列，不用产品进程 exit 0 代替。
- [x] 检查截图及身份／SQLite／进程／输入，更新主计划和 UNVERIFIED；独立 collector exit 0，仅两项已说明的 verifier 漂移，无残留进程。总 Goal 保持 active。

`startup-fmt.log` 保留新增语句换行的初次格式失败，修正后 `startup-fmt-final.log` exit 0；`startup-workspace-tests.log` exit 101，仍为原两项 Context gitfile RED（11 passed／2 failed），不放宽测试或依赖策略。`startup-self-review.json` 是作者自审，不冒充独立 reviewer；最终 release 与界面结果见下一节。

## 最终产品进程证据与 driver 退出限制（2026-11-30）

- `startup-release-build-receipt.json`：release build exit 0，EXE SHA-256 `0990e6c0c11f97539d4282b0d4df8f42aaa4260ca8bd836cec52108eddf02563`，53,046,272 bytes；构建基线 1160 项。`startup-core-tests.log` 为 326 passed／3 ignored，七项扩展聚焦回归通过；fmt／locked Clippy exit 0，原 ts-rs 提示保留。
- `startup-sdk-final/case-rpACUK/report.json` 七组通过，driver exit 0，三个 SDK 均正常 exit 0、stderr 空。真正损坏 current 冷启动、只读诊断、严格 runPrompt 拒绝、精确 previous-profile 批准、stale、损坏目标拒绝、只递增一次 revision、重启和两库完整性已核对。首轮最后 SQLite 读回使用普通 Windows 长路径失败，保留 `startup-sdk/case-bCXG9i` 及只读路径诊断；仅 verifier 改用 `path.toNamespacedPath`，产品未改。
- `startup-surfaces/case-IxNPlu/report.json`：同 EXE／production UI `62ead7d83166fc31`，三个 Electron 与三个实际 ConPTY 启动均完成产品断言并各自 exit 0；GUI errors 均为空，profile 同意与操作确认分开，取消 registry 全字节不变，确认 revision 6→7 且 Hooks off，损坏目标再次回退有可见错误且不写记录。原会话、健康／损坏包字节、SQLite 完整性和零 messages／task_runs／模型 HTTP 保持。已实际查看 cancel-review、confirm-recovered、confirm-refused 截图。
- 原父 Node driver 在报告写出后因 ConPTY worker 存活而挂起，`startup-surfaces-receipt.json` 为 **exit -1**，不是正常通过。`conpty-exit-diagnosis.json` 的最小真实探针复现 MessagePort／PipeWrap／conhost 残留；采用既有 rust-tui-smoke 的 Windows 最终退出策略后，探针 exit 0 且无子进程。只修本批 verifier：成功报告移到已等待的清理之后，再结束 Windows 父 Node。未改 node_modules／产品、未放宽任何断言，也未重跑已完成的六个产品流程；修改后的完整 driver 尚无新的端到端退出收据。
- 停止前保存 `startup-surfaces-hang-before-stop.json`，核对只剩该 driver PID 27280 与三个 conhost；只终止该已确认 driver。`startup-surfaces-hang-after-stop.json` 确认这些进程已清空且原报告摘要不变。不能将这次停止称作正常 driver 退出。
- 最终独立身份、SQLite、Git、进程及空间读回写入 `startup-verification-readback.json`；完整扩展矩阵、正式包、跨平台及总 Goal 继续开放。后续最终集成验收须取得修正后 driver 的正常退出证据，不重复本批已完成阶段来替换旧失败。

## 已读回的中间结果

- 首次实际 Electron 验收 `green-surfaces/case-LzwYem` 为产品 RED、exit 1：已启用扩展 current 正文损坏后，`initialize` 通过 `skills_state` → `skill_catalog_at` → 严格 `PluginStore::leases` 失败，用户无法进入 GUI 回退页。`startup-diagnosis.json` 的同一 EXE 只读 SDK 诊断确认 initialize／listSkills 失败，listPlugins／inspectPlugin 可用，registry 字节不变，正常 exit 0。目录名 green 不代表通过，原失败不覆盖。
- 追加验收：只读状态必须能够展示扩展恢复入口及技能诊断；不可执行损坏内容、自动切换或修改激活记录。将只读技能状态的诊断展示与原有严格执行目录分开；任务执行继续强制刷新并完整校验。先取得启动回归 RED，再做最小修复并重新构建、验真实 SDK／Electron／ConPTY。

- `red-native.log`／收据记录两项产品回归 exit 101（0 passed／2 failed）；`red-sdk/case-vZlmQW` 保存旧 EXE 的真实内容校验拒绝。没有重做或覆盖 RED。
- `green-native.log`／收据为两项回归通过，exit 0。按格式检查只调整新增测试的四处排版；`fmt-final.log` exit 0。
- `core-tests.log` exit 0：325 passed／3 ignored；`clippy.log` 的 locked workspace/all-targets `-D warnings` exit 0。宏现有 ts-rs serde attribute 警告保留，不能称为无告警。
- `workspace-tests.log` exit 101：CLI 9 passed；Context 11 passed／2 failed，仍仅为待决定的两项 gitfile 回归。依赖与断言均未修改。完整 workspace 没有通过。
- `ui-tests.log` exit 0：82 test files passed／1 skipped，662 tests passed／1 skipped；typecheck 与实际 UI build exit 0，build ID `62ead7d83166fc31`。保留 canvas 的 jsdom 提示与打包 chunk 警告。
- 当前 `git diff --check` 指出既有 `continuation-20261128.md:72` 尾部空行，非本批新增；不改无关历史资料。新 EXE、SDK、GUI/TUI 及最终身份读回仍待完成，不提前核销后续条目。
