# Python 2.5.5 兼容与历史文档

Python 是冻结的旧版本，不是当前 Rust 3.0 的运行内核。需要复现旧程序时使用 [Python 归档分支](https://github.com/Lin-Silver/Reverie-Cli/tree/Reverie-Cli-py)及其依赖；当前工作区的 Electron 和打包脚本已经继续迁移，不能把两条分支混装成已验证产品。

| 文档 | 范围 |
| --- | --- |
| [Python 源码入口](../../ReverieCli-py/README.md) | 安装、版本和归档边界 |
| [命令](python-cli.md) | Python 参数、交互命令和当时的目录 |
| [配置](python-configuration.md) | Python profile、插件、模型、运行设置 |
| [开发和打包](python-development.md) | 原 Python 构建、可选依赖与测试要求 |
| [Python import API](python-api.md) | 旧首页中仍有独立价值的调用示例 |
| [AiO 历史验收](../AIO_CONVERSATIONS.md#python-acceptance) | 原 Python 状态、失败和未验证项 |
| [Python Computer Use](../COMPUTER_USE.md#python-computer-use) | 原 29 项工具 schema、分发及旧 Controller 记录 |
| [内置 Python Engine](../engine/reverie_engine_user_guide.md) | 本仓库旧游戏运行时，不是独立 Engine 编辑器 |
| [旧建模流程](../engine/reverie_gamer_modeling_pipeline.md) | Python Gamer/建模集成与限制 |
| [Python Release](../releases/v2.5.5.md) | 当前可见资产与历史 17 项验收的差别 |

原始测试数字只对应其记录的程序和时间。数据格式兼容、构建成功、窗口操作和文学质量是不同结论。回到[当前文档导航](../README.md)。

<a id="release-history"></a>

## 更新日志的历史来源与日期

[Changelog](../changelog.md) 保留版本及简洁变更；本节承接原日志的来源限定。旧条目记录相应 Python 版本的行为，不是当前 Rust 功能保证。标题日期沿用原日志，未逐一确认为远端正式发布日期；标签时间可能晚于开发或文档日期，不能据此自动重写日期。

- `v2.0.4` 原日志误写 `2025-02-22`；本地 `2.0.4` 标签 `4c53b02` 与发布提交 `c459f93` 均为 `2026-02-22`，因此保留纠正后的年份。
- 最早语义版本标签 `1.2.5` 指向 `04a01bf`（2025-12-26），提交标题却为 `v1.5.2`；Changelog 将其列为未确认正式发布的标签基线，不推定功能首次加入的版本。
- `1.3.0` 标签指向 `f6652fa`（2025-12-28），提交标题为 `1.3.2`；早期提交标题不能单独证明发布编号。
- `v2.1.3` 的 2026-03-15 初始内容与 03-16 Gamer 更新属于同一版本；`v2.1.21` 的 TUI 与 Squad Search 内容同日，均保留在各自分类。
- 原核对未找到独立的 `v2.1.22`、`v2.1.23` 发布记录，因此不补写猜测条目；`latest`、`plugins-latest` 和 `iflow-proxy` 不作为新的 CLI 语义版本。
- 提交 `a6012d7` 的 `v2.3.5 — Unreleased` 是历史开发草案，其主要功能已并入 `v2.4.0` 条目；重复正文、当时的手动发布策略和失效工期预测已从简洁日志移除，不将该草案列为已发布版本。

2026-12-12 再次用本地 `git show -s --format="%H %cI %s"` 核对上述 `1.2.5`、`2.0.4`、`c459f93`、`1.3.0`、`a6012d7` 对象；这不是对全部远端 Release 或所有旧产品承诺的重新验收。1.2.5 基线内容来自 `git show 1.2.5:README.md` 的既有记录，早期宣传中的性能、24 小时持续运行和自动化质量不作为已验证保证。
