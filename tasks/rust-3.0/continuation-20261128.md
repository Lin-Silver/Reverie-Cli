# 3.0 续接：上下文、会话与默认模型固化

日期：2026-11-28（America/Denver）。本记录不替代 [完整主计划](plan.md)，也不宣布 3.0 正式发行或完整验收完成。

## 基线与范围

- 接手来源：`bc2c13bc1499a92767e5a11e6e6787686ca1bc95`，直接在 `main` 继续；保留接手时全部未提交工作。
- Python 2.5.5 / `Reverie-Cli-py` 固定 `070fa25b07692c90c56a6b00a9a969ff2abb7804`；未重新构建、改写或发布 Python 归档。
- Rust/Cargo 1.96.0，工作区版本 `3.0.0-dev`。使用既有 `D:\Reverie-Cli-build\3.0-u1\target`，先检查容量与写权限，未清理无关文件。
- 当前记录的 release EXE 为 52,639,744 字节，SHA-256 `aa91d292aae67d55454afe4e2da7cbe11ae8313335819b566c99703cac9f37c7`。

## 已实现的功能增量

### ModelScope 旧会话模型隔离

共享核心的既有默认切换入口先验证目标、捕获锁内旧默认并备份，再固化缺失 `runtime_config` 的旧会话，最后写新默认；没有新增公共 action。项目默认仅处理本项目，应用默认处理同一 appRoot 下继承默认的项目与 AiO，跳过独立项目配置。归档及未导入旧 JSON 包含在内，已删除会话排除。已有快照即使无效也不静默覆盖。

数据库补齐以每库事务保存快照、修订和配置历史，保留消息、更新时间、选择及未读状态。备份包含已提交 WAL；导入前备份旧文件。失败不切换默认，已完成的数据库结果保留，重试幂等；最终配置分文件写入失败明确报告实际结果。所有者目录名及 sidecar 在 Windows 使用一致的 ASCII 大小写规则，其他平台严格比较。

### 手动上下文与检查点

接通 `context_management`，保留 `manage_context`、`compress_context` 别名及既有 `compactContext` 入口，支持 compress、truncate_history、summarize_history、summarize_game_context、checkpoint、restore。原始消息不改写，压缩与恢复只改变受管理上下文投影。恢复验证检查点身份、版本、摘要和来源，兼容既有 schema 1 并写 schema 2。

工具调用先保存完整批次，待全部审批结束后应用操作，再独立追加真实结果；停止丢弃未执行操作，迟到审批不能写入。上下文检查点恢复不等于磁盘文件 rollback，后者仍单独待迁移。

### 会话生命周期

共享核心接通 fork、确认后的 rewind、完整历史归档与只读 export。`messageCount` 指原始全局消息数：负数取零，超长取总数，非整数拒绝。回退保存可恢复完整历史；事务检查运行状态和修订，不能覆盖并发更新。

终端接通 `/fork`、`/rewind`、`/export [json] [path]`，桌面 fork/rewind 传递当前修订。导出保留用户原文和未知消息字段，配置沿用脱敏格式；AiO 保留 append-only/segment 规则并导出独立事件 companion。没有用会话回退代替磁盘检查点回滚，也未将未提供的 GUI 导出或 RIU 生命周期标为完成。

## 本轮验证

证据根为 `.runtime/rust-3.0/continuation-20261128/`，运行夹具均隔离在本仓库内。下表均为本轮实际命令结果。

| 检查 | 结果 | 证据 |
|---|---|---|
| 最终源码 `cargo test --workspace --locked` | 222 passed，3 ignored，退出 0 | `final-sidecar-workspace-tests.log` |
| `cargo fmt --all -- --check` | 退出 0 | `final-sidecar-fmt.log` |
| ModelScope 固化聚焦测试 | 13 passed，退出 0 | `final-sidecar-tests.log` |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 退出 0 | `final-sidecar-clippy.log` |
| `cargo build --release --locked -p reverie-cli` | 退出 0，最终摘要见上 | `final-sidecar-release.log` |
| React/Electron 聚焦测试 | 137 passed | `ui-continuation-focused-test.log` |
| Writer/模式 SDK 与 ConPTY | 16 组，55 次 HTTP，退出 0 | `final-modes/case-U6Ad6j/report.json` |
| 滚动终端 | 19 组，退出 0 | `final-tui/case-NAGOIr/report.json` |
| connectors 原生终端及系统凭据库 | 6 组，scoped 正常权限运行退出 0，3 项渲染屏幕回归通过 | `final-connectors-tui/case-ayr2sJ/report.json`、`final-connectors-tui-elevated-run.json` |
| ModelScope | 12 组，40 次 HTTP，退出 0 | `modelscope/case-QVsio5/report.json` |
| 手动上下文 | 9 组，10 次 HTTP，退出 0 | `context-management/case-6eyOSS/report.json` |
| 普通压缩 | 13 组，27 次 HTTP，退出 0 | `compaction/case-eIGGyC/report.json` |
| 生命周期 SDK 与 ConPTY | 5 组，原生终端及验证命令退出 0 | `transcript/case-nUEJ7j/report.json`、`transcript/run-3.json` |

ModelScope 实际覆盖 inline/split 配置、跨项目/AiO、独立配置排除、缺快照旧 JSON/归档/删除、重复启用、目标/备份失败、部分成功重试和重启后 HTTP 路由。手动上下文实际覆盖完整原文行、checkpoint/truncate/restore/重启、损坏/缺失/越界拒绝、三种摘要入口、canonical/别名完整工具批次以及 Strict 审批中停止。生命周期实际覆盖 73 条完整原文导出、分叉边界、陈旧修订拒绝、默认取消、确认回退、Unicode 路径及工作区外导出拒绝。

保留失败：首次 workspace 新测试的 Windows 分隔符断言失败；上下文烟测误读 `prompt.result` 的外层 success；ModelScope 烟测误把混合分隔符诊断当成不同路径；transcript 烟测把增量绘屏原始流当作完整屏幕以及未释放 PTY。修正对应测试构造/读取后重跑，未降低消息、备份、权限或确认断言。原日志与 case 保留。退出后的 node-pty `AttachConsole failed` 清理诊断也保留，最终原生终端及验证命令均退出 0。

## 尚未完成的边界

- connectors TUI 原受限运行在 Windows vault error 5 明确失败；同一最终内核 scoped 正常权限复验 6 组通过。信任／默认取消、stdio、literal-tab 粘贴→遮罩→系统 vault→HTTP、Esc／Ctrl+C、替换后历史不泄漏、陈旧 fingerprint 拒绝及 OAuth 默认取消均实际执行；6 个夹具秘密在两次原始流均不存在。原失败 case-unfOPv 保留。真实 OAuth 浏览器登录及待完成授权的 TUI 取消尚未验收。
- 桌面 staging 与 D 盘解包候选已核对同一 AA91 内核；D 盘因 GPU 子进程失败在 CDP 前退出，scoped 正常权限加 --disable-gpu 复验仍失败，两次失败均保留。G 盘安全克隆需另复制 307,177,394 字节，当前空间不足以保留 64 MiB 余量，尚未创建克隆或清理无关文件。实际 GUI 运行及完整资产验收另记后续结果。
- 已知被 Defender 阻止的单份既有技能参考文档未读取、恢复或复制。本轮解包候选精确排除该文件，仅形成 948 项候选，不能称原 949 项完整资产验收。
- 附件/freshSession/多模态续接正在后续独立增量实施；MCP 图片和音频仍存在工具结果未转媒体 part 的迁移缺口。ModelScope 视觉继续明确不支持；视频按旧 NVIDIA 门控迁移，Composer 音频上传/ASR 不在既有合同内。
- AiO 原生桌面主角色闭环、原主计划剩余第一方迁移、完整 Context Engine、扩展生态、Gamer 四示范、原生 Cubism Live2D、四平台最终包和正式发布均继续保留。
- 本地 HTTP 夹具只证明协议、路由、原生工具及持久化行为，不证明真实供应商兼容性或模型质量。3 个 ignored 专用测试、真实物理 DPI、多平台与长时间质量/稳定性门槛不得据此改称通过。

延期项目及通过条件继续逐条维护于 [UNVERIFIED.md](UNVERIFIED.md) 和 [云端验证提示](CLOUD_VALIDATION_PROMPT.md)。Goal 保持 active。
