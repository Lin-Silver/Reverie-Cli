# Settings 顶部控件布局修复计划

2026-12-04 维护者新增全 UI 紧凑排版要求，后续按 [UI 紧凑排版计划](ui-density-plan.md) 统一字号、控件、行高与留白。本文件保留原设置布局及历史几何结果；旧 36／30px 按钮或 compact 字号截图不是新密度要求的完成证据。新的尺寸须在保留可读性、焦点、点击和防溢出合同下重新实测。

> 使用 Superpowers executing-plans、systematic-debugging、test-driven-development 和 verification-before-completion 在当前会话实施。

**目标：** 修复现有 AiO 面板和配置范围控件的无样式／滚动溢出问题，保持模型、作用域和 AiO 请求语义。

**依据：** `plan.md` 3.5 的“保留现有视觉体系”和完整 GUI 管理要求；`UNVERIFIED.md` 71 的已确认 Settings 产品质量缺口。

**范围：** `ReverieCli-ui/src/App.tsx` 的 SettingsView 布局，`AiOPanel.tsx` 的展示类，`styles.css` 的局部规则，以及 `scripts/verification/rust-electron-nvidia-smoke.cjs` 的真实布局回归。冻结 Python、Rust 内核和其他页面不变。

## 验收与步骤

- [x] 在现有 Electron NVIDIA 验收中加入布局检查：整页与导航不超出视口，AiO 控件可见且有卡片／按钮样式，配置范围控件有可用点击高度；设置内容滚动时导航位置稳定。先在旧 dist 上观察预期 RED，保留报告、截图和日志。
- [x] 将原有 AiO 与配置范围控件移到 SettingsView 的现有滚动区，匹配当前卡片、输入和按钮风格；不新增设置页、不改变作用域规则。
- [x] 运行 UI 完整测试、typecheck 和 build，确认 exit 0；用同一 release 内核执行 Electron 回归，检查默认和较小窗口下的布局及实际原生输入，打开截图检查。
- [x] 读回当前源码／内核／UI 身份与验收结果，更新总体计划、UNVERIFIED 和执行台账；只核销本机 Settings 缺口，不把它当完整 3.0 或实包／外部厂商验收。

## 执行边界与复核

- 当前工作树包含既有未提交的完整续接实现。本次沿用维护者指定的当前项目与现有台账，精确修改并保存改前副本，不为局部修复另建可能遗漏既有实现的工作树；没有提交、推送、发布授权。
- 维护者已明确要求自主连续执行，已有目标和修复依据足够；本计划记录执行步骤，不新增方案审批。影响产品语义的歧义仍先询问。
- 复核较小视口、内容滚动、旧会话／新默认隔离、AiO 禁用状态、主题变量继承；不启用主动观察，不运行暂停的长基准。
- 本次仅 inline self-review；不宣称独立评审或完整产品签核。全部失败证据和用户输入保留，不执行清理。

## 证据

本批目录：`.runtime/rust-3.0/settings-layout-20261130`。

- 旧 UI dist 的布局断言预期 RED（exit 1），日志及截图保留；修复后首次 GREEN 保留在 `green/case-1uCkFW`。
- UI `npm test`：81 files passed／1 skipped，660 tests passed／1 skipped；`npm run typecheck`、`npm run build` 均 exit 0，新 UI build 为 `6503e6050b932035`。已有 Canvas 与 Vite chunk-size 警告仍在，不宣称无警告。
- 读回首次 GREEN 时发现较小窗口的几何记录仍受入场动画影响，强化脚本为等待有限动画结束并检查水平边界与 scope 四边；未改产品源码或放宽断言。最终完整 Electron 复跑 `settled/case-inEbC3/report.json`：7 组／3 HTTP、exit 0；1500×960 和 1100×760 的页面四边均在视口内，按钮／scope 高度 36／30 px，滚动后导航不移位，两张截图已打开检查。
- 内核 SHA-256 仍为 `78d9e9bc412ae3bdb2b552bd7136005583b52c448fdb74567390eafeb381e2b5`；作用域隔离、显式默认、xhigh/high、旧会话、消息各一次及密钥不落盘均保留原验证。`settings-layout-readback-20261130.json` 保存当前源码／脚本／输入、内核与 UI 身份及截图摘要。
- 本批只完成 classic dark、AiO 禁用空任务状态的本机布局与既有 NVIDIA 功能回归；全部主题、长任务／记忆内容、当前实包及真实厂商质量仍未核销。inline self-review 未发现本次局部差异改变请求、配置 scope 或 AiO 回调；不是独立最终评审。未删除、提交、推送、发布，完整 Goal 保持 active。
