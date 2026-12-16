# 3.0 续接：上下文、会话与默认模型固化

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制保持必需。Gamer 首发要求以后续[2026-12-13 范围决定](gamer-basic-release-scope-20261213.md)为准。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

日期：2026-11-28（America/Denver）。本记录不替代 [完整主计划](plan.md)，也不宣布 3.0 正式发行或完整验收完成。

## 基线与范围

- 接手来源：`bc2c13bc1499a92767e5a11e6e6787686ca1bc95`，直接在 `main` 继续；保留接手时全部未提交工作。
- Python 2.5.5 / `Reverie-Cli-py` 固定 `070fa25b07692c90c56a6b00a9a969ff2abb7804`；未重新构建、改写或发布 Python 归档。
- Rust/Cargo 1.96.0，工作区版本 `3.0.0-dev`。使用既有 `D:\Reverie-Cli-build\3.0-u1\target`，先检查容量与写权限，未清理无关文件。
- 当前最终 release EXE 为 52,816,896 字节，SHA-256 59cc280c342d94280d0a83df1dc327fba804f68f4694eb21ea98656a9ee51c7c。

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

本轮实际代码与验证集中在附件/多模态会话续接、MCP 媒体结果、fresh/resume 与 AiO 基础接线。功能增量可用不等于 3.0 正式发行或完整验收。

最终 Rust release 内核：D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe，52,816,896 字节，SHA-256 59cc280c342d94280d0a83df1dc327fba804f68f4694eb21ea98656a9ee51c7c。证据根为 .runtime/rust-3.0/continuation-20261128/。

| 检查 | 结果 | 证据 |
|---|---|---|
| Cargo workspace | 302 passed，3 ignored，0 failed | current-final-workspace-tests.log |
| 新 resume 与 AiO guidance 回归 | 各 1 passed | current-final-resume-regression.log、current-final-aio-guidance.log |
| fmt / Clippy / release | fmt 和 Clippy 退出 0；workspace release 构建退出 0 | current-final-fmt.log、current-final-clippy.log、current-final-release.log |
| 最终内核身份 | Rust、win32/x64、3.0.0-dev、sdk-bridge.v1，in-process Context Engine 可用 | current-final-kernel-identity.json |
| 最终内核附件 SDK/Provider | 11 项检查，25 次 HTTP，退出 0 | final-current-attachments/case-dHRSAa/report.json |
| 最终内核 MCP 图片/音频投影 | 5 项检查，21 次 HTTP，退出 0 | final-current-mcp-media/case-oikMCW/report.json |
| Writer/模式 SDK 与终端 | 16 项检查，55 次 HTTP；原 session 34846 退出 0 | final-current-modes/case-aoCBsj/report.json |
| 新增 ignored MCP 夹具 | MCP 1 个 Rust 用例；stdio/http/sse 三种真实 RPC 均通过 | final-current-mcp.log、final-current-mcp/case-qPlbdH/report.json |
| 新增 ignored OAuth 夹具 | 1 个 Rust 用例，11 项检查、56 次 HTTP；Windows 凭据库写读/轮换/删除、loopback 授权和取消通过 | final-current-oauth.log、final-current-oauth/case-kI21jG/report.json |
| 新增 ignored LSP 夹具 | 1 个 Rust 用例，8 项检查；4 个进程均回收 | final-current-lsp.log、final-current-lsp/case-Fmz270/report.json |
| React/Electron 聚焦回归 | App.interaction、App.custom-reasoning、ComposerExtras 共 144 tests 通过；typecheck 及 Electron build 通过 | composer-ui-tests.log；build ID a59eae530fda800c |
| 当前桌面候选包身份 | electron-builder 退出 0；asar 的 dist/index、Electron main/preload、trusted-kernel 清单均与 UI 工作树字节一致；包内内核 --kernel-info 与 59cc 摘要一致 | current-candidate-package.log、current-candidate-identity.json |
| 当前候选包内附件 smoke | 11 项检查、25 次 HTTP，退出 0 | final-packaged-attachments/case-qHcIqA/report.json |

MCP/OAuth/LSP 独立夹具是专用验证入口，302 项默认 workspace 测试不含这三个 ignored 用例，因此不把数字合并宣称成一个总数。asar 校验器需去掉清单路径的 Windows 根反斜杠，同时保留 Windows 分隔符；该验证脚本格式问题已修正，归档内容核对通过。

Electron 桌面文件选择器已真实打开。当前 UIAutomation 将原生文件名 Edit 控件报告成 Pane，并拒绝 ValuePattern；尚未把它记为通过。后续可使用限定到本次测试 Electron PID 的控件消息验证选择，不使用全局键盘或放宽桌面焦点检查。Electron 重启恢复中发现 prompt 为空但附件有效的 queued 请求会被跳过，修复及回归仍在执行；本候选包是在该修复前构建，需按新 UI build 重打候选再复验。

AiO 原生桌面 smoke 的占用锁权限问题已通过 scoped 运行解决，但最终内核仍两次无法确认拥有的窗口进入前台，故没有观察/输入闭环或同批取消通过记录。原生代码已确认窗口存在且消息泵就绪，SetForegroundWindow 两次后 owned-foreground 检查失败；Windows 前台锁与焦点竞争仍未区分，未改安全锁、ACL、桌面焦点或测试断言。报告：final-aio-desktop/case-mfKFyq/report.json、attempt-escalated-20261128-230326.log。

桌面包只形成 948 项资源候选，因 Defender 阻止的 1 份旧技能参考文件仍被精确排除；不读取、恢复或复制该文件，也不称完整资产验收。旧候选 GPU 子进程问题和此前所有失败继续保留各自日志。外部真实 Provider、真实 OAuth 账户、多平台运行、正式发行和完整验收尚未通过。

## 尚未完成的边界

- connectors TUI 原受限运行在 Windows vault error 5 明确失败；同一最终内核 scoped 正常权限复验 6 组通过。信任／默认取消、stdio、literal-tab 粘贴→遮罩→系统 vault→HTTP、Esc／Ctrl+C、替换后历史不泄漏、陈旧 fingerprint 拒绝及 OAuth 默认取消均实际执行；6 个夹具秘密在两次原始流均不存在。原失败 case-unfOPv 保留。真实 OAuth 浏览器登录及待完成授权的 TUI 取消尚未验收。
- 旧 D 盘候选曾在 CDP 前因 GPU 子进程失败退出，普通权限加 --disable-gpu 复验也失败，原始失败保留。当前候选包位于 D:\Reverie-Cli-build\3.0-u1\desktop-current-59cc280c\win-unpacked，asar UI/trust 文件与构建工作树一致，包内 Rust CLI 核对为 59cc，包内附件 smoke 11 项/25 HTTP 通过；但该候选早于 queued attachment-only 修复，须重建后才可视作当前 UI 候选。
- 已知被 Defender 阻止的单份既有技能参考文档未读取、恢复或复制。候选包精确排除该文件，仅形成 948 项候选，不能称原 949 项完整资产验收。
- 附件、freshSession、Anthropic 媒体序列化及 MCP 图片/音频投影已接入 Rust；最终内核附件烟测 11 项/25 HTTP、MCP 媒体烟测 5 项/21 HTTP 通过。Electron 重启恢复附件-only queued 请求缺陷仍在修复和补回归；NVIDIA 图片/视频 provider 尚未迁移，ModelScope 视觉继续明确拒绝，Composer 音频上传/ASR 不在既有合同内。
- AiO Rust 观察和桌面执行接线、guidance 回归均已实现；原生 Windows 观察→决策→输入闭环仍未通过，前台激活失败原因未区分。原主计划剩余第一方迁移、完整 Context Engine、扩展生态、Gamer 四示范、原生 Cubism Live2D、四平台最终包和正式发布均继续保留。
- 本地 HTTP 夹具只证明协议、路由、原生工具及持久化行为，不证明真实供应商兼容性或模型质量。3 个 ignored 专用测试、真实物理 DPI、多平台与长时间质量/稳定性门槛不得据此改称通过。

延期项目及通过条件继续逐条维护于 [UNVERIFIED.md](UNVERIFIED.md) 和 [云端验证提示](CLOUD_VALIDATION_PROMPT.md)。Goal 保持 active。


