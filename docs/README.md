# Reverie CLI 文档导航

当前源码版本为 **3.0.0-dev**。本目录以 Rust 3.0 为当前开发线；Python 2.5.5 是冻结的兼容基线。本文核对日期为 2026-12-12。文档中的“源码实现”“有限验证”“完整发布验收”分别记录，历史测试数字不自动适用于当前构建。

## 快速上手与开发

| 需要了解的内容 | 唯一主入口 |
| --- | --- |
| 项目介绍、Rust 构建与启动 | [项目首页](../README.md) |
| 开发环境、构建、测试与打包边界 | [开发指南](DEVELOPMENT.md) |
| 当前 Rust 参数和终端指令 | [CLI 命令](CLI_COMMANDS.md) |
| 配置、数据目录、迁移与备份 | [配置与存储](CONFIGURATION.md) |
| Desktop 使用与功能边界 | [桌面指南](DESKTOP_GUIDE.md) / [桌面源码入口](../ReverieCli-ui/README.md) |
| 完整 3.0 范围、验收和专项计划 | [Rust 任务导航](../tasks/rust-3.0/README.md) |

## 功能与协议

| 主题 | 指南与证据边界 |
| --- | --- |
| Context Engine 与 MemoryOS | [长文证据选段](CONTEXT_EVIDENCE.md) / [检索和记忆](CONTEXT_ENGINE_MEMORY.md) |
| Skills 与 SubAgents | [Skills](SKILLS.md) / [子代理](SUBAGENTS.md) |
| AiO、对话配置、持久化与历史验收 | [AiO 与独立对话](AIO_CONVERSATIONS.md) |
| 原生电脑工具与旧 Controller 迁移 | [Computer Use](COMPUTER_USE.md) |
| 长篇写作、连续性、质量与评测 | [Writer](writer_mode.md) / [WStyle 卡格式与指令](WSTYLE.md) |
| Provider 目录与 NVIDIA 快照 | [Provider](PROVIDER_CATALOG.md) / [历史 NVIDIA 目录](NVIDIA_CATALOG.md) |
| 权限与恢复 | [权限说明](SECURITY_PERMISSIONS.md) / [安全报告政策](../SECURITY.md) |
| RATS/RTP 客户端集成 | [协议和历史实现](RATS_RTP.md)；独立 Reverie Engine 的研发不属于本仓库 |
| 富格式回答与交互视图 | [渲染格式](RICH_ANSWER_UI.md)；完整 Rust 生命周期仍须逐项验收 |
| Harness 设计 | [历史 Python Harness](HARNESS_ENGINEERING.md) |
| 插件 | [三项官方插件与协议](../plugins/README.md) |

## 历史资料与维护

- [Python 2.5.5 文档](legacy/README.md)：旧命令、配置、构建、Python API，以及本仓库内置 Python Engine 的历史指南。
- [版本记录](changelog.md)、[Python 2.5.5 发布范围](releases/v2.5.5.md)及[当时的验证记录](releases/v2.5.5-verification.md)。下载资产以当前 Release 清单为准。
- [任务与历史证据导航](../tasks/README.md)：保留失败、未验证项、已退役运行摘录及不可恢复的证据限制。
- [本次整理清单与核对范围](DOCUMENTATION_AUDIT.md)。维护时在原主题更新；独立证据记录应带日期、来源和限制。

官方 Live2D/Cubism 已从 3.0 移除，范围决定见[修订记录](../tasks/rust-3.0/live2d-scope-removal-20261212.md)。旧资料中的原生 Cubism 计划仅是历史，不再是发布阻塞，也不计作验收通过。
