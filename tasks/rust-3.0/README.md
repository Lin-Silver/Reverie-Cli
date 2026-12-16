# Rust 3.0 完整范围与任务导航

当前源码版本 **3.0.0-dev**；本文是导航，不创建一份竞争的完成度账本。完整范围由主计划、维护者后续明确决定和专项合同共同约束；旧时间快照不覆盖较新的同源证据。

## 主入口与范围优先级

| 文档 | 角色 |
| --- | --- |
| [2026-12-13 基础版首发范围](gamer-basic-release-scope-20261213.md) | 九个优先方向，Gamer 保留现有能力和回归，完整制作与导出留作后续目标 |
| [完整主计划](plan.md) | 产品目标、功能迁移、性能/质量和发布要求 |
| [未验证清单](UNVERIFIED.md) | 保留编号、未关闭门槛和局部通过的限制 |
| 根续接计划（仅本地记录） | 多会话正在使用的执行路线；不据旧完成描述推定新候选状态 |
| [历史进度日志](progress.md) | 日期化实现/失败/候选记录；不能将不同来源的通过拼接 |
| [Cloud 验证交接](CLOUD_VALIDATION_PROMPT.md) | 环境与校验约束；目标主机特有门槛仍需实际验证 |
| [2026-12-05 范围清单](status-inventory-20261205.md) | 工作包分组和当时接口快照；原接口数不是当前实时计数 |
| [2026-12-12 进度评估](progress-review-20261212/report.md) | 带日期的工程估计；百分比不是验收通过率或发布承诺 |
| [Live2D/Cubism 范围决定](live2d-scope-removal-20261212.md) | `REMOVED_BY_USER`，不再是 3.0 发布阻塞，也不计作通过 |

基础版 3.0.0 仍包括其它必需的 Rust 功能、Gamer 现有能力回归、后台电脑控制、正式质量/性能、四个平台/架构、真实 DPI 与同包 AiO 四路 7200 秒。已由维护者明确延期的单项按其决策执行，不能由文档整理扩大延期范围。RATS/RTP 是 CLI 既有客户端集成；独立 Reverie Engine 的研发不纳入本仓库。

## 专项合同

| 主题 | 文档 |
| --- | --- |
| GUI / TUI | [设计](gui-tui-completion-design-20261205.md)、[实施](gui-tui-completion-plan-20261205.md)、[验收](gui-tui-acceptance-20261205.md)；2026-12-12 新增[命令块 Run 必需合同](gui-tui-completion-design-20261205.md#markdown-command-run)与 MD-RUN 验收 |
| Context / MemoryOS | [完成矩阵](context-completion-20261205.md)、[继续记录](context-continuation-20261205.md)、[记忆矩阵](memoryos-completion-20261205.md)、[格式支持数据](context-support-matrix-20261205.json) |
| 后台控制 | [设计](background-computer-control-design.md)、[BG0–BG8](background-computer-control-plan.md)、[现有 Computer Use](computer-use.md) |
| Provider | [Custom Provider](custom-provider-migration-plan.md)、[NVIDIA](nvidia-migration-plan.md) |
| 数据与恢复 | [存储碰撞](storage-collision-plan.md)、[磁盘 checkpoint](checkpoint-recovery-plan.md)、[会话导出](session-export-20261129.md) |
| 插件取消/回退 | [取消](plugin-cancellation-plan.md)、[界面](plugin-cancellation-ui-plan.md)、[回退恢复](plugin-rollback-recovery-plan.md) |
| 语义资源取消/恢复 | [取消](semantic-removal-cancel-plan.md)、[恢复](semantic-removal-recovery-plan.md) |
| 询问与重启 | [生命周期](question-lifecycle-plan.md)、[AiO](aio-question-restart-plan.md) |
| 工作区监听 | [ignore/watch](context-ignore-watch-plan.md)、[linked worktree](context-linked-worktree-plan.md) |
| 浏览器 | [运行说明](browser-runtime.md)、[IDE 评估](browser-ide-assessment.md) |
| 界面调整 | [设置布局](settings-layout-plan.md)、[密度](ui-density-plan.md) |
| 原件保留 | [保留记录](runtime-retention.md)、已退役摘录（仅本地记录） |

阶段 `phase*.md`、`native-*-notes.md`、`*-ui-notes.md` 和 `continuation-YYYYMMDD.md` 保留对应时期的决策、增量及失败。它们有独有内容且仍被合同/交接引用，所以不按文件数量删除；日期和对应候选限定其结论。当前公开指南从 [docs](../../docs/README.md)进入。

## 证据阅读规则

登记的 action、编译成功、模块测试、实机交互、质量/性能和正式发布是不同状态。只对同一 source/program/host/input 的收据核销对应要求；跨来源结果单独列出。原件退役后只能引用保留下来的历史结论，不声称可以重新读回旧 EXE、截图或 SQLite。本文未触发构建、模型调用、桌面控制、Git 提交或发布。
