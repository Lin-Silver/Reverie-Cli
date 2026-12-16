# Rust 3.0 磁盘检查点恢复实施计划

## 状态、目标与执行顺序

**状态：只读设计已完成；本文件是待实施计划，不是功能完成或验证通过的记录。** 本次仅新增本文档，没有修改源码、主计划或未验证清单，没有运行 Cargo、构建、测试、stage 或提交。

目标：在共享 Rust 核心实现冻结 SDK 的 `getRecovery`、`rollbackCheckpoint` 合同，让用户明确确认后恢复检查点的会话消息及其后受跟踪的文件；CLI、SDK、Electron 使用同一核心行为。普通会话回退、托管上下文恢复和磁盘检查点回滚继续分别处理。

执行顺序：先完成并提交当前附件／多模态续接与 AiO 桌面闭环这一批，再核对新的 `main`、差异和二进制基线，按本文切片实施。此前检查到的行号是定位线索，实施前重读实际源码。Python 2.5.5 保持冻结于 `070fa25`；不修改、重建或重发归档，不新建 PR，不纳入独立 Reverie Engine。

本文承接 [主计划](plan.md)。完整验收门槛不降低；实现后的缺失证据仍由执行者逐条同步至 [UNVERIFIED.md](UNVERIFIED.md) 与 [云端验证提示](CLOUD_VALIDATION_PROMPT.md)。本次文档整理不修改这些文件。

## 已存在的能力与缺口

以下为设计调查时的源码事实，不代表本计划已经实现，也不是新增运行验证结果。

| 位置 | 已存在 | 本增量仍需完成 |
|---|---|---|
| `ReverieCli-rs/crates/platform/src/lib.rs`，`save`，调查时 308–342 行 | 现有文件保存读取原字节，生成随机 `.before`，同步后以同目录临时文件替换；覆盖时保留已有权限。 | 备份与原路径、session、run、call、checkpoint 没有账本关联；不能据此可靠回滚。 |
| `crates/core/src/host.rs`，文件工具执行，调查时 1683–1688 行 | Host 掌握 session、run、call、store 和实际 `execution_root`；平台执行集中调用。 | 写前日志、执行归属、跨进程生命周期和停止后不再开始变更。 |
| `crates/core/src/session.rs`，`begin_run`，调查时 518–607 行 | task run request、用户消息与会话 revision 在同一 SQLite 事务写入。 | 在追加本次用户消息前创建并绑定检查点；resume 复用原检查点。 |
| `crates/core/src/session/context.rs` 与 `context/recovery.rs` | 完整原始记录、摘要、受管理路径和上下文检查点的发布、校验及视图恢复。 | 磁盘回滚不能直接调用托管视图恢复冒充完成；须恢复检查点会话语义并完整归档当前历史。 |
| `crates/core/src/session/transcript.rs` | 确认式 rewind、修订检查、完整历史归档；AiO 主线采用追加分段。 | 提取可在恢复事务内使用的内部原语；不能先改文件，再调用可能独立冲突的公开 rewind。 |
| `crates/core/src/lib.rs` 与 `host.rs` | 初始化和 prompt result 含 recovery 字段。 | `getRecovery`、`rollbackCheckpoint` 尚未列入 Rust action catalogue；返回仍有 unavailable／migration pending 占位。 |
| `ReverieCli-ui/src/types.ts`、`core-protocol.ts`、`electron/core-actions.ts` | 已有恢复记录类型与 `rollbackCheckpoint` envelope。 | 补齐既有 `getRecovery` 合同及明确的恢复结果类型。 |
| `ReverieCli-ui/src/App.tsx`，调查时 6858–6860 行 | 有明确确认弹窗，文案已说明消息与受跟踪文件一起恢复。 | 当前收到任意 `rollback.result` 都提示成功；须区分失败、冲突、部分恢复和待修复状态，并防陈旧确认。 |
| `ReverieCli-ui/electron/main.ts`，调查时 757–759 行 | Electron 拒绝活跃 prompt／交互终端期间回退。 | 独立 SDK、其他进程和 AiO 仍须在 Rust 核心执行同一保护。 |

`crates/core/src/schema.sql` 明确兼容冻结 Python `user_version=7`。`SessionStore::open_scoped` 调查时仅在版本不等于 7 时执行该 SQL；只向文件追加表会漏掉已有 v7 数据库。下述独立账本方案不依赖修改该条件。

## 冻结合同与范围

合同依据是 `070fa25` 中 `ReverieCli-py/reverie/sdk_bridge.py`、`session/rollback_manager.py`、`session/checkpoint.py` 和 `session/operation_history.py`。执行者应通过该固定 Git 对象核对，不能把当前工作树的 Python 副本当作可修改目标。

- `getRecovery` 保持 action 名；返回 `type: "recovery"` 与 `recovery`，其中保留 `summary/checkpoints/operations`。
- `rollbackCheckpoint` 保持 action 名与 `confirmed: true` 要求；返回 `type: "rollback.result"`、`result` 与刷新后的 `recovery`。
- `result` 保留 `success/message/restored_files/restored_messages/errors`；可增加明确状态与安全诊断。只有完整完成才允许 `success: true`。
- 沿用 `CheckpointRecord` 的 `id/session_id/description/created_at/message_count/file_checkpoints` 与既有操作记录形状。公开响应不包含备份字节、私有账本路径或密钥。
- 允许新增兼容性的可选 `sessionId/revision`，GUI 必须传递明确归属与观察到的修订号。旧 payload 仅在当前选中会话确实拥有目标检查点时接受，不能凭全局 checkpoint ID 跨项目恢复。
- 普通 `rewindSession` 按消息数回退；手动 context restore 只切托管视图；`rollbackCheckpoint` 恢复检查点消息语义和其后受跟踪文件。不要将这三个动作相互替代。
- 第一切片的受跟踪磁盘范围是当前平台文件工具 `create_file` 与 editor 的 `create/str_replace/insert`。`command_exec`、Writer／Atlas 自行落盘、插件及 MCP 的任意副作用尚不等于已跟踪；在主计划中继续核销，不能宣称恢复整个工作区。
- 平台尚未注册 `delete_file`，不为补齐旧描述而顺便新增工具。恢复新建文件时仍必须安全删除该文件；可保留创建过程中产生的空父目录。
- 不新增公开 undo／redo action，也不在 summary 中宣称尚未实现的撤销栈。

冻结 Python 存在逐文件直接写字符串、新建文件未删除、错误非空仍成功等缺陷。这些不是应照搬的兼容要求。

## 最小内部设计

### 1. 独立持久账本

新增私有 `RecoveryStore`，建议文件为 `crates/core/src/recovery.rs`，数据库置于 `appRoot/.reverie/recovery/recovery.sqlite3`，使用独立 schema version、事务与与现有安全存储相符的私有目录策略。所有共享此 appRoot 的 CLI／SDK／Electron／AiO 使用同一账本。

owner 由 canonical session 数据库身份与 session ID 共同确定，不能只用 session ID，尤其不能混淆不同作用域的 `aio-mainline`。文件操作保存 canonical execution root 与受校验的相对目标路径。不同 appRoot 或外部编辑器不属于合作锁范围，其修改仍须由内容及路径冲突检查保护。

最少三类记录：

| 表 | 必要数据 |
|---|---|
| `checkpoints` | ID、owner、run ID、已有 ContextCheckpoint 的受管理引用及摘要、创建时全局操作序号、时间、说明、prepared／bound 状态。 |
| `file_operations` | 单调序号、唯一操作 ID、owner、run／call、参数摘要、execution root、相对路径、before／after 存在性、原始字节、摘要、权限、prepared／applied／aborted／unknown／reverted 状态。 |
| `rollback_journals` | ID、checkpoint、owner、源 revision／transcript 摘要、操作边界、已解析逐路径计划、逐项状态、恢复状态与最终结果。 |

第一版可将字节保存在 SQLite BLOB，避免先建额外 blob 索引及垃圾回收系统。现有 `.before` 保留，不清理无关文件。若调查证明现有存储可直接复用，以更小等价设计为准，但必须保持归属、完整性、跨会话排序和崩溃恢复能力。

不改冻结 session DB schema。私有 checkpoint ID 写入 `task_runs.request`；最终恢复事件写入已有 `conversation_events`。如果实施发现必须往 v7 添加表，须单独实现对所有已有 v7 数据库执行的幂等 native migration、摘要及备份校验，不能只编辑 `schema.sql` 或任意提升版本。

### 2. 文件变更的写前记录

平台保留现有公开工具参数，新增内部 `FileMutation` 与 journal callback／trait。Host 绑定 owner、run、call；平台负责精确读取 before 字节及权限，计算 after，重新校验路径，并原子执行。

顺序：`校验 → 准备 before／after → 持久化 prepared → 再验证原文件 → 停止／提交门复核 → 原子落盘 → 记录 applied`。

`(owner, run_id, call_id)` 唯一绑定操作；相同身份、相同参数的重试先对账，相同身份但参数摘要不同必须拒绝。不要每次重试生成新身份。保持现有工具结果格式；内部备份路径和字节不能进入 `ToolResult.data`，因为该字段会进入模型工具消息及 UI activity。

审批拒绝、未开始、校验失败不产生 applied 文件操作。停止与提交互斥；停止生效后不再开始下一次文件变更。已经完成的落盘即使结果晚到，也保留准确账本，不能提交迟到会话结果或谎称磁盘未变。若落盘后日志确认失败，以 unknown／需对账状态报告，不可自动重跑工具。

### 3. 预提问检查点

在 `begin_run` 追加本次用户消息前，以已有 `checkpoint_context` 保存完整原始记录、摘要及当时的 active context 语义，同时记录全局文件操作序号。通过 `task_runs.request` 私有字段在现有事务中绑定检查点。

两个数据库不能当作一个原子事务：准备检查点不直接对外宣称有效；begin_run 失败留下的 prepared 记录不显示为可恢复点；崩溃发生在 begin_run 提交后时，根据 task run 引用补齐 bound 状态。resume 从原 run 取得检查点，不能重复建立用户消息或恢复点。

### 4. 跨会话互斥与恢复预检

同一 canonical execution root 的运行及交互终端持有 shared lease；rollback 取得 exclusive lease，相关运行或排队工作未停止时立即拒绝。受跟踪文件变更另取短期 mutation lock，确保 before 读取、日志与落盘串行。复用现有 OS 文件锁风格，覆盖独立 SDK 进程，不以 Electron 检查或进程内 active map 代替。

恢复可能涉及一个会话先后使用的多个 execution root；从计划提取全部根，按 canonical 顺序获取锁，避免锁顺序死锁。还要检查目标 session 的 active／queued runs、AiO 任务、交互终端和 expected revision。

按路径聚合 checkpoint 后该 owner 尚未撤销的操作：目标取最早 before，当前期望取最后 after。同一路径存在其他 owner 的后写时默认冲突，不能撤销其他会话工作，即使摘要碰巧相同。原始二进制按字节恢复；before 不存在表示删除本次创建的文件。

任何文件变化前，完整验证 owner、源修订、transcript、检查点及备份摘要、路径、文件类型、存在性、内容和权限。symlink／reparse 漂移、越界或损坏一律拒绝。普通预检失败必须零文件变更；不能遇到第几个文件才开始发现已知冲突。

### 5. 恢复事务与崩溃对账

文件系统与 SQLite 之间不存在整批原子提交，必须显式使用 rollback journal：

1. 先持久化完整计划和补偿所需的恢复前字节／权限，再逐项原子恢复，保存每项状态。
2. 文件全部达到目标后，在 session DB 的单个事务中再次验证源 revision／摘要，完整归档当前 transcript，恢复检查点消息及 active context 语义，写恢复事件摘要并提交。
3. 最后把全局 journal 标为 committed。若 session 提交后进程崩溃，通过 `conversation_events` 的唯一事件及摘要确认，不能再次执行会话恢复。
4. 文件已改、session 提交失败时，使用 journal 补偿文件。补偿也失败则保存 partial／recovery_required、准确路径与错误，阻止受影响执行根的新写入，等待确认式恢复处理。

对账逐项比较源／目标存在性、摘要和权限；遇到第三种状态说明存在新修改，必须冲突停止，不能强行覆盖。重复恢复在相同源与操作边界幂等；后续产生新工作后应按新的 revision／操作边界构建计划，不能无条件返回上次成功结果。

恢复保留配置历史、任务身份及与本次恢复无关的数据。需要单独保存并恢复检查点的 active context 语义，不能简单按 `message_count` 调公开 rewind 而清掉原 projection。AiO 主线继续满足已有追加分段约束。

`getRecovery` 和只读启动检查只观察／报告，不自动执行磁盘补偿或恢复。显式 `read_only` 始终拒绝 `rollbackCheckpoint` 的写操作，即使 `confirmed: true` 或 Full Access 也不能绕过。未完成 journal 的读回不等于授权自动重放。

### 6. 旧数据兼容

从 `070fa25` 核对 checkpoint／operation JSON 的实际格式、排序、session 绑定与内容，再实现幂等导入。导入前备份原始文件；记录来源摘要，不修改原始输入。

只有 owner、消息来源及文件关联能够验证的记录才能标为可恢复。缺少可信关联的随机 `.before` 不猜测配对；不完整旧记录可以展示不可恢复原因，不能标记旧数据完整兼容。旧记录没有可靠 after 摘要、二进制 before 或路径归属时，须记录具体缺失和安全恢复条件，作为未验证／受限兼容继续跟踪，不静默覆盖当前文件。

### 7. SDK 与界面

补齐既有 action／envelope，在全部核心守卫就绪后才移除 recovery unavailable 占位。公开 `RollbackResult` 保留冻结字段，增加 `completed/no_changes/conflict/partial/recovery_required` 等明确状态；失败或部分完成不得提示成功。

GUI 确认框捕获 checkpoint、project、session 和 revision，提交时复核选择；确认期间切会话、切项目或修订变化必须拒绝陈旧操作。完成后按响应刷新 recovery 与会话；partial 显示实际完成项与待修复项，不用一次重新打开会话掩盖错误。

当前终端 `/context rollback` 是语义资源回滚，不能复用为磁盘恢复。实施时先核对冻结命令与已声明入口，不顺便发明新的公开命令。

## 可独立提交的最小切片

所有实现切片当前均为 **待实施**。每片遵循“重读现状 → 聚焦失败测试 → 最小实现 → 相关构建与实际运行 → 更新证据 → 仅提交相关内容”；不得通过弱化断言取得通过。私有基础设施切片不提前广告未完整实现的公开能力。

| 切片 | 交付与最小文件范围 | 依赖 | 通过条件 |
|---|---|---|---|
| R0 基线 | 记录附件／AiO 批次提交后的实际 main、remote、diff、可用空间、写权限和构建目录；重读本文涉及代码。 | 当前附件／AiO 批次完成并提交。 | 保留全部无关未提交工作；区分历史结果与本次实测；不重发 Python。 |
| R1 私有账本与锁 | 新 `core/src/recovery.rs` 及聚焦测试；独立 DB、owner、操作身份、摘要、root leases、journal 状态。 | R0。 | 新建／重开、身份冲突、损坏与跨进程锁检查通过；既有 v7 session DB 无 schema 变化。 |
| R2 写前跟踪与检查点绑定 | `platform/src/lib.rs` 文件 save 钩子；`core/src/host.rs` 的归属、lease、预提问检查点、resume 绑定。 | R1；已提交的附件／resume 合同。 | 实际工具写入可查询准确 before／after；审批、停止、失败、重复 call 和 resume 无重复消息／操作。 |
| R3 安全恢复引擎 | RecoveryStore 的计划／预检／对账；`session/transcript.rs` 内部事务原语；必要的 `host/recovery.rs` 协调。 | R2；已有 context 与 transcript 恢复语义。 | 多文件冲突零改动、同路径聚合、新建删除、完整历史归档、配置保留、故障补偿与重启恢复通过。 |
| R4 冻结 SDK 与旧数据 | `core/src/lib.rs`、`host/recovery.rs`、prompt result 接线；受验证旧 JSON 导入与不可恢复诊断。 | R3。 | 真实 SDK 进程 getRecovery／确认恢复／重启通过；read_only、跨 owner、活跃进程和旧格式边界准确；不再返回虚假 unavailable 或成功。 |
| R5 Electron／终端入口 | UI `types.ts/core-protocol.ts/App.tsx`、Electron `core-actions.ts`；仅补已确认的终端入口。 | R4。 | 实际确认、取消、失败、partial、陈旧确认及切换会话正确；SDK 与 GUI 结果一致。 |
| R6 统一二进制与证据 | 相关 smoke 脚本、主计划与未验证／云端提示的执行记录；仅执行阶段更新。 | R1–R5。 | 聚焦回归、Clippy、release 与受影响真实进程检查通过；桌面暂存／包内／SDK／PTY 核对同一 SHA-256；未验证项逐条保留。 |

R6 后按既定授权复核分支、远端和差异，仅 stage／commit 本增量并直接推送 `main`。候选构建与主分支测试不能代替核心正式发行或完整验收。

## 必须保留的测试与实际运行门槛

| 维度 | 聚焦测试／故障样本 | 实际运行证据 |
|---|---|---|
| 文件正确性 | create／overwrite／editor 各操作；同路径多次变更；CRLF、Unicode、原始二进制、权限、长路径；新文件删除；空父目录边界。 | release SDK 用真实平台工具修改文件，核对恢复前后字节及权限。 |
| 路径与完整性 | `..`、symlink／reparse 漂移、非普通文件、损坏 checkpoint、损坏 before、目标内容或权限被外部修改。 | 在隔离测试根执行预检失败，确认所有目标零改动。 |
| 会话与作用域 | 同名 session 不同 DB、跨项目、AiO、同根不同 owner、同 session 多 executionRoot；其他 owner 后写，包括相同内容。 | 两个独立 SDK 内核和相关 Electron／PTY 竞争，确认拒绝且不损坏任一会话。 |
| 权限与停止 | 四档既有审批路径；确认／取消／拒绝；显式 read_only；活跃 prompt／queued task／AiO／terminal；停止与落盘门竞争。 | 真进程取消后无新文件操作、无迟到会话结果；既有已落盘结果账本准确。 |
| 崩溃与恢复 | prepared 前后、原子替换后未确认、部分 I/O、session commit 失败、commit 后全局确认前、补偿失败、第三种文件状态。 | 隔离子进程在明确故障点退出，再启新进程对账；保存原失败记录，不盲重放。 |
| 幂等与并发 | 同 call 同参数、同身份不同参数、重复 rollback、恢复后新工作、陈旧 revision、并发修改历史。 | 重启与重复 SDK 请求不会重复用户消息、操作、归档或恢复事件。 |
| 会话语义 | 完整原始历史归档可恢复、配置版本与任务身份保留、压缩 projection 恢复、AiO 追加分段、resume 复用检查点。 | 恢复后再次发出 provider 请求，核对正确上下文；JSON／导出核对完整历史。 |
| 旧格式与界面 | 冻结格式样本、缺失归属／after、导入失败与重复导入；GUI 成功／失败／partial／陈旧确认。 | 旧数据副本导入与重启；真实 Electron 点击确认、取消、切项目／会话并检查状态。 |

本地 HTTP 夹具只能证明协议、工具及路由行为，不替代真实供应商兼容性和模型质量。暂停新增长时间基准及扩展评分的既定约束继续生效；不要以此省略构建、聚焦回归或真实进程验证。

## 完成记录规则与待决问题

- 当前仅能标记“设计文档已落盘”；R0–R6 未实施、未测试，不填写通过数量或假设二进制身份。
- 每片提交后记录实际 commit、执行命令、结果、证据目录和延期项；失败记录保留，修复后追加结果。
- 全部实现与本机门槛通过后可标“磁盘恢复功能增量可用”；跨平台、旧数据覆盖、包内及原计划完整门槛未满足时仍不得标“完整验收完成”。
- 当前合同已明确消息和受跟踪文件恢复，不重复询问该目标或已确认模型策略。能由源码／格式／运行检查解决的问题先检查。
- 只有检查后仍存在会改变产品行为或范围的选择才询问，例如要求覆盖未跟踪的任意命令副作用、无法验证归属的旧记录强制恢复、覆盖外部修改或放宽 read_only。默认均不越过现有安全边界；不得为了继续而静默选择破坏性行为。
