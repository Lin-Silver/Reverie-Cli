# Reverie CLI Rust 3.0.0 进度与完整发布缺口清单

> 文档导航修订（2026-12-12）：[主计划、专项合同与历史证据入口](README.md)统一说明各文档职责。下文旧‘当前’、接口数、原件路径和保留要求均属于各自日期；2026-12-11 部分原件已按单独授权退役。历史通过、授权和仍在运行的描述不能推定为今天状态；当前验收须绑定实际候选。官方 Cubism 已移除的决定优先于旧要求。

**2026-12-13 基础版范围更新**　[九项首发重点与 Gamer 边界](gamer-basic-release-scope-20261213.md)优先于下文冲突表述。Gamer 完整运行时、四部作品、类型矩阵及配套独立导出留作后续目标，不阻塞 3.0.0。首发保留既有入口、数据兼容和权限回归，核验随包内容与许可。后台控制及其余适用验收要求不变。

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制及其它适用要求保持。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

核对日期：2026-12-05，America/Denver。项目：G:/Reverie/Reverie-Cli。

## 1. 结论与统计口径

当前处于“Rust 主体已大量实现、增量集成与完整产品验收尚未结束”的阶段，不能表述为仅剩打包，也不能表述为所有功能尚未开始。

按 2026-12-13 的首发范围，P01–P22 及 P25 共 **23 个工作包、115 条原始编号**。原 25 包/125 条中，P24 已移除，P23 的五条完整制作目标转为后续工作。原编号保留以便追溯，既有明确延期和专项追加按各自合同执行。各包工作量不同，条目涵盖开发、集成、验收和发行，不能等权计算完成率。

另有可机械复核的接口差异：冻结 SDK 基线 union 为 110 项，当前 Rust core ACTIONS 为 112 项；二者交集 67 项，45 项为 Rust 新增声明。旧 union 中 43 项不在当前 Rust core ACTIONS，其中 42 项是原 Python dispatcher action，另一个 releaseView 已有 Electron 本地处理。**接口总数增加不代表旧功能迁移完成；也不能把 43 个未声明入口全部等同于 43 个独立未实现功能。** 第 4 节逐个列名；这些接口属于第 5 节工作包，不再重复相加。

基础版统一交付九个重点方向，保留正式性能质量、四平台、真实 DPI、同一候选包 AiO 四路连续 7,200 秒和其它适用要求。Gamer 未完成的制作能力应明确披露。已交付的入口、权限、数据和兼容性仍需回归。

本次为进度盘点：未修改产品源码，未运行新构建、性能测量、桌面控制或发布；所有测试数字均为实际读取的历史收据。本次新做了源码/接口比对和历史候选输入摘要核对。没有调整其他会话的 Goal、提交、推送、标签或发布状态。

## 2. 核对基线及证据强度

- 分支：main；HEAD：d3bfcd1983572b29fc43f2b49ae35c310bd760da。
- Rust Cargo 与 UI package 当前版本均为 3.0.0-dev。
- 工作区有大量既有 tracked/untracked 修改；不能只用 HEAD 判断现有实现。
- 最近主工作区 union 构建收据：.runtime/rust-3.0/full-release-resume-20261205T014533Z/opencode-main-validation-attempt01/build-summary.json。
- 该收据原生 EXE SHA-256：6d459b74081da67d358b04f658508889d06823f63c1acc250459925787feceda；UI build：ffd113efe6d2f868。
- 本次独立重算收据所列 598 项源码与 1.txt/2.txt 两项输入 SHA-256，均无缺失、无摘要漂移。
- 该候选 fmt、release Clippy、release workspace tests、release build、UI typecheck/core-types/tests/build 共 8 项 exit 0；Rust 合计 416 passed / 3 ignored，UI 840 passed / 1 skipped。忽略或跳过项不自动视为通过。
- 这些只证明该源码候选对应的构建和测试范围。不能替代真实外部服务、全部运行流程、四平台实包、真实 DPI、性能质量或正式发布。
- AiO 的旧候选 a03 summary 明确 passed=false、remaining_runtime_passed=true；17 个剩余运行场景及读回有成功证据，但原生桌面焦点门没有关闭。后续同源 union 的焦点复测也失败，不能把旧候选成功部分推广为最终 AiO 通过。
- Custom C1 的 78 passed / 2 ignored 与 34 个进程属于隔离存储切片；主内核 SDK/GUI 完整 Custom Provider 尚未接通。C2 最新 release check 仍有三项编译错误。
- BG 最新对话记录比计划更晚：自有原生窗口已移入非活动桌面 2，目标 GUID 有独立读回；窗口枚举成功但返回空列表，快照和截图分别返回 APP_NOT_FOUND。这里只取得窗口移动的有限证据，没有完整后台交互通过证据。计划中“目标尚未移入”的旧快照不能覆盖这条更新。

## 3. 已经实现或已有明确本机增量证据的部分

以下“已有”均不等于完整正式发布验收通过。

| 功能域 | 已有实现/进展 | 仍须区分的边界 |
|---|---|---|
| Rust 架构 | protocol/core/context/platform/cli 五个 crate；原生 CLI、JSONL SDK、常驻内核、Electron 与滚动终端接同一内核 | 不是全部旧接口已迁移，也不是四平台最终产品完成 |
| 请求协议 | OpenAI Chat、Responses、Anthropic Messages、Gemini；JSON/SSE、工具回合、部分输出、取消及输出前重试 | 真实厂商、账户、模型与完整异常矩阵未完 |
| Provider | standard、ModelScope、NVIDIA、OpenCode 已有 Rust 路由及对应目录/模型配置增量 | Custom source 尚未进入完整主链；OpenCode 新 union 运行验收未闭合 |
| 会话 | 原文持久化、作用域配置、resume/fork/确认 rewind/归档、压缩与 handoff、上下文投影、GUI Markdown/JSON 导出 | 消息回退、上下文投影恢复与磁盘文件回滚是三件事 |
| 附件 | 四协议图片/媒体映射、来源根与 source_id、摘要校验、纯附件排队恢复、文件选择器/Composer/重启读回 | 未实现媒体字节快照；原文件缺失/篡改仍拒绝；全部真实多模态服务未验 |
| Context 结构检索 | 原生扫描、Git ignore/linked worktree 定向修复、多语言语法、符号/作用域/引用/依赖、路径/词法/CJK、证据预算 | 全部语言构造、历史/记忆、完整解析与竞态/大规模压力未完 |
| Context 语义 | 实际 E5/BGE CPU 推理、FP32/通用 INT8 基本链、持久向量/HNSW、混合融合与重排、结构/语义监听追赶 | 正式冻结质量、受控延迟、量化质量与四平台推理未通过 |
| 资源生命周期 | 显式安装/激活/旧任务固定版本/回退/卸载；Windows 映射 DLL 占用后持久清理记录、重启展示与显式重试已有证据 | 全部签名/故障/并发/平台和安装器未验 |
| Skills/Motion | 发现/优先级/固定正文/按需资源、持久 pins、8192 字符目录公平预算增量、内置 Motion 及受控入口链路 | 历史“取消预算限制”记录已被后续公平预算任务更新；完整所有模式/真实模型遵循/平台未完 |
| 市场与插件 | 四来源目录、手动源基础、插件信任/启用/更新/原子激活/回退/取消；损坏 current、占用与恢复有 Windows 定向证据 | 全部来源、组件、签名、健康与强制中断矩阵未验 |
| MCP/Connector/LSP | Rust 管理与本地夹具、资源/提示词、OAuth 回调/刷新/凭据恢复的受控流程、LSP 驱动基础 | 模拟授权不等于真实公开服务账户授权；非 Windows 后端与完整协议未完 |
| Atlas | 原生交付编排的 11 个动作、文档/任务/检查点/证据快照等 | 复杂真实研究/实施工作流、模型判断质量未完 |
| Writer/WStyle | serial_novel 九动作、章节原文/控制卡/连续性、六张风格卡、组合/审阅/提取、失败恢复 | 完整长篇/文学/连续性质量与最终四平台流程未完 |
| AiO | 应用级持久主线与任务、四路调度基础、记忆更正删除、主角色/worker 权限、询问/审批/取消/停止/冷启动显式续接、归属与消息唯一性增量 | 当前前台焦点门未过，完整真实自主执行与最终包两小时稳定性未过 |
| 浏览器 | Chrome in Reverie 复用 Electron Chromium；独立 profile、隔离视图、页面观察/输入/截图、上传下载及持久存储基本链 | 特殊下载、跨源 iframe、崩溃恢复、真实登录、纯 CLI 分发未完 |
| Computer Use | 固定原生组件、UIA、截图/坐标点击/拖拽、审批/只读、互斥及取消的 Windows 定向链 | 不能等同于桌面 2 完整后台控制；完整平台、DPI、物理键盘仍缺 |
| 已闭合定向修复 | WStyle 超长 TEMP、项目存储碰撞、ModelScope 旧会话固化、附件双根恢复、插件取消/回退、语义清理、普通询问退出恢复等 | 不把这些旧问题重复列成“尚未实现”；最终统一候选回归仍必要 |

## 4. 冻结旧接口中尚未注册进 Rust core 的完整名称

核对方法：从 tasks/rust-3.0/sdk-protocol-baseline-v1.json 取冻结 action 名，逐项对照当前 crates/core/src/lib.rs 的 ACTIONS。该文件在 dispatch 前拒绝不在 ACTIONS 的入口。下表是公开 Rust 接口缺口，不断言内部所有相关能力都不存在。

| 归属 | 数量 | 原 Python action |
|---|---:|---|
| Custom Provider / P07 | 5 | addCustomProvider、updateCustomProvider、deleteCustomProvider、refreshCustomProviderModels、selectCustomProviderModel |
| 磁盘恢复 / P08 | 2 | getRecovery、rollbackCheckpoint |
| RATS 注册来源 / P02 | 5 | ratsAddEngine、ratsRegisterProvider、ratsDefineCustomProvider、ratsRemoveCustomProvider、ratsRemoveRoot |
| RATS 状态与启用 / P02 | 5 | ratsDescribe、ratsState、ratsStateCached、ratsSetEnabled、ratsSetProviderEnabled |
| RATS 任务 / P02 | 5 | ratsTasks、ratsTaskStatus、ratsTaskLogs、ratsTaskEvents、ratsTaskCancel |
| RIU 视图 / P03 | 4 | getView、setViewState、updateViewModelContext、callViewTool |
| 子代理 / P04 | 2 | getSubagents、getSubagentRunLog |
| 图像模型与电脑图像 / P01 | 4 | getImageModelSources、refreshImageModelSources、selectImageModel、resolveComputerImage |
| Token/价格统计 / P01 | 3 | getTokenStatistics、exportTokenStatistics、setTokenPrice |
| 会话检索/项目数据 / P01 | 2 | searchSessions、deleteProjectData |
| 命令/探测/变更/引导/插件 / P01 | 5 | listCommands、probeProviders、getFileChanges、steerPrompt、callPluginTool |
| 合计 | 42 | 这些是待迁移或需证明等价兼容入口的旧 Python action |

另有 releaseView 不在 Rust core 清单，但 ReverieCli-ui/electron/main.ts 已本地撤销视图/释放宿主并返回 view.released；不能把它报成完全没有实现。RIU 所需其余 Rust 视图入口仍未接通，Electron 保留 UI/宿主代码不能作为整个 RIU 已迁移的证据。

RATS 在本仓库中的含义是多 Provider 的 agentic-tool runtime/service layer，RTP 是其版本化工具协议；不是 Rust 语言简称，也不只指 Engine。这里列的是 Reverie CLI 客户端的既有集成迁移；不把独立 Reverie Engine 的研发纳入范围。

## 5. 基础版 3.0.0 的 23 个工作包（另保留 P23 后续目标及 P24 移除记录）

### P01 旧版辅助功能与公开接口补齐【明确有接口缺口】

- [ ] P01.1 接通 Token 使用统计、统计导出、模型价格设置及实际累计/展示/重启一致性，不能仅保留 UI 按钮。
- [ ] P01.2 接通会话搜索、确认式项目数据删除；保持活跃任务保护、作用域隔离、取消及数据不误删。
- [ ] P01.3 接通文件变更查询和命令目录；普通命令、插件命令的来源/参数/权限与实际调用一致。
- [ ] P01.4 接通图像模型来源、刷新、选择和 computer image 解析；明确支持的实际生成/读取链路并验收，不以普通文本模型列表替代。
- [ ] P01.5 接通 Provider probe、运行中 steerPrompt 和 callPluginTool 的旧公开合同；验证审批、取消、错误及 GUI/TUI 真调用。

### P02 RATS/RTP 客户端迁移【Rust 原生入口缺失】

- [ ] P02.1 迁移五个来源/注册/移除接口，兼容原设置和自定义 Provider 描述。
- [ ] P02.2 迁移五个状态/描述/启停接口，保留服务发现与用户明确启用边界。
- [ ] P02.3 迁移五个任务列表/状态/日志/事件/取消接口，验证运行与重启生命周期。
- [ ] P02.4 核对 RTP 握手、身份、请求 ID、schema、结果摘要、权限和工具发现；跨平台降级必须明确，不能只迁移页面。
- [ ] P02.5 用实际 CLI/SDK/Electron 与可用服务验证客户端闭环、失联/取消/重启；独立 Engine 本身的研发继续排除。

### P03 RIU / MCP Apps 交互视图【宿主已有，Rust 完整链缺失】

- [ ] P03.1 迁移 getView、setViewState、updateViewModelContext、callViewTool 的 Rust 状态与调用链。
- [ ] P03.2 完成内联、全屏、画中画的真实打开/切换/关闭与尺寸/状态保留。
- [ ] P03.3 完成 project/session/run/view/revision 归属、权限和网页隔离；旧引用及伪造身份拒绝。
- [ ] P03.4 验证视图工具调用、审批/询问、取消、切会话、崩溃/重启与资源释放。
- [ ] P03.5 保留已有 Electron releaseView 本地处理，明确与 Rust 生命周期的等价合同，用实际视图验收而不是只检查类型声明。

### P04 子代理、Skills、Hooks、命令与 LSP 完整迁移【部分实现】

- [ ] P04.1 完成 Rust 子代理本体、插件代理及既有调度共用链；补齐 getSubagents/getSubagentRunLog、日志、模型选择、权限、取消和恢复。
- [ ] P04.2 在最终候选验证完整 Skills 来源/模式/fork/pins/自动轮转与真实模型遵循；保留已完成的公平预算、Motion、完整正文和资源原字节行为。
- [ ] P04.3 完成内置与插件命令/事件/Hooks 的统一注册、参数、记录；Hooks 默认关闭、首次确认与新增权限暂停。
- [ ] P04.4 完成 Context/LSP 的服务器发现、显式信任、项目与内容版本、诊断/定义/引用、超时及退出；核对适用外部运行时。
- [ ] P04.5 完整验证并发代理/命令/Hook/LSP 的作用域、审计、失败、重启及四平台；仅“子代理计次”延期，不据此省略子代理本体。

### P05 AiO 统一候选与真实自主运行【主体已有，当前门未过】

- [ ] P05.1 查清并解决当前原生窗口 focus 与 aioObserve 前台读回不一致；按原断言取得完整通过，不能用返回 success 替代实际命中。
- [ ] P05.2 对最终统一候选复验执行/自动验收阶段 Answer、Cancel、Stop、重复退出、冷启动不重放、显式继续、原 worktree 及真实文件副作用。
- [ ] P05.3 验证 owner/runType/acceptance 绑定、事件归属、Sidebar 状态与完整消息数；原始输入、执行输出及副作用均唯一。
- [ ] P05.4 完成真实模型判断、主角色/worker 边界、长期记忆及更正删除、四路调度、主动执行/观察和完整故障终止矩阵。
- [ ] P05.5 使用同一最终发行候选包单次连续运行 7200 秒 AiO 四路；八小时只作额外观察，不能拼接短时运行。

### P06 OpenCode、四种客户端预设、普通会话计次【代码已集成，完整验收未闭合】

- [ ] P06.1 最终主 union 验证实时 API 目录、进入管理/手动刷新请求、权威空列表、未知 modality/协议、旧选择缺失、失败显示 stale 且禁止新选。
- [ ] P06.2 验证 Reverie CLI/OpenCode/Codex/Claude Code 四预设的目录/普通/流式/工具后续/压缩共用请求头；认证/必需头与六个动态身份头不可被错误覆盖。
- [ ] P06.3 验证“计次模式”默认关闭、默认 N=95；只按持久原始 assistant 消息计数，成功 compact/handoff 才推进边界，fork/rewind/失败/取消/无进展正确；替代 70% 普通触发而保留 82% handoff 与容量保护。
- [ ] P06.4 绑定最终主候选完成 SDK/HTTP/ConPTY/Electron 设置和目录交互、context usage/help、密钥不进历史、第二进程与 SQLite/原文独立读回。
- [ ] P06.5 收口未定位的 Anthropic SSE 多一次 retry、120 列标题截断、设置原始 key/模型裁切/toast/换行及最终可见状态证据；匿名 Big Pickle HTTP 429 如实列限制，不推断可绕过额度或权限。

### P07 Custom Provider 原生迁移与首次写入 L2【隔离切片已有，主产品未完成】

- [ ] P07.1 审查并整合 C0/C1：L1/L2/L3 兼容读取；纯读取不写；新项 L2，首次显式新增/编辑/选择/刷新保存时将当前作用域整份 custom 转 L2，保留未知字段及原字节备份/恢复。
- [ ] P07.2 完成 C2 真 core 投影：修复当前三项编译错误，覆盖无 index 新作用域、pending 检测、缺失原件身份、配置/会话捕获、旧继承会话固化与 global/workspace/AiO 隔离。
- [ ] P07.3 完成 Chat/Responses/Anthropic/Gemini 四协议的目录、URL/version、认证、模型能力、参数、超时、流式/工具、取消和密钥脱敏实际请求验证。
- [ ] P07.4 接通五个 Custom SDK action、source=custom 模型选择、现有 GUI 与终端 /provider 管理、probe 和显式离线模式；目录失败/空结果/草稿与错误语义正确。
- [ ] P07.5 完成仅 custom Chat 适用的 reasoning 分级降级及有界进程内记忆；不重放已开始流/工具；补齐逐文件/索引提交失败、冲突、取消、重启、恢复和最终统一候选验收。

### P08 磁盘检查点恢复 R0–R6【设计已有，实现待做】

- [ ] P08.1 R0/R1 固定已提交依赖基线，建立独立恢复账本、owner/run/call/摘要、执行根 shared/exclusive lease 与恢复日志，保护原 v7 session schema。
- [ ] P08.2 R2 将实际受跟踪文件工具写前 before/after 字节、权限和状态落账，绑定用户轮次前检查点，resume 复用原身份。
- [ ] P08.3 R3 全量冲突预检后安全恢复；覆盖多文件/同路径合并/新文件删除/其他 owner/外部修改/补偿/幂等/崩溃对账及 partial/recovery_required。
- [ ] P08.4 R4/R5 接通 getRecovery/rollbackCheckpoint、可信旧格式导入及确认式 GUI/终端；只有完整完成才 success=true，陈旧确认/只读/活跃任务均不得绕过。
- [ ] P08.5 R6 独立进程故障注入与真实文件/权限/SQLite 读回，核对 SDK/PTY/Electron/包内同一二进制；明确 command_exec、插件/MCP/Writer 等未跟踪副作用边界，不能宣称全工作区任意撤销。

### P09 Context Engine 完整功能与一致性【主体已有，功能矩阵未完】

- [ ] P09.1 完成正式语言/文件矩阵：所有相关构造、导入/别名/类型/引用/依赖及文档/配置/小说/游戏资源专用结构；不把少数语法样本当全语言支持。
- [ ] P09.2 补齐 Git 历史、项目长期记忆、指令发现、依赖扩展、完整任务预算、压缩、缓存失效与查询到组装的链路。
- [ ] P09.3 完整验证 ignore/linked worktree/嵌套仓库、变化/删除/重命名/元数据替换、持久修订与内容摘要；已修本机用例保留，不重复宣称缺实现。
- [ ] P09.4 验证监听四平台、网络文件系统、事件溢出、Git/缓存噪声、大语料取消/暂停/恢复与结构/语义追赶。
- [ ] P09.5 完整验证查询快照、竞争写、旧代际保护、取消/关闭的模型/线程/数据库释放、故障与重启恢复。

### P10 语义资源、ORT、跨平台推理【本机真实链已有，关键平台受阻】

- [ ] P10.1 核销资源显式安装/离线导入/激活/回退/卸载/待清理重试及首次 Electron 安装超时；各入口进度与失败须准确。
- [ ] P10.2 完成资源固定版本/摘要/签名、坏模型/坏图/中断/跨进程租约/并发及旧任务固定版本的完整故障矩阵。
- [ ] P10.3 四平台完成实际本地 CPU model session 与推理、按需加载/预热/卸载、GPU 失败明确回退 CPU；不能用下载或 DLL 加载替代模型推理。
- [ ] P10.4 取得固定 ORT 1.31.0、commit 402979ac1bef89dcd55add41eaa7277c407599eb 对应的可信源码及依赖，完成 Intel macOS 同版本构建、ABI 与 E5/BGE 推理；保持发布阻塞而非擅换版本。
- [ ] P10.5 完成官方原生包数字签名验证、所有目标库与模型/tokenizer/量化工具的来源及适用许可材料；已有包哈希不等于签名通过。

### P11 Context 正式质量与量化对照【未取得正式通过结论】

- [ ] P11.1 解决冻结语料从 1588 变为 1587 文件的完整性阻塞，绑定原固定内容/位置/摘要；不得少一个文件仍当正式同语料评分。
- [ ] P11.2 正式冻结 48 题各 30 次：basic Recall@10 不低于 Python 21.8750%，hard 至少 15.2604%；严格执行最多72行片段、12000 token 预算、前10去重及完整证据覆盖合同。
- [ ] P11.3 记录 nDCG@10 的一对一匹配观测与各领域波动；它不是新的硬门槛，不能恢复已取消的相对提升要求。
- [ ] P11.4 对 N04 候选窗口/词法/HNSW/融合/重排和未入 top10 的证据定位损失；有证据需改实现时修复并重验，不能把探针重排当实际产品成绩。
- [ ] P11.5 完成默认通用 INT8 与 FP32 的实际召回/排序质量对照和 ANN 召回损失验证；诊断 50%/27.3438% 不算正式通过。

### P12 正式性能与轻量指标【诊断数字已有，硬门槛未过】

- [ ] P12.1 在严格可比数据/功能/硬件/线程/缓存下，启动、完整结构索引、基础检索的 median 与 p95 均不超过最终纯 Python 2.5.5 的50%。
- [ ] P12.2 基础检索按固定16题完整批次，冷/预热各30批；核对同一扫描集合、无外部负载污染、完整上下文组装终点与原始样本。
- [ ] P12.3 Ryzen 5 5600X、GPU off、单查询、N=16、预热完整语义链 CPU p95≤2000ms；已有外部负载下4534.7536ms不算通过，先受控测量再定位需优化部分。
- [ ] P12.4 同功能比较桌面空闲进程树内存、同格式安装包/解包体积和无索引冷启动，均不得退于 Python；Linux/两种Mac完整解包体积补测，语义与Gamer成本单列。
- [ ] P12.5 完成启动/扫描/解析/序列化/传输/排序/上下文/数据库成本分解及 CDP/Node inspector/追踪开销；正式包未插桩 wall time 判定，不靠延后必要工作缩短计时。

### P13 Provider、真实模型与多模态全矩阵【本机协议已有，真实服务未完】

- [ ] P13.1 四协议在实际服务、账户/Key/环境变量与代表模型上验证目录、选择、普通/流式/工具请求、参数和认证，不以 loopback 代替。
- [ ] P13.2 完成 NVIDIA（含 Nemotron 3.5 Super VL）与 ModelScope 的真实服务/图片解码/模型能力及旧会话隔离验收；当前 picker/路由/SQLite本机成功单独保留。
- [ ] P13.3 全部适用图片/视频/音频/附件 fresh/resume/fork/重启/双根与媒体协议；未知/不支持 modality 明确拒绝，缺失/篡改原件保持拒绝。
- [ ] P13.4 完成限流/失败/断流/重试/取消/输出后不可重放与不确定副作用恢复，保留部分输出和真实送达状态。
- [ ] P13.5 四平台账户/凭据/配置与会话/默认/global/workspace/AiO 选择隔离、秘密脱敏及实际厂商差异全部逐项读回。

### P14 Atlas、Writer/WStyle 真实工作流与质量【原生主体已有】

- [ ] P14.1 Atlas 完成代表性复杂研究/资料组织/计划/实施/验证/交付链；记录 heuristic coverage 与独立真实验收的区别。
- [ ] P14.2 Writer 完成代表性长篇、章节推进、原文/长度/连续性/时间线/伏笔/导出及实际完整结项。
- [ ] P14.3 WStyle 完成真实模型风格遵循、组合、审稿、提取、引用真实性和复制内容拒绝；固定卡存在不代表文学质量已验。
- [ ] P14.4 完成真实输入下三次失败修复、redo/export失败、未知/损坏状态、Unicode与重启恢复，并保护源稿与旧修订。
- [ ] P14.5 最终同候选 SDK/TUI/Electron/正式包工作流与代表平台复验；WStyle长TEMP已修复，不把旧缺陷再次算作未实现。

### P15 四市场、手动来源和通用插件生命周期【基础与多项修复已有】

- [ ] P15.1 完整安装并实际使用 Anthropic官方插件、Anthropic Skills、OpenAI Plugins、MCP Registry，以及手动 Git/清单URL/本地目录/离线包。
- [ ] P15.2 完成各布局/组件的发现、安装、注册、命名空间/重复去重、配置与模型/权限映射、依赖和许可展示。
- [ ] P15.3 完整验证来源身份、内容完整性、发布者数字签名、schema/入口、平台/ABI/协议兼容、路径/链接、新权限/依赖/条款、健康检查的正反矩阵。
- [ ] P15.4 最终候选验证原子激活、旧任务版本、回退、损坏current/previous、占用、并发、强制中断、重启、取消和失败不反向破坏已提交状态。
- [ ] P15.5 完成应用级安装/项目级启用、显式信任、默认自动更新、权限扩大暂停、Hooks首次确认及外部运行时/缓存管理；GUI/TUI状态与真实注册一致。

### P16 MCP、Connector OAuth 与系统凭据【受控流程已有，外部与平台缺验收】

以下保留原编号。Connector/F 及其相关 UI 的专属部分按原决定延期，普通 MCP、插件及适用的授权与凭据要求继续执行。

- [ ] P16.1 完整 MCP 传输/发现/工具/资源与模板/提示词/客户端能力声明，验证启动健康、调用与关闭。
- [ ] P16.2 用真实公开 MCP 服务账户完成发现、PKCE、适用客户端注册、浏览器授权与实际受保护工具调用。
- [ ] P16.3 验证刷新、过期、取消未完成授权、重启恢复、重新授权、撤销、清本地凭据/API Key及失败重试，区分本地清除与服务端撤销。
- [ ] P16.4 验证 Windows 及非 Windows 系统凭据后端、来源信任、最小暴露、日志/模型上下文脱敏与异常恢复。
- [ ] P16.5 最终 SDK/TUI/Electron/包内连接管理、错误/离线/缺依赖/健康状态及并发作用域验收，模拟 token 和本地服务不代替真实授权。

### P17 旧数据、会话、记忆和恢复兼容【多项增量已有，完整迁移未完】

- [ ] P17.1 对旧配置、会话原文、Provider、记忆、任务、Writer Cards、插件与相关索引实施一致性备份和字段/未知内容保护。
- [ ] P17.2 在实际旧数据副本迁移后启动、使用并演练恢复，明确二进制/格式回退边界；备份文件存在不算恢复完成。
- [ ] P17.3 最终候选验证 fork/确认rewind/归档/GUI与CLI导出、项目/会话搜索删除和跨作用域切换，消息ID/原文/配置/草稿准确。
- [ ] P17.4 完成普通压缩/handoff/同ID续接、手动context六动作和记忆注入/修正/删除的真实模型及多平台生命周期；上下文投影不代替磁盘回滚。
- [ ] P17.5 覆盖大旧库、损坏、磁盘不足、进程崩溃、并发/owner冲突、只读与取消；所有未知或不可恢复数据明确报告，不静默重置。

### P18 Chrome in Reverie 浏览器组件【基本真实链已有】

- [ ] P18.1 完成跨源 iframe 内部操作、目录上传、blob/POST 下载等未覆盖能力及实际落盘校验。
- [ ] P18.2 完成真实账户登录、专用持久/临时profile、重启接续和数据隔离，不把系统Chrome登录态或MCP授权混用。
- [ ] P18.3 完成跨任务继续原标签、多进程共享profile的锁与归属、旧观察失效和页面变化验证。
- [ ] P18.4 完成宿主/renderer崩溃、临时下载清理、取消/交付不确定、关闭与恢复，不自动重放有副作用请求。
- [ ] P18.5 纯CLI按需浏览器组件及其他平台交付、包内启动、隔离/权限/DPI与实际网页效果验收，不能只靠Electron开发宿主存在。

### P19 滚动终端、分块粘贴与真实键盘【明确未解决宿主场景】

- [ ] P19.1 解决 Windows bracketed-paste marker 跨 ConPTY host write 分块时丢失/误提交；低层system与bundled对照仅是调查，产品TUI接入/宿主合同仍需闭合。
- [ ] P19.2 保留合法0~及原文，覆盖marker/正文任意分块、Unicode与CRLF、Enter前不提交；不得剥字符、改输入或放宽断言。
- [ ] P19.3 真宿主/物理键盘验收 Enter/Shift+Enter/Ctrl+J/AltGr/中文IME/CJK/Emoji/粘贴/补全/秘密录入和运行中输入。
- [ ] P19.4 验证真实scrollback、原文复制、长/多行流式与最终一致、终端resize、菜单/管理面板和异常退出状态恢复。
- [ ] P19.5 POSIX光标报告/碎片粘贴及Windows/Linux/macOS完整终端矩阵；所有管理功能与同内核权限、询问、取消和恢复一致。

### P20 紧凑UI与完整GUI产品交互【新增样式尚未实施】

- [ ] P20.1 U0b 补足足量会话/模型可计数基线、完整设置滚动区域和可用合成服务的正常/错误状态对照；已有两视口12张U0a截图保留。
- [ ] P20.2 U1 默认字体/元数据/行高/按钮输入框/间距统一收紧，处理后置CSS覆盖；不能只切现有compact字号或缩放整个窗口。
- [ ] P20.3 U2 顶栏、导航、会话树、模型菜单、消息/活动和Composer前后密度与真实点击/输入/发送/停止/恢复验证。
- [ ] P20.4 U3 设置/AiO/Custom/Context/市场/插件/Skills/MCP/恢复/任务/SubAgents/工作台/弹窗的正常与空/错/离线/更新状态；保留固定页面顺序、切页草稿和权限流程。
- [ ] P20.5 U4/U5 全主题/字号/小窗口与长中文路径、键盘焦点/IME/四档真实DPI、最终build/实包无裁切重叠和误点击；补齐询问1–3选项/自定义/多选/明确提交与回答/授权分离、运行/冷启动恢复及渲染复制矩阵。

### P21 系统窗口、四档真实DPI与平台执行【本机基础已有】

- [ ] P21.1 同一最终程序在真实100/125/150/200%单屏缩放下验证普通/最大化/吸附窗口、点击/拖拽、原图与返回像素缩放。
- [ ] P21.2 运行中缩放/位置/尺寸改变及物理边界不变场景拒绝旧截图，再观察后命中；保持遮挡检查与线程DPI上下文恢复。
- [ ] P21.3 验证Snap/Snap Layouts、虚拟桌面、焦点、菜单/弹窗、后台任务、窗口移动/最小化/恢复和目标退出。
- [ ] P21.4 补齐Computer Use其他视觉协议、整屏捕获、真实系统快捷键、外部自动化竞争、macOS辅助功能授权和Linux桌面会话。
- [ ] P21.5 完整原生命令/文件/工具链与传统编码、动态脚本、系统级隔离、进程组逃逸/Windows Job失败、停止超时与后代回收；实际效果与权限/只读守卫一致。

### P22 Windows低占用后台控制及最多5桌面【新增必需功能，原型尚未通过】

- [ ] P22.1 完成BG0–BG3机制调查及原生/Electron关键原型；窗口移动后固定组件APP_NOT_FOUND的问题须取得可观察/可截图的真实后续证据，区分Shell虚拟桌面/Win32 desktop/独立会话/UIA/应用局部输入/宿主全局输入。
- [ ] P22.2 非活动桌面2实现观察/截图、单双右击/滚动/真实拖拽、快捷键/选区/撤销保存、菜单/模态/文件框/重建恢复、CJK/Emoji和真实系统IME组合/候选/提交/取消。
- [ ] P22.3 维护者同时使用桌面1时不抢指针/键盘/前台/剪贴板/IME；Rust内核落实target/PID/实例/窗口/桌面身份、旧ref拒绝、禁止偷偷physical/focus回退、权限/AiO主角色边界、取消/超时/崩溃/释放与不确定送达先读回。
- [ ] P22.4 新增computer_*创建桌面能力：可靠计数，数量≥5/计数失败/能力不确定时副作用前拒绝；锁内重计数、4→5与并发单赢家、返回GUID/数量/送达状态、不切宿主桌面、不盲重试；外部程序创建不自动删除。
- [ ] P22.5 BG4–BG8接SDK/TUI/Electron/电脑模式/AiO，明确具体常用应用/版本/框架/场景；实测整个控制树私有内存/峰值工作集/CPU/启动/磁盘并单列被控应用，回归前台与最终实包。不得退化为UIA填表版或未经决定引入必需完整VM；Codex单独接入不代替Reverie交付。

<a id="p23-gamer"></a>

### P23 Gamer Rust运行时、完整类型矩阵与四作品【后续目标，未验收】

[2026-12-13 决定](gamer-basic-release-scope-20261213.md)将本节完整制作目标留到首发之后。保留以下原始要求和历史状态，基础版仍回归现有入口、权限、旧项目与数据兼容，检查实际交付内容。

共同要求：保留旧场景/预制体/项目/存档合同；独立按需Rust运行时；冻结23类型×3维度共69个组合的适用性，适用项实际配置→系统→运行→导出，不事后改N/A；四作品各约10–30分钟、完整结局、存档、新进程/目标系统独立运行及资产许可。

- P23.1 接入已选成熟Rust游戏/物理栈、旧数据与行为组件；完成渲染/输入/音频/动画/UI/物理/存档/验证/打包及69组合矩阵，当前workspace/lock尚无Bevy/Rapier依赖。
- P23.2 完整2D平台作品：关卡推进、碰撞、失败/重试、完成、菜单、音效、存档及独立导出。
- P23.3 完整2.5D探索作品：场景、探索目标、交互、进度、完成、菜单、存档及独立导出。
- P23.4 完整3D竞技小游戏：控制、战斗、敌人/回合、胜负、音效、设置、进度及独立导出。
- P23.5 完整Galgame：分支/结局/角色演出/回看/快进/设置/存读档/独立导出；不依赖官方Live2D/Cubism即可完整通关。旧Python sample、别名或检索语料不算四完整作品。

### P24 官方 Live2D/Cubism【REMOVED_BY_USER，不再适用】

2026-12-12 按用户确认从 3.0.0 范围移除。P24.1–P24.5 的 Native SDK/Core/Framework、Rust 控制/C ABI/渲染、演出能力、官方插件生命周期及运行库/模型导出/许可要求全部撤销，不再安排实施或验收，也不再作为发布阻塞。保留 P24 编号供历史引用，不标记功能完成或验收通过；其余工作包和验收结果保持。详见[范围修订](live2d-scope-removal-20261212.md)。

### P25 唯一四平台发行候选、正式发布流程与公开交付【未完成】

- [ ] P25.1 首发必需功能集成后冻结唯一来源提交和候选，运行完整Rust fmt/Clippy/release tests/build、UI完整tests/typecheck/core-types/build及对应SDK/HTTP/PTY/ConPTY/Electron/独立文件数据库读回；旧切片成绩不得自动认证新候选。
- [ ] P25.2 完成Windows x64 CLI/安装器/便携包、Linux x64 CLI/AppImage/deb、macOS arm64及x64 CLI/DMG，以及必需资源、独立语义、官方插件和实际随包的 Gamer 组件（如有）的构建和启动。
- [ ] P25.3 真实安装/升级/便携/干净环境/旧数据接续、包内无第一方Python运行依赖、组件许可/NOTICE与资源齐全；Defender缺失资源保持事实，不擅自以不完整包声称全资源通过。
- [ ] P25.4 完成核心正式release workflow：main/合规v3.0.0 tag、相同来源SHA的Test CI和已验资产守卫、最小发布job写权限、Python归档隔离；现有build-core-release.yml仍只有contents:read的候选构建上传。
- [ ] P25.5 版本从3.0.0-dev切到3.0.0并纳入最终候选验收，审查精确依赖闭包、源码/commit/tag/架构/大小/SHA256/内核与许可清单；满足当时授权后main提交推送、正式tag、草稿复核/公开、公开下载摘要及真实启动核验，完成文档/发布记录，不新建未请求PR。

## 6. “3”明确追加的七项要求

| 追加项 | 当前状态 | 剩余归属 |
|---|---|---|
| 现有OpenCode来源的Rust接入与实时目录 | 36路径delta已并入主工作区；隔离SDK/HTTP/ConPTY/Electron及重启有证据；主union构建通过 | P06最终主候选运行及异常/视觉收口 |
| 四种客户端请求头预设 | 已有实现、隔离实际HTTP/GUI证据，不能理解为认证或限额绕过 | P06最终全链与协议/动态头回归 |
| 普通会话计次模式 | 已实现，N=95、默认关闭；普通会话持久边界/生命周期有证据 | P06最终候选、异常与可见状态；子代理计次延期 |
| Custom首次显式写入全作用域迁移L2 | 维护者已明确语义；C1隔离78测试/34进程通过 | P07真core、无index、四协议/五action/GUI/TUI/恢复 |
| 更紧凑默认UI | 计划与U0a两视口12截图已有；新密度样式未实施 | P20 U0b–U5 |
| Windows低占用后台电脑控制 | 调查/自有原生原型/窗口移桌面2有限证据；观察截图APP_NOT_FOUND，完整交互未通过 | P22 BG全链与资源/产品验收 |
| AI新建虚拟桌面且同时最多5个 | 需求和拒绝/并发/不切桌面合同已登记；工具未实现 | P22.4 |

前序追加且继续保留的增量：四档权限与Auto Check严格调用ID、Chrome in Reverie与独立profile、终端ModelScope启用范围和模型删除命令、Skills公平目录预算与内置Motion受控入口、NVIDIA及VL图片链、ModelScope旧会话固化、手动context/会话生命周期/GUI导出、附件双根与纯附件恢复、询问退出/显式续接、插件取消/回退和语义清理恢复。这些已有不同程度实现与本机证据，不能因“3”未重述就丢弃，也不能重算为全新未开发功能；剩余验收分别在P01–P25。

## 7. 不应混入本次必须补做的范围

- 冻结的纯Python2.5.5遗留四DPI/八小时/文学等，不重新列作Rust开工前置；Rust对应门槛仍保留。
- 独立Reverie Engine项目本身、3A/Unity/UE后续路线不在本次实现范围；本仓库既有RATS/RTP客户端兼容仍在。
- 子代理计次支持已明确延期至3.0.0首版之后；子代理本体/日志/生命周期没有一并延期。
- 物理多屏、八小时AiO、nDCG是额外观察；正式单屏四DPI、7200秒四路、Recall及性能硬门槛没有豁免。
- 完整VS Code扩展宿主、Monaco/OpenVSX或第五市场并未因此成为本次承诺。
- 给Codex另做CLI/Skill/MCP接入只是后台控制后续复用方向，不能替代Reverie产品入口。

## 8. 建议的关闭顺序及当前发布阻塞

1. 先关闭P05当前AiO焦点及统一运行门，保留已完成的归属/消息/停止修复；P06在主union取得全部最终运行证据。
2. 完成P07 Custom原生集成及P08真正磁盘恢复，同时按第4节补齐遗留公开接口；不能只围绕最新OpenCode批次开发。
3. 推进P04/P09/P13–P18完整功能与外部服务；补齐P02 RATS、P03 RIU和辅助接口，避免总计划大标题掩盖具体入口缺失。
4. 推进 P20 紧凑 UI 与 P22 后台控制的原型和验证。P23 完整制作能力后续跟踪，首发核对已有行为及实际随包资产。
5. P10 Intel ORT固定源码、P11语料完整性、P12性能、P19粘贴、P21真实DPI等保留独立硬门，不能用测试全绿替代。
6. 最终P25统一冻结后重新验全部受影响链，P05同最终包连续7200秒，通过全部必需项后才进入正式发布。

12 月 5 日记录的首发缺口包括：缺失旧Rust公开接口、AiO焦点实证失败、Custom未完成、磁盘恢复未做、后台控制原型未通过/创建工具未实现、紧凑UI未实施、Intel ORT固定源未取得、冻结语料缺失、正式性能质量/全平台实包/真实DPI/7200秒未通过，以及正式发布workflow未实现。不是“再测一遍就能发”。

## 9. 主要可复核来源

- 对话“3”：01a24365-144c-7ed1-b71a-caeca4c2885f；已读API近期消息及该会话原始rollout的用户要求/答复。采用其完整统一发布计划、L2决定、紧凑UI、后台控制及最多5桌面追加，不执行历史Goal指令。
- 根Plan.md、tasks/rust-3.0/plan.md、UNVERIFIED.md；较新顶端记录优先于历史条目，UNVERIFIED编号86不等于86个当前未完成任务。
- tasks/rust-3.0/sdk-protocol-baseline-v1.json；ReverieCli-rs/crates/core/src/lib.rs ACTIONS与dispatch守卫。
- ReverieCli-rs/crates/core/src/models.rs：当前source允许standard/modelscope/nvidia/opencode；Custom未接入完整选择链。
- ReverieCli-rs/crates/core/src/modes.rs：Gamer名称可识别，但guidance仍明确full workflow未迁移；Cargo workspace/lock未有Bevy/Rapier；Cubism已移出范围，不再作为依赖缺口。
- ReverieCli-ui/electron/main.ts：releaseView本地实现；其他视图请求仍依赖核心；.github/workflows/build-core-release.yml为候选构建。
- tasks/rust-3.0/custom-provider-migration-plan.md、checkpoint-recovery-plan.md、ui-density-plan.md、background-computer-control-plan.md、continuation-20261128.md至continuation-20261203.md、phase4.md、native-modes-notes.md、docs/RATS_RTP.md。
- .runtime/rust-3.0/full-release-resume-20261205T014533Z/ 下progress.md、gamer-native-cubism-review.md、opencode-main-validation-attempt01、custom-c1-projection/REPORT.md、custom-c2-projection/evidence/check-after-absent.log、foreground-controlled-diagnostic等。
- .runtime/rust-3.0/opencode-client-compaction-20261204T043126798Z/continuation-identity-tui-20261204/ 下non-ui-verification-summary.json、ui-final-20261205T031605232Z/final-ui-verification-summary.json。
- .runtime/rust-3.0/aio-main-20261205-a03/summary.json；1.txt/2.txt旧续接要求，原件未修改。
