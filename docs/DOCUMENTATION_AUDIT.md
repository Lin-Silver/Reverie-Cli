# 文档整理与事实核对记录 — 2026-12-12

本次按用户要求整理 Reverie CLI 的项目说明、使用/开发指南和任务记录。当前产品为 **3.0.0-dev**，文档整理不代表 Rust 3.0.0 已通过完整验收或正式发布。

> **2026-12-22 补注（Token 统计）：** 下表所说的“未登记”是 2026-12-12 的历史快照。当前 [Rust 源码](../ReverieCli-rs/crates/core/src/lib.rs) 已登记并分派 `getTokenStatistics`（查询用量）、`exportTokenStatistics`（导出 CSV）和 `setTokenPrice`（保存模型价格）。终端的 `/statistics` 用法及命令目录边界见 [CLI 指南](CLI_COMMANDS.md#interactive-terminal)。这次更新只核对源码，不代表完整原生 SDK、TUI 或发行包已验收。

## 整理结果与入口

| 类别 | 本次处理 |
| --- | --- |
| 项目入口 | [README](../README.md)介绍当前 Rust；[中文导航](README.md)统一主题；[任务导航](../tasks/README.md)区分活动合同与历史 |
| Rust 使用/开发 | [CLI](CLI_COMMANDS.md)、[配置](CONFIGURATION.md)、[开发](DEVELOPMENT.md)、Rust/Desktop README 按当前源码重写 |
| Python 兼容 | 原命令、配置和构建长文进入 [legacy](legacy/README.md)，保留独有 API 示例及复现边界 |
| 主题合并 | 旧 Controller 并入 [Computer Use](COMPUTER_USE.md#legacy-controller)，Writer 质量并入 [Writer](writer_mode.md#quality-and-evaluation)，AiO 状态正文并入 [AiO](AIO_CONVERSATIONS.md#python-acceptance) |
| 任务记录 | 旧 Computer Use 计划/检查点合并，旧 AiO 实施计划进入 [history](../tasks/README.md) |
| 已退役运行摘录 | 原 51 份 `summary-*.md` 合并为本地归档 7 个主题（`tasks/runtime-cleanup-20261211/historical-notes/README.md`），逐份保留原文、旧文件名和 SHA-256 |
| 兼容路径 | `AIO_IMPLEMENTATION_STATUS.md` 保留简短跳转；当前交接仍引用的主计划、未验证编号和专项合同保留原路径 |
| 删除 | 实际删除 57 份被合并/替代的 Markdown；其中 51 份是退役运行摘录，6 份是重复入口或旧主题文件 |

首批盘点为 164 份 Markdown，补入插件验证和两个测试/评测 README 后，用同一口径比较为 **167 → 128 份，净减少 39 份（约 23.4%）**。其中新增 18 份是当前导航、分离的 Python 手册、合并主题和本记录；删除数量不能单独当作信息压缩比例。文档正文总字节也不是质量指标，独有证据和约束优先保留。

这一盘点包含根目录保留的 WStyle Card；它属于产品资源，未按普通指南改写。离线导航检查覆盖其余 **127 份维护文档**。

## 核对到的事实和已修正说明

| 问题 | 核对依据与改后边界 |
| --- | --- |
| 主页/中文说明仍以 Python 为当前内核 | [Cargo manifest](../ReverieCli-rs/Cargo.toml)、[Desktop package](../ReverieCli-ui/package.json)、[kernel builder](../ReverieCli-ui/scripts/build-kernel.mjs)：当前为 Rust 3.0.0-dev；Python 明确冻结 |
| Rust 与 Python 参数混写 | [native main](../ReverieCli-rs/crates/cli/src/main.rs)和 [terminal dispatch](../ReverieCli-rs/crates/cli/src/terminal/mod.rs)：分别描述 `--project/--prompt`、TUI 指令及旧 Python 语法 |
| 项目目录被描述为固定不加哈希 | [project_storage.rs](../ReverieCli-rs/crates/core/src/project_storage.rs)：核实归属、沿用旧分配、碰撞时使用摘要名称；不是全部固定一种命名 |
| 根构建脚本被当成当前 Rust 发行入口 | [build.bat](../build.bat)仍调用 Python；当前 Rust/Desktop 构建入口单独给出，未宣称根脚本已完成迁移 |
| 安全政策仍写旧默认权限 | [permissions.rs](../ReverieCli-rs/crates/core/src/permissions.rs)、[approval.rs](../ReverieCli-rs/crates/core/src/host/approval.rs)：能力等级与四种审批模式分别说明，不声称为 OS sandbox |
| 菜单、类型声明被写成完整功能 | 当前 [ACTIONS](../ReverieCli-rs/crates/core/src/lib.rs)未登记 RATS、Token 统计/价格和 `steerPrompt` 等旧公开入口；Desktop 指南标出相应迁移限制。已登记的 view/SubAgent/recovery 也不直接等于全生命周期验收 |
| Computer Use 29 项被当作 Rust 总数 | Rust schema 与 Python 历史清单分别列明；后台桌面、IME、DPI、物理输入保留完整门槛 |
| 旧正式资产数量当作今天下载状态 | [v2.5.5 API](https://api.github.com/repos/Lin-Silver/Reverie-Cli/releases/tags/v2.5.5)于本日返回 13 项；四个独立 CLI 资产缺失，移除对应直链。旧 17 项验收仍按原发布日期保留 |
| 四项官方插件、自动每 push 发布等旧说法 | [当前 workflow](../.github/workflows/build-plugins.yml)及 [plugins API](https://api.github.com/repos/Lin-Silver/Reverie-Cli/releases/tags/plugins-latest)：三项插件与 manifest；发布要求 main 上手动运行。候选上传与正式发布分别表述 |
| 原生 Cubism 仍出现在执行检查点 | [范围决定](../tasks/rust-3.0/live2d-scope-removal-20261212.md)优先，根执行检查点同步移除；旧研究/许可文字只留历史，不计作通过或阻塞 |
| Blender 测试被写成用户接受效果 | 功能测试与画面接受分别说明；历史记录保留用户对肩部拉伸的反馈，不以浏览器/OBS 检查替代自然动作和视觉质量 |

Git 远端已读回 main `c3a10b525c715c547f3ab439065b731e503cc497`、Python 归档 `fa40b1438785a850e3489979408d6c4449a24591`，与本地 HEAD 不同。旧 commit/tag 和资产摘要是历史身份，不保证旧 URL 仍可访问。本次没有 fetch、重置、迁移 Git 历史、提交、推送或发布。

## 校验与证据限制

执行离线 Node/Python 文件与锚点检查、链接检查器的 4 项 Node 测试、已有 3 项 Python 文档测试；逐份核对 51 份退役摘录原文和合并位置。检查器补齐 tasks/fixture/plugin README 覆盖，并正确区分长外层围栏中的历史 Markdown 与实际导航；`before/` 中的精确原件是数据，不作为新文档解析。

| 最终核对 | 实际结果 |
| --- | --- |
| Node 与 Python 离线导航检查 | 127 份文档、687 个本地链接/锚点，错误 0 |
| Node 检查器回归 | 4 passed，0 failed |
| Python 既有文档回归 | 3 passed，0 failed |
| 来源事实、合并原文、删除与保留边界 | 34 项检查通过；51/51 历史摘录原文保留 |
| 运行产物链接 | 单列 10 项，其中 5 项已不存在，明确保留为历史引用 |
| Git 空白检查 | 唯一报告为原有 `continuation-20261128.md` 文件末尾空行；该文件与本次整理前逐字节相同 |

运行/构建产物链接单独报告，包括已经退役的路径。它们不作为正常文档链接通过的替代品，也不会创建空文件冒充原件。当前外部资产通过 GitHub API 盘点；未重新下载运行旧程序，未执行付费模型、桌面输入或产品构建。本次不能认证所有外部资料、旧测试原件或完整产品行为；缺证据的结论保留为历史/未验证状态。

本次修改了进度评估报告中的导航链接及 Cubism 已更正提示。该报告原 `verification.json` 保持原件，里面的文本摘要对应修改前报告；本次修改前字节、变更补丁和新摘要由下述文档整理回执单独记录，不把旧验证收据重新套用到改后文本。

精确备份、每项合并/删除映射、事实核对、各命令退出码、新旧文件摘要和本次补丁保存在项目 `.runtime/docs-cleanup-20261212/`。第三方源码/许可/上游说明、内置 Skill/风格卡、评测 corpus、用户输入及其它会话的运行原件保留；它们不是普通文档清理目标。后续事实变化应更新唯一主指南及同源收据，保留原失败和未验收边界。
