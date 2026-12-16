# Rust 3.0 CLI command reference

核对日期：2026-12-12。参数依据 [native main](../ReverieCli-rs/crates/cli/src/main.rs)，交互指令依据 [terminal dispatch](../ReverieCli-rs/crates/cli/src/terminal/mod.rs)。这是源码合同核对；具体程序以其 `--version`、`--help` 和 `/help` 为准。Python 的 `-p`、`--source`、`--model`、`--mode` 和 `/provider` 等旧语法见 [Python 命令](legacy/python-cli.md)，不能直接当作 Rust 参数使用。

## Executable entry points

| 参数 | 当前用途 |
| --- | --- |
| 无参数，交互 stdin/stdout | 在当前目录打开原生 TUI |
| `--project <directory>` | 指定工作区；没有 prompt 时打开 TUI |
| 首个参数为现有目录 | 兼容位置参数形式；推荐显式 `--project` |
| `--prompt <text>` | 执行一次任务；也可通过 stdin 提供文本 |
| `--session <id>` | 使用指定会话 |
| `--no-index` | 跳过本次启动索引 |
| `--json` | 一次任务的结构化输出；需要 prompt 或管道文本 |
| `--version` / `-V` | 软件版本、development 状态、接口和内核身份 |
| `--help` / `-h` | 参数帮助 |
| `--kernel-info` | 机器可读内核身份 |
| `--sdk-bridge` | UTF-8 JSONL SDK；不与普通 prompt 参数混用 |
| `--protocol-types` | 导出协议类型 |
| `--context-engine <command>` | 独立检索入口；先用 `--context-engine --help` 查看完整语法 |

```powershell
.\ReverieCli-rs\target\release\reverie.exe --project .
.\ReverieCli-rs\target\release\reverie.exe --prompt "Explain this project" --project . --no-index --json
Get-Content -Raw task.md | .\ReverieCli-rs\target\release\reverie.exe --project . --no-index --json
```

以上路径以仓库根为工作目录。一次任务遇到必需的审批或询问时返回相应错误/取消状态；需要人工交互的任务应使用 TUI 或提供交互处理的 SDK host。

## Interactive terminal

| 指令 | 范围 |
| --- | --- |
| `/help` / `/h` | 当前终端帮助 |
| `/model` / `/models` | 模型目录与选择 |
| `/model add <id> <base_url> [api_key_env] [--provider <transport>]` | 添加手动模型；transport 为 `openai-chat`、`openai-responses`、`anthropic`、`gemini` |
| `/model delete <number>` / `/model remove <number>` | 删除手动模型 |
| `/model headers <number>`、`/opencode headers`、`/codex headers` | 遮罩编辑请求头；替换或显式清空 |
| `/modelscope`、`/nvidia`、`/opencode` | 对应来源的状态、密钥、模型和刷新；子命令以 `/help` 为准 |
| `/session new [name]` / `/new [name]` | 新会话 |
| `/session` / `/sessions` | 会话列表 |
| `/fork [message-count]` | 分叉历史 |
| `/rewind <message-count>` | 回退对话；不等同于磁盘文件回滚 |
| `/export [json|markdown] [path]` | 导出会话 |
| `/checkpoints`、`/rollback <checkpoint-id>` | 磁盘恢复入口；回滚需明确确认 |
| `/settings` | 设置面板 |
| `/mode <name>` | 模式切换；Gamer 名称可识别，但完整工作流尚未迁移 |
| `/permission strict|normal|auto|full_access` | 审批模式 |
| `/permission fallback wait|deny` | 自动审查异常回退 |
| `/compaction mode on|off`、`/compaction threshold <N>` | 压缩设置 |
| `/compact [focus]`、`/resume` | 压缩与接续 |
| `/browser-profile persistent|ephemeral` | 浏览器 profile 策略 |
| `/context`、`/skills` / `/skill`、`/markets` / `/market` | 检索、技能、市场管理 |
| `/plugins` / `/plugin`、`/mcp` | 扩展和 MCP 管理 |
| `/wstyle help` | Writer 风格卡指令 |
| `/tti help`、`/ttv help` | 独立图像/视频模型默认值与命令 |
| `/stop` / `/cancel` | 停止当前任务 |
| `/quit` / `/exit` / `/q` | 停止并退出 |

Connector 是否提供由源码的 release gate 决定；历史实现文件或菜单声明不证明首版开放。SubAgent 模型工具、SDK 和独立 `/subagent` 菜单也不能混为同一入口；参见[子代理指南](SUBAGENTS.md)。

## Editing and client boundaries

Enter 提交；Ctrl+J 插入换行；支持修饰键报告的终端还可使用 Shift+Enter/Alt+Enter。粘贴先进入编辑器，需显式提交；物理键盘、IME、ConPTY 分块边界和各平台完整体验仍有验收限制，见[终端计划](../tasks/rust-3.0/gui-tui-completion-plan-20261205.md)。

Desktop 通过 SDK 派发原生动作与本地工作面板动作。旧 Python 帮助目录、Electron 类型声明以及 Rust `ACTIONS` 注册分别是不同证据；它们不能互相替代真实调用和完整生命周期验收。桌面入口见[Desktop 指南](DESKTOP_GUIDE.md)。
