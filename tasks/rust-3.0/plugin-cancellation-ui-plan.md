# 插件正常取消提示 Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans inline. Preserve the current dirty tree and all evidence; no new agents, staging, commits, pushes or publication.

**Goal:** 正常完成取消后以本地化状态展示，保留可展开的原始诊断；真实失败仍显示错误。

**Architecture:** 只在 PluginsView 识别内核当前十二个完整取消诊断及已观察到的 Electron core:request 包装。controller、取消协议与 Rust 提交边界不变。既有 market-notice 和原生 details 提供展示，无新依赖或额外配置。

**Tech Stack:** React、TypeScript、Vitest／Testing Library、production Electron、Windows ConPTY、现有 Rust release。

**Spec:** 主 plan.md 的扩展生命周期与 GUI 产品质量，UNVERIFIED.md 29／30／79；plugin-cancellation-plan.md 的最终截图已记录正常取消显示红色 transport 错误。

## Global Constraints

- 完整 3.0 Goal 保持 active；checkpoint 提交前置的待答决定不变。
- 本批不改 Rust、冻结 Python、依赖、原始输入或历史证据，不打 Electron 实包，不恢复暂停的长期测评。
- 新证据保存在 `.runtime/rust-3.0/plugin-cancellation-ui-20261130`；保留旧 UI 构建与精确源码摘要。
- 当前 release 必须仍为 SHA-256 `1b3671456f54f89a3794f6d6df16eb94d5d737bb7ab95d54396ca50a9b21fd89`。
- 不执行任何额外清理；先前已批准删除被自动审批拒绝的记录保留。

## Review Focus

- 只有完整已知取消诊断可降为 status；附加清理失败、未知文本和相似子串继续 alert。
- 点击停止或收到 cancelled=true 不代表取消已结束；Promise 未结束仍保留 pending。
- 草稿、原始诊断、重试以及冷启动后的候选和 revision 保持正确。
- 中文／英文文案均由现有 i18n 提供，技术详情默认收起且可展开。
- 新 status 不能使 runtime verifier 把取消状态误判为仍在运行，也不能放宽锁、磁盘或候选断言。

## Task 1: 渲染回归与最小修复

**Files:** `ReverieCli-ui/src/PluginsView.test.tsx`、`PluginsView.tsx`、`i18n.tsx`。

- [x] 保存旧构建／产品／输入摘要，编写真实 usePlugins + PluginsView 的已知诊断、transport、英语、失败保留与重试回归。
- [x] `npm test -- src/PluginsView.test.tsx` 明确因取消仍渲染 alert 而 RED。
- [x] View 增加完整诊断匹配和 status／details；新增两个 i18n 条目。
- [x] 聚焦回归 GREEN（38 passed）；完整 `npm test`（694 passed／1 skipped）、`npm run typecheck`、`npm run check:core-types`、`npm run build` 均 exit 0。完整构建有既有的 >500 kB chunk 警告。

## Task 2: 真实产品验收与读回

**Files:** `scripts/verification/rust-electron-plugin-cancellation-probe.cjs` 与本计划／总台账。

- [x] verifier 在原生点击停止后检查本地化 status、无 alert、默认收起且可展开原始详情；以停止按钮区分 pending，不放宽既有磁盘断言。
- [x] 用既有最终 EXE 和原生 lock-holder 运行 `rust-plugin-cancellation-surfaces-smoke.mjs`；两个 Electron 和两个 ConPTY 阶段均 exit 0，完整父 driver exit 0。
- [x] 查看本批 pending／取消／详情／重试／重启截图；独立读回 1166 项源码基线、UI／EXE／输入／8 个 SQLite／Git／进程／空间。
- [x] 更新主计划、UNVERIFIED、runtime 保留说明和总台账，仅签核本批 UI 切片；总 Goal 继续 active。

## Execution Ledger

- 2026-11-30: 从上一批已核验收据续接；不重跑既有 Cargo 构建或五组完整 runtime。已读技能，按用户自主执行授权在既有工作树执行，计划的默认提交／删除 workspace／新代理步骤不适用。
- Pre-flight: Task 2 消费 Task 1 的新 status 与 UI build，故必须在 UI 构建通过后运行；无其他共享接口变更。
- 2026-11-30: 已保留 old-ui、before-fix 和 1166 项 source-baseline。最初与上一批构建基线仅本批新增测试漂移；最终 EXE／HEAD 一致、空暂存。red-ui.log 明确 26 failed／12 passed，缺少 status 导致预期失败；最小 View／两条 i18n 后 green-ui-focused.log 38 passed／0 failed。覆盖十二种完整诊断及 Electron 包装、六种真实／未知错误、英语、跨页草稿和再次停止，以及 cancelled=true 后操作仍 pending 的语义。
- Harness 记录：首次 core-types 检查默认查找 G 盘 target 的 EXE，实际已有 release 位于 D 盘 target，故收到 ENOENT；将同一检查指向现有 D 盘 target 后通过。另有一次 surfaces smoke 参数准备错误和一次 focused-test 日志路径错误；原失败收据保留，纠正后用实际 lock-holder 运行通过，没有放宽产品断言。
- 最终独立读回：`final-readback.json`；source-baseline 1166 项无缺失，测试变更已在基线的 `initialDrift` 中记录，本切片在基线之后的四项变化为 PluginsView、i18n 与两个验证脚本。1.txt／2.txt 摘要、release EXE SHA-256、Git main／HEAD、空暂存、8 个 SQLite `integrity_check=ok`、5 张截图摘要及磁盘空间时点均单独保存。

## Task 3: 失败摘要本地化（2026-11-30 续接）

**Goal:** 未完成取消、拒绝及其他插件失败保持 alert；中文／英文先显示本地化失败摘要，原始诊断仅在默认折叠且可展开的技术详情中。保留完整诊断匹配和原有控制器／内核审批协议。

**Files:** `ReverieCli-ui/src/PluginsView.tsx`、`PluginsView.test.tsx`、`i18n.tsx`；新 Electron 失败验收脚本和本台账。

- [x] 现有页面基线 38 passed；两个失败本地化测试在旧界面 RED，最小视图及 i18n 修改后 40 passed。
- [x] 初轮完整 UI 696 passed／1 skipped、typecheck 和指定已有 D 盘 release 的 core-types 检查 exit 0。
- [x] 将 alert 只绑定失败摘要，防止警报文本包含折叠诊断；回归先 RED 后 GREEN。
- [x] 新项目内目录构建生产 UI／Electron，不覆盖旧 dist；当前 Rust release SHA-256 `5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a`。
- [x] 真实 Electron 中文／英文 SHA-256 拒绝、默认收起／展开、原生点击、重试、重启及注册字节不变验证；截图检查，SQLite 读回。
- [x] 最终相关测试／完整 UI、typecheck、build、core-types、限定 diff 检查；更新主计划与 UNVERIFIED，只核销本切片。

**Ruling:** 按维护者现有自主续接授权在原脏工作树继续，不新建工作树、不提交；本项沿用已确认的错误／取消边界。原计划固定的 `1b367145` 为前一批证据，本续接验证当前 `5b6beab8` release；新收据单独保存于 `.runtime/rust-3.0/plugin-errors-ui-20261130`。当前 G 盘空间仅约 312 MiB，不复制全依赖或重打实包；生产构建置于新 UI 目录并使用指向既有 node_modules 的目录联接。未改源码／输入／旧证据的删除范围。完整 Goal active。

## Task 3 verification addendum (2026-11-30)

- The alert-boundary regression was RED with the alert role on the full notice, then GREEN after moving `role="alert"` to the localized summary span. The focused suite is 40 passed; the final full UI suite is 696 passed / 1 skipped across 82 files.
- `npm run typecheck`, `npm run check:core-types` (using the existing D-drive release target), and the scoped `git diff --check` all exit 0. The production Electron build remains in `.runtime/rust-3.0/plugin-errors-ui-20261130/ui` with build ID `5658320504049cda`; no original `dist` or `dist-electron` was overwritten.
- Final real production Electron evidence is `.runtime/rust-3.0/plugin-errors-ui-20261130/runtime-short-sqlite2/case-tRX0EK/report.json`. Four Electron phases exit 0: zh-CN/en-US failure-retry-cancel and cold restart. Each failure phase checks the real Rust SHA-256 rejection, localized folded summary, expandable exact IPC diagnostic, native pointer/keyboard input, candidate-only retry, lock-held cancellation, unchanged registry bytes, narrow layout, and no console errors. The report records the release and helper hashes and source/input identities.
- Eight screenshots were inspected from both languages, including folded and expanded details, narrow details, cancellation, and restart. SQLite integrity checks are `ok`; `messages` and `task_runs` remain zero. The verifier now retries a read-only copy at a short path with an immutable SQLite URI only when Windows refuses to open a deep backup path; original databases are not modified.
- The first hidden-window run and the first deep-path SQLite readback failure remain preserved under `runtime-first` and `runtime-visible`; they are harness evidence, not product failures. This task only closes the failure-summary UI slice. The complete Rust 3.0 Goal remains active.
