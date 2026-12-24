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

### Markdown 大纲和文件大小上限

在已建立的索引上，用 `reverie --context-engine lookup <database> <request-json>` 展开一个 Markdown（`.md` 或 `.mdx`）标题。例如，`notes.md` 中有两个同名的 Water stop 标题时，可用不同锚点区分：

```json
{"query_type":"outline","query":"notes.md#water-stop-1","limit":4}
```

`symbols` 标明选中的标题，`children` 只包含它的直属子标题。按条数限制省略子标题时，`children_truncated` 为 `true`；完整响应因 `max_tokens` 被裁减时，另看 `budget_truncated`。若要查看该标题对应的原文片段，改用同一锚点的 `file` 查询；它不会合并整个子树。编辑后先刷新索引，再核对路径、行号及文件哈希。

超过 1 MiB（1,048,576 字节）的文件可以出现在路径列表中，但不提供检索证据。遇到大小上限提示，先拆分文件，再刷新索引；原样反复刷新不会解除上限。若文件是索引后才变大或缩小，先刷新，让索引重新判断。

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
| `/export [json\|markdown] [path]` | 导出会话；当前源码的 Markdown 结构化消息为字面 JSON 代码块，普通字符串及 JSON 导出格式不变 |
| `/checkpoints`、`/rollback <checkpoint-id>` | 磁盘恢复入口；回滚需明确确认 |
| `/settings` | 只读显示当前会话设置的 JSON 清单；不打开编辑面板 |
| `/statistics` / `/statistics session` | 当前工作区累计 Token 用量与估算费用，或仅当前已选会话（开发源码已接入；完整原生 TUI 待验） |
| `/statistics models [page]` / `/statistics session models [page]` | 当前项目或当前会话模型明细，每页 20 个；页码为 1–1000 的有效页，不自动翻页；每次命令为本次读取的快照 |
| `/statistics daily [page]` / `/statistics session daily [page]` | 当前范围逐日 UTC 用量明细，每页 20 日；仅展示报告返回的日期，不将缺失日期补为零；页码为 1–1000 |
| `/statistics [session] [models [page] \| daily [page]] [from YYYY-MM-DD] [to YYYY-MM-DD]` | 在当前范围内按 UTC 日期过滤。日期参数放在范围和视图之后；可以只写 `from` 或 `to`，两者都写时先 `from` 后 `to`。端点均包含，无日期时不限制日期 |
| `/mode <name>` | 模式切换；Gamer 名称可识别，但完整工作流尚未迁移 |
| `/permission strict|normal|auto|full_access` | 审批模式 |
| `/permission fallback wait|deny` | 自动审查异常回退 |
| `/compaction mode on|off`、`/compaction threshold <N>` | 压缩设置 |
| `/compact [focus]`、`/resume` | 压缩与接续 |
| `/browser-profile persistent|ephemeral` | 浏览器 profile 策略 |
| `/context` / `/context status` | 只读显示语义资源状态，不发起检索 |
| `/context usage` | 当前会话的本地上下文用量估算；不含未发送输入，不等同于供应商 API 用量 |
| `/skills` / `/skill`、`/markets` / `/market` | 技能、市场管理 |
| `/context memory help` | 记忆库帮助：`/context memory read` 读取当前状态，`/context memory preview` 只预览旧库，`/context memory import` 打开当前项目最近一次预览的确认，不会立即导入。 |
| `/plugins` / `/plugin`、`/mcp` | 扩展和 MCP 管理 |
| `/wstyle help` | Writer 风格卡指令 |
| `/tti help`、`/ttv help` | 独立图像/视频模型默认值与命令 |
| `/stop` / `/cancel` | 停止当前任务 |
| `/quit` / `/exit` / `/q` | 停止并退出 |

`/session` 与 `/sessions` 只在当前项目返回可列出的会话时打开同一选择器，显示会话名和 ID；可按方向键浏览、按 `Enter` 打开选中项，或按 `Esc` 返回而不切换。若返回列表为空、缺失或格式不符，选择器可能不会打开；未选择会话不会新建会话。两个命令均不接受 ID 作为直接打开的参数。若已知 ID，可在交互式终端用 `reverie --project <directory> --session <id>` 打开该项目的指定会话；不添加 `--prompt`，也不要把输入重定向到该命令。

Connector 是否提供由源码的 release gate 决定；历史实现文件或菜单声明不证明首版开放。SubAgent 模型工具、SDK 和独立 `/subagent` 菜单也不能混为同一入口；参见[子代理指南](SUBAGENTS.md)。

### 2026-12-21 当前开发源码的累计统计与检索结果展示

`/statistics` 是显式只读命令，仅显示当前工作区中已记录的用量；`/statistics session` 将范围限定至当前已选会话，两者均不接受任意项目路径或会话 ID。统计内容包含请求、输入/输出/总 Token、缓存覆盖、已计价费用、模型排行及用量来源。模型明细可分别查看提供商和模型 ID、各自用量与费用；缺失值显示未知。普通输入 Token 是估算计价口径，未报告缓存的输入按普通输入计入，并不表示实际缓存未命中；未计价请求不纳入按币种分别展示的费用估算。例如 `/statistics session models 2 from 2026-12-01 to 2026-12-21` 表示当前已选会话该 UTC 日期范围的第二页。逐日明细例如 `/statistics daily from 2026-12-01 to 2026-12-21`，每页最多20个 UTC 日期，只展示返回的日期；缺失、未确认及不一致的明细会明确提示。无效日期、逆序或额外项目/会话参数在请求前拒绝。它不同于 `/context usage` 的上下文窗口用量，也不代表旧 Python 的跨项目累计统计已迁移。上下文窗口的本地估计中，缺失的数值、计算依据或计次阈值会标记未确认，不凭默认值假装已返回。筛选命中的存储用量若存在负计数、分项矛盾或算术溢出，本次统计或CSV导出会返回错误，不输出误导性汇总，不改写账本。合法旧记录、未上报字段及真实零值仍按原口径处理。当前工作区若有不同模型身份共享无法区分的旧统计键，相关模型选项会隐藏并提示；仅筛选该键或实际统计、CSV命中相关用量时拒绝返回，不影响其他有效筛选，不自动改动模型键或价格配置。无完整原生 TUI 实测结论。

在终端用 `/help` 可找到 `/statistics`。当前开发源码的 SDK `listCommands` 也列出它，标记为 `status: native`、`surface: terminal`。这条目录记录只帮助发现终端命令，不是可由 SDK 派发的 `/statistics` 动作。目录的原生 JSON 回执和完整 TUI 仍待验收。

摘要按总 Token 数比较模型，不按输入 Token 或费用；真实的 `0` 仍参与比较。各模型的总 Token 都已知，且按模型加总的有效请求数和总 Token 都与本次统计一致，才会标为当前范围的榜首。明细不全或无法对上汇总时，只比较已返回且有总量的模型。并列时显示并列模型数及相同的 Token 总量。没有可比较的数值时显示“未知”；如果没有返回模型行，只有汇总明确为 0 次请求、0 个 Token 才省略排名，否则仍显示“未知（未返回模型行）”。

Context 回执按每条引文展示修订、原文件 SHA-256、来源和符号；混合检索标明本次返回的语义资源摘要，而非当前安装资源。缺失或异常字段显示未确认，空证据列表不等于工作区没有匹配。当前仅有隔离 Rust/Serde 格式化验证，完整 TUI 运行仍待验收。`/context memory read` 的既有成功回复另有原生版本、返回记录数、存储来源与独立旧库状态摘要；完整原始 JSON 保留，无法核实的值显示未确认。此展示不额外读取或执行导入。`/context memory preview` 的既有成功回复还区分来源兼容性、已核实的记录数、已经返回的写入限制及阻塞原因；兼容的预览不是导入授权。

## Editing and client boundaries

当前开发源码打开普通会话历史时，仅显示副本将 CRLF 和 CR 规范为 LF；原始历史与召回编辑文字不变，完整原生 TUI 尚待验收。Enter 提交；Ctrl+J 插入换行；支持修饰键报告的终端还可使用 Shift+Enter/Alt+Enter。正常情况下，粘贴先进入编辑器，需显式提交。Windows ConPTY 的历史分块测试曾在显式按 Enter 前误提交，这条边界尚未通过实机复验；物理键盘、IME 和各平台的验收范围见[终端计划](../tasks/rust-3.0/gui-tui-completion-plan-20261205.md)。

Desktop 通过 SDK 派发原生动作与本地工作面板动作。旧 Python 帮助目录、Electron 类型声明以及 Rust `ACTIONS` 注册分别是不同证据；它们不能互相替代真实调用和完整生命周期验收。桌面入口见[Desktop 指南](DESKTOP_GUIDE.md)。
