# Rust 3.0 configuration and storage

核对日期：2026-12-12。当前解析器为 [config.rs](../ReverieCli-rs/crates/core/src/config.rs)、[project_storage.rs](../ReverieCli-rs/crates/core/src/project_storage.rs) 和 [kernel 初始化](../ReverieCli-rs/crates/core/src/lib.rs)。旧 Python 详细字段、无哈希目录及其自动迁移规则见 [Python 配置](legacy/python-configuration.md)，不应套用于全部 Rust 行为。

## Core data roots

Rust 独立程序优先读取 `REVERIE_APP_ROOT`，否则使用当前可执行文件的父目录。开发版默认不是旧 Python 固定的仓库 `dist/`。Electron 启动核心时显式传入其选定的 app root；见 [core-bridge.ts](../ReverieCli-ui/electron/core-bridge.ts) 与 [runtime-paths.ts](../ReverieCli-ui/electron/runtime-paths.ts)。

```text
<app_root>/.reverie/
  config.json
  Providers/                        # provider profiles beside their owning config
  projects/<resolved-project-key>/
    project_metadata.json
    config.json                     # workspace profile when explicitly enabled
    conversations.sqlite3
    context/rust-3.0.sqlite3         # Rust structural index
    memory/rust-3.0.sqlite3          # project MemoryOS
    indexes/rust-history-3.0.sqlite3 # derived session history, when explicitly built
  aio/                              # assistant scope
  resources/semantic/               # semantic resource store
  security/approval-grants.sqlite3
```

目录按实际使用创建；这不是要求手动建立所有文件的模板。`<resolved-project-key>` 必须由解析器确定。它优先沿用已核实归属的目录；新目录一般沿用清理后的路径名，发生同名归属碰撞时使用截断前缀加 `--<workspace_id>` 的隔离名称。已经分配的带摘要目录继续优先使用。不能断言“所有项目都不加哈希”或“所有项目都强制加哈希”。归属不明或相互冲突时会报错。

## Configuration ownership

默认配置索引是 `<app_root>/.reverie/config.json`；启用工作区配置后使用相应项目的 `config.json`。已有对话保留自己的配置快照和模型稳定引用，新对话读取当时工作区默认值。模型目录、凭据、运行时选择和对话快照不是同一个存储对象。

Provider 拆分文件在其配置旁的 `Providers/`，手动模型使用 `Manual Models.json`；具体读写、旧 `profiles` 兼容和连接身份见 [Provider 目录](PROVIDER_CATALOG.md)及 [config 实现](../ReverieCli-rs/crates/core/src/config.rs)。请通过模型选择器或受支持的设置入口修改，避免并发手改配置索引和多个 profile。

SDK 的 `getConversationConfig`、`getWorkspaceConfig`、`listSettings` 和 `setSetting` 分别用于查看与更新对应作用域。终端 `/settings`、`/model` 及来源命令见 [CLI 参考](CLI_COMMANDS.md)。字段可加载或被保留，不等于当前模式已经执行该字段对应的全部旧功能。

## Desktop and workspace data

| 数据 | 所属位置/依据 |
| --- | --- |
| 核心配置、会话、检索、记忆 | 选定 app root 及项目隔离目录 |
| Electron profile、缓存和日志 | Desktop 的 runtime/settings root；开发在 `ReverieCli-ui/.runtime`，便携默认在可执行文件旁 `.reverie/desktop` |
| 用户终端、运行记录、目标、worktree 登记 | 工作区 `.reverie/desktop`；[session-workspace.ts](../ReverieCli-ui/electron/session-workspace.ts) |
| 导入附件及项目动作 | 工作区 `.reverie/attachments` 和 `.reverie/project-actions.json`，另受所属会话/执行根约束 |
| 草稿、队列和侧边栏偏好 | Electron profile 内的 renderer 存储，按工作区/会话标识 |

便携启动区分原始 EXE 路径和解包运行目录；不能仅凭临时 Electron 程序位置推断数据根。实际启动路径及核心选择还应从对应构建/设置读回。

## Skills

Rust 内置资源在 [resources/builtin_skills](../ReverieCli-rs/resources/builtin_skills)，构建后位于程序旁 `builtin_skills`。来源优先级、模式、固定项和正文预算由 [skills.rs](../ReverieCli-rs/crates/core/src/skills.rs)执行；[Skills 指南](SKILLS.md)区分当前原生行为和旧 Python 规则。不要把旧 Python source-root 列表当作 Rust 的路径合同。

## Backup, migration and recovery

同时备份核心、工作区和 Desktop profile。会话数据库使用 SQLite；运行中的数据库不能只复制主文件而忽略 WAL，应用关闭后的一致副本或 SQLite backup 才是合适的恢复输入。普通目录名、列表页和索引缓存都不是用户原文的替代品。

Rust 写自己的派生索引，并保留旧数据和迁移备份。MemoryOS 旧库导入要求明确、绑定来源的操作；单纯读取不授权导入。会话回退、模型上下文恢复和磁盘 checkpoint 回滚属于不同功能，见 [Context/记忆](CONTEXT_ENGINE_MEMORY.md)、[AiO/会话](AIO_CONVERSATIONS.md)和[权限恢复说明](SECURITY_PERMISSIONS.md)。

本次文档核对未执行用户数据迁移、备份恢复演练或删除项目数据；完整兼容/恢复/平台验收以[未验证清单](../tasks/rust-3.0/UNVERIFIED.md)为准。
