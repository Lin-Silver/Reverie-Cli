# Reverie CLI 3.0.0：Rust 内核重写、上下文引擎、扩展市场与完整产品交付计划

**2026-12-12 新增 3.0.0 UI 必需范围：** Markdown 命令/脚本块 Copy + 三角形 Run，一次点击打开侧边用户终端并从回复所属项目根目录执行。用户已确认 Shell 及 Python/JavaScript 等脚本、优先复用同项目空闲终端，否则新建。以[GUI 唯一详细合同](gui-tui-completion-design-20261205.md#markdown-command-run)及[MD-RUN 新增验收](gui-tui-acceptance-20261205.md#markdown-command-run-acceptance)为准；当前仅登记需求、尚未实现或验收。

> 文档导航修订（2026-12-12）：[主计划、专项合同与历史证据入口](README.md)统一说明各文档职责。下文旧‘当前’、接口数、原件路径和保留要求均属于各自日期；2026-12-11 部分原件已按单独授权退役。历史通过、授权和仍在运行的描述不能推定为今天状态；当前验收须绑定实际候选。官方 Cubism 已移除的决定优先于旧要求。

**2026-12-13 基础版范围更新**　[九项首发重点与 Gamer 边界](gamer-basic-release-scope-20261213.md)优先于下文冲突表述。Gamer 完整运行时、四部作品、类型矩阵及配套独立导出留作后续目标，不阻塞 3.0.0。首发保留既有入口、数据兼容和权限回归，核验随包内容与许可。后台控制及其余适用验收要求不变。

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制及其它适用要求保持。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

**2026-12-05 新增完整后台控制：** [Windows低占用后台电脑控制 BG0–BG8](background-computer-control-plan.md) 为完整Rust3.0新增必需范围，主交付为Reverie既有 `computer_*` 工具及SDK/TUI/Electron/电脑控制模式/AiO主角色。维护者桌面1正常交互，目标非活动桌面2完成原生与Electron的真实拖拽、快捷键、系统IME、模态等完整交互，宿主输入／焦点／指针／剪贴板／IME全过程不受自动化干扰；UIA设值、局部composition、移动窗口到另一桌面都不能替代。追加 `computer_create_desktop`（名称暂定）：AI 可请求创建 Windows 虚拟桌面，创建前可靠计数，桌面总数最多5个；计数≥5／超限／计数或创建不可靠时必须无副作用拒绝，不可切换宿主前台。先调查及难点原型，再选路线、内核策略、产品集成、全树资源实测与真实验收；不默认新增完整VM，重大系统依赖／资源／范围变化须凭具体证据询问。A/B/C及其余原产品、四档DPI、四平台、Context、Gamer 既有能力回归、7200秒和发行门槛全部保持，不用后台能力核销原项。当前完整能力未实现、未验收；用户已创建两个桌面，Shell/WTS身份读回见独立计划，既有设计继续作为调查起点。

**当前执行约束（2026-12-04；UTC 2026-12-05）：** 当前 active Goal 要求先闭合 A，再推进 B／C 和完整验收；未经新的明确授权不推送、不发布。此约束优先于下文历史发布授权。UI 紧凑排版仍为必需范围；U0 首次测量因合成夹具 owner 映射错误失败，未取得有效截图，不能关闭 U0。A 桌面焦点门、主 union 同候选验收及 C2 编译失败分别记录，不用旧收据交叉认证，详见根 Plan.md（仅本地记录） 与 [UI 计划](ui-density-plan.md)。

## 2026-12-04 完整发布实施入口（覆盖下文历史时效性状态）

维护者已批准根 Plan.md（仅本地记录） 的完整八步路线：完成全部 Rust 产品、硬门槛和唯一四平台候选后，直接 main 推送、v3.0.0、Release 草稿复核及正式发布，不先发核心版。OpenCode/四客户端请求头/普通会话计次是额外批次，子智能体计次延期至首版之后，其余必需项不删减。冻结 Python 和独立 Reverie Engine 不在实施范围；旧“无推送/发布授权”或“暂停验收”保留作历史。

**2026-12-04 UI 追加要求：** 完整 3.0.0 发布前完成更紧凑的字体与排版，参考 Zcode／Codex 方向；同步收紧按钮、输入框、导航／列表／菜单、Composer、设置及功能页尺寸与留白。保留正文可读性、字号偏好、主题、焦点和点击精度，不仅缩文字或整体缩放。按 [UI 紧凑排版计划](ui-density-plan.md) 的 U0–U5 实施，取得前后截图／尺寸／同屏条目数、窗口／主题／字号、四档真实 DPI、实际交互和最终 UI 实包证据。当前已规划未实施，纳入最终候选冻结前必需范围。

本轮现状核对（工具 UTC 2026-12-05 04 时段）：AiO精确41路径已本地提交d3bfcd1；上一主native e14d37dd／UI eec05c61完成构建与17组剩余实际场景／独立读回，Stop记录数9且消息各一次；原生桌面focus未投递仍开放。审查后的OpenCode36路径已精确整合，三处union保留AiO owner与记录数修复，另2007项文件／缺失状态和输入保持；当前新主fmt／release Clippy／release workspace416 passed、3 ignored，release build／完整UI及实际SDK／HTTP／PTY／Electron仍待完成。Custom C0/C1为独立存储证据（C1 78 passed、2 ignored／34独立进程），C2真实core集成继续；ConPTY／深路径归档未整合。紧凑UI目前规划与只读测量准备，未实施。完整Context正式成绩、Gamer／许可、终端／DPI／四平台／7200秒和发行均开放，原失败不抹除。详见根入口和 [未验证清单](UNVERIFIED.md)。

2026-12-04 UTC 05:22 当前执行状态覆盖后文旧快照：完整 A–D Goal active，main/04ad592，A 仍未验收或提交。38 路径 AiO 精确投影在三项原审查修复后，又由真实运行发现取消边界文案回归及手动控制事件缺失 assistant_id；取消修复在 attempt05 通过原生 280 项／3 ignored 与 release，但完整 UI suite 有一项原 15 秒超时，745 passed／1 skipped。原四项测试单独重跑通过且门槛不变。包含 owner 最小修复的新 attempt08 正以 attempt06 验证，完整 UI 采用单 worker；新候选 Electron 矩阵、物理副作用独立读回及依赖闭包提交均待完成。完整范围与下文验收门槛保持，不能用旧候选或局部通过替代。
### 完整恢复版，纳入纯 Python 2.5.5 重发与工程收整前置

2026-12-03 当前实施入口为仓库根 Plan.md（仅本地记录），实际逐批记录见 [当日续接](continuation-20261203.md)。维护者允许已验证、依赖完整的相关本地提交，无推送／发布授权；完整目标与以下门槛保留。2026-12-04 UTC：原生 7989ff97 / UI 47d78c22d118a16d 的自动验收七组及执行阶段三路径均通过真实 Electron 与独立读回，24 个进程正常退出、输入/输出稳定各一次；存储基础层精确投影通过 239 项 workspace 测试、3 ignored 与构建/实际存储进程后已本地提交 04ad592；AiO 37 路径投影正在独立验证，A 的提交门继续开放。Custom Provider 与 checkpoint 后续按依赖实施，完整 Goal active；旧候选保留为历史。

此前完整的 3.0 计划仍保存在本会话的计划卡片中，没有从仓库删除。上一版将 Rust 主计划压缩成了承接清单，遗漏了实施内容，不能作为完整替换版使用。

本版恢复原计划的架构、功能迁移、Context Engine、市场与授权、GUI/TUI、Gamer、性能验收和发布安排，并保留你之后确认的调整。项目收整和纯 Python 2.5.5 重发作为前置阶段，Rust 3.0 仍是本会话的主要目标。

**当前状态：最终纯 Python 2.5.5 已重发并冻结完整归档。根据维护者 2026-11-23 的最新决定，仅保留 `main` 和 `Reverie-Cli-py` 两个分支，直接在 `main` 推进 Rust 3.0 重写。本地执行基本构建、针对性行为测试和运行检查；其余验收列入 [未验证清单](UNVERIFIED.md)，由 [云端 Agent 提示词](CLOUD_VALIDATION_PROMPT.md) 承接，不再作为开始 Rust 实施的阻塞。既有结果、原失败和完整产品范围保留，未验证项不改称通过。**

### 续接执行计划（2026-11-28，Reverie3.0-u1／u2）

维护者已确认实施本节，并授权重新开启 Goal。完整目标、功能矩阵、原有质量门槛和独立组件范围继续以下文为准；本节只确定后续顺序，不替换完整主计划。状态分为功能增量可用、核心正式发行、独立组件完成及完整验收完成。暂停新增长时间基准和扩展评分，保留构建、聚焦回归及实际运行检查；延期验收逐条同步到 `UNVERIFIED.md` 和 `CLOUD_VALIDATION_PROMPT.md`，不改称通过。

接手基线：仓库 main，续接前 HEAD 8dd27a831dc426d9395e9a6e1ead8ab64ee7b022；本批改动保持未提交，未获得本批提交、推送或发布授权。Python 2.5.5 固定 070fa25b07692c90c56a6b00a9a969ff2abb7804，未跟踪的 Python 收尾资料单独保留。使用已有 D 盘 Cargo target；不清理无关文件。

| 增量 | 状态 | 实施与验收 |
|---|---|---|
| 1. Writer 与终端回归收尾 | SDK/终端与凭据夹具已验证；GUI/正式包完整验收未完成 | 历史 59cc 内核 modes smoke 16 项/55 HTTP 退出 0；原 session 34846 正常退出。connectors scoped 权限复验通过，原受限 vault error 5 失败保留。本批队列恢复修复后已重打 ce7c1e39666c6dec 并验证包内纯附件/GUI 发送及停止；Writer/终端的当前最终包完整验收仍待做。 |
| 2. ModelScope 旧会话隔离 | 功能已实现；当前树完整测试通过，外部模型/平台验收待做 | 沿用已确认的层级策略与备份/事务/幂等实现；之前最终 ModelScope SDK 实测为 13 项聚焦及 12 组/40 HTTP，真实供应商、其他平台与完整故障注入仍待验。 |
| 3. 手动上下文管理与检查点恢复 | 功能已实现；本机回归通过，磁盘 rollback 未做 | 原始消息与受管理投影分开；该增量当时 workspace 302 passed/3 ignored，当前批次总回归 310 passed/3 ignored。磁盘 checkpoint rollback 另列并待实施；真实模型与完整平台恢复仍待验。 |
| 4. 会话生命周期 | 核心实现和 workspace 测试通过；GUI 完整导出已完成本机验收，完整生命周期矩阵仍待做 | fork/确认 rewind/归档/export 已接入；会话回退不替代磁盘 rollback。GUI 导出使用 0c8710b3 内核与新 UI 851907f7dbfe8cba，普通/AiO 各 143 条消息、两种格式、原生目录选择/取消、伴随文件和 SQLite 不变通过，见 [导出验收](session-export-20261129.md)。旧 SDK/ConPTY 生命周期证据继续按实际内核区分。 |
| 5. 附件与多模态续接 | 本批实现与 Windows 组合/包内恢复验收通过；完整多模态矩阵未完成 | 当前 0c8710b3 内核：附件 11 项/25 HTTP、MCP 媒体 5 项/21 HTTP；Electron picker/Composer/双根/重启组合 8 项通过，总计 5 HTTP，历史消息及两张图片摘要保持不变。候选 ce7c1e39666c6dec 的三进程纯附件恢复仅 1 次 HTTP/1 条用户消息且不复制会话。SQLite 来源记录绑定原始根和完整 marker，不保存媒体字节；原文件缺失或篡改继续拒绝。详见 [2026-11-29 记录](continuation-20261129.md)。 |
| 6. AiO 原生桌面闭环 | 同一当前内核的 Windows 原生观察/主角色/输入/取消/重启检查通过；完整产品与长期验收未完成 | 0c8710b3 内核 AiO 7 项/37 次回环模型请求通过；Computer Use 23 项通过，含双内核互斥和取消 owner 后恢复。原前台失败与时间戳失败保留，不放宽安全或时间戳断言。Electron 完整主动调度、真实模型和 7200 秒稳定性等仍待验。 |
| 7. 原定完整范围与发行 | 未完成 | 逐项核销第一方迁移；完成 Context Engine CPU/可选 GPU 和独立资源、四市场与首发组件、Gamer 既有能力回归、四平台原生实包及正式发布守卫。独立 Reverie Engine 不在本仓库范围。 |

#### 本轮续接批次验收合同

2026-11-29 本批实现与本机验收完成。只读文件系统与 SQLite 证据澄清：失败历史图片仍存在于上一 run 的隔离执行根，错误是把历史 marker 绑定到新 run 根。现已用 SQLite 不透明 source_id 记录原始根与完整 marker，并在 begin_run 同一事务保存；重启、fork/resume 与完整 SQLite backup 保留来源。没有新增媒体字节快照；原文件缺失、同长内容篡改或来源伪造仍拒绝，不回退到新根同名文件。此前“等待快照/当前根二选一”已不构成本批阻塞，原失败继续保留为历史。

已完成顺序与检查：
1. 跨独立执行根与重开来源回归先失败，原始证据为 original-root-red.log；修复后 3 条来源专项回归包含于 310 passed 的 workspace 结果。
2. 可信 SQLite 来源映射验证 fork/resume、软删除及 backup 保留；未知/篡改来源、原文件缺失/同长篡改拒绝，旧 marker 保持兼容。
3. Rust/Electron 回归及真实 Windows picker→Composer→Provider→SQLite→第二进程恢复组合通过；核对整体 passed、消息/会话身份、历史 payload 与请求次数。
4. 同一来源重建候选并核对 asar/内核；包内三进程恢复、GUI、AiO 7 项及 Computer Use 23 项通过。原失败独立保存，完整 3.0 范围继续保留。

本轮只推进上表第 5、6 项，不缩减 3.0 全部功能与质量门槛，也不把 Windows 候选包称作正式发行。依赖顺序为：Rust 附件来源解析与历史媒体物化 → Electron 排队恢复 → 真实 Windows Electron/Provider/SQLite 闭环 → 同一源码重建候选 → AiO 原生窗口闭环。

- [x] **来源根一致。** project/reference/copy 与 execution/inline 分别从实际来源读取；新 marker 经 SQLite source_id 绑定首次来源，跨 run/进程继续使用原执行根。8 项组合检查验证原项目/执行根图片字节均正确，历史消息 payload/digest/ID/sequence 不变；未知或篡改来源、缺失/变更文件仍拒绝，旧 marker 兼容。
- [x] **纯附件排队恢复。** 空字符串 prompt 加附件、原始 durable-request 身份与 raw_prompt 比较回归通过。重建候选三次真实进程启动验证：原会话恢复一次，仅 1 次 HTTP/1 条用户消息，完成后重启不重放；无 prompt、错误类型、无附件空请求仍拒绝。
- [x] **桌面真实链路。** Windows 原生 picker→Composer→Rust→回环 Provider→SQLite 的外部 Unicode 图片、纯附件、fresh 配置/pins、双根同路径字节与跨执行根历史恢复通过。组合进程 PID 19776/7816，共 5 次 HTTP；恢复 completed，纯附件用户消息仅 1 条。
- [x] **重建候选。** 当前 build ce7c1e39666c6dec，asar 内 107 个构建输入及单独的 build receipt 一致；release/暂存/包内内核 SHA-256 均为 0c8710b3d8e19843337d73dfbc3d1df6640a02f531673dba6acf2176028eff47。536 个源码摘要及 1.txt/2.txt 未漂移，689 个已暂存文件与包匹配；唯一打包占位排除是已核对的空 .gitkeep，Defender 缺文件和全资源未验边界保留。包内三进程恢复和 GUI 通过；后续产品源码改变须重建验收。
- [x] **AiO 观察/行动闭环。** 当前 Rust 原生窗口观察→无工具判断→持久主角色→输入/读回/保存→重启通过；同批取消阻止后续写入，worker/Gamer 越权拒绝；独立双内核实测互斥。仅限本轮 Windows 受控夹具，不代替完整 AiO 产品/真实模型/长期稳定性。

当前证据更新见 [2026-11-29 续接记录](continuation-20261129.md)：Rust workspace 310 passed/3 ignored，Electron 627 passed/1 skipped，fmt/Clippy/release/typecheck/build/Windows unpacked 打包通过；所有本批验收项已完成。此前按该批次关闭 Goal 不代表完整 3.0 完成；维护者要求后，完整产品 Goal 已重新开启并保持 active，只有下文完整范围与原验收门槛满足才关闭。旧 2026-11-28、7721 内核与 dc96f 候选结果继续标为历史，不能认证当前候选或完整 3.0。

历史组合失败保留：`electron-attachments/case-9QcEkv/` 当时首阶段 6 项通过，恢复报历史媒体缺失；父脚本退出 1，整体 `report.json` 为 `passed:false`。旧 case-Rmhw7o 的首阶段 passed:true 不能作为整体通过。来源修复后的新证据为 sr-ea-retry/case-8rwxe2/report.json，整体 8 项通过；本轮更早的 source-root-electron-attachments/case-FohcaQ 在 renderer 初始化超时、未进入附件断言，原因未定，原日志和失败收据保留，未放宽超时或断言。

case-9QcEkv 的历史只读 SQLite 审核确认完整性 ok，原会话与 run 各 1 条，用户消息只由 3 条增加为 4 条、原 prompt/附件字段保留，run 明确 failed；不改写此记录。新组合及包内三进程恢复分别提供当前来源成功路径的独立证据。

聚焦验证使用 `cargo test --locked -p reverie-core` 中的附件物化用例、`ReverieCli-ui` 的 `electron/main-background-recovery.test.ts`、UI typecheck/build，以及 `scripts/verification/rust-electron-attachments-smoke.mjs` 的真实 Windows 运行。实施中若脚本/工作树状态与此合同不符，先检查实际调用链并更新合同，再继续；验证结果同步至 [本批续接记录](continuation-20261129.md) 与 [未验证清单](UNVERIFIED.md)。

#### 后续开发规划与检查

下列是本批之后的有序规划，不在本批完成声明内；每次先按当前源码重核缺口，涉及未确认的产品行为先询问维护者，再进入最小实现。继续保留下文完整矩阵和暂停新增长时间测评的决定。

| 顺序 | 后续工作 | 完成检查 |
|---|---|---|
| 1 | 核销第一方迁移缺口：NVIDIA 图片/视频、ModelScope 视觉能力、磁盘 checkpoint rollback、GUI 导出及会话流程 | 先明确各入口真实能力与拒绝语义；对应 Rust/Electron 回归、实际 Provider/文件/SQLite 请求和重启检查，不能把上下文恢复当磁盘回滚。 |
| 2 | 接通完整 Electron AiO 主动调度及真实模型行动链 | 真实观察→判断→主角色任务→受限行动→可见结果→取消/重启；逐项核对主动开关、worker/Gamer 权限、队列/桌面占用和持久化，回环夹具与真实模型结果分别报告。 |
| 3 | 完成 Context Engine CPU/可选 GPU、项目记忆与独立资源 | 保留冻结题集、原质量/延迟门槛和资源许可；先做针对性真实加载、索引、取消和恢复，完整性能/质量评分按既定延期安排另验。 |
| 4 | 四市场、首发扩展组件、普通 MCP 及适用的授权流程 | 检查真实安装/更新/原子激活/回退与权限；保留第三方来源与许可，不把目录发现当完整组件完成。 |
| 5 | 四平台原生实包、四档真实 DPI、多屏及 7200 秒稳定性 | 按下文原门槛逐项取得环境与收据；未执行的长期/物理检查保留未验证，不能用本机短时夹具替代。 |
| 6 | 正式安装包、完整资源与发行 | 核对候选来源/资产摘要、正式 workflow 和发布守卫；Defender 缺文件继续明确记录，不擅自恢复。获得发布授权后才精确提交/推送目标分支及发布，当前未执行。 |

ModelScope 固化采用启用前有效默认及现有脱敏快照格式，保留标准模型 profile_id；每个数据库使用事务补齐 runtime_config、revision 和 configuration_versions，保留消息、updated_at、选择、未读及其余元数据。已有 runtime_config 即使无效也不静默覆盖。复用配置锁保护读取旧默认至写入新默认，补齐或备份失败不切默认；最终配置写失败如实报告已有结果，幂等重试不撤销已固化快照。验证 global 跨项目及 AiO、workspace 隔离、旧 JSON、archive／deleted、重复启用及失败路径，并用实际回环请求和重启核对路由。

每个增量按检查→聚焦测试→最小实现→构建与实际运行→更新证据推进；提交/推送须有对应授权。最终构建、PTY、SDK、Electron 暂存及包内验证须核对同一二进制 SHA-256；本机模型夹具不能替代真实厂商兼容性或质量验收。获得 GitHub 发布授权后仅提交相关改动并直接推送目标分支（通常 main），不创建 PR；发布前复核远端、分支、来源及资产，不把候选构建当正式发布。中间批次只更新执行台账，不关闭完整产品 Goal；完整 3.0 只有下文全部交付及原门槛满足才称完成。

#### 完整 Goal 续接（2026-11-29，当前执行）

当前执行台账：`.runtime/rust-3.0/full-continuation-20261129/progress.md`。保留上述已验证附件／Electron／AiO 批次及其全部失败证据；GUI 导出、NVIDIA Electron、项目存储碰撞、Settings 指定状态和 Context exclude 监听已分别完成下列本机切片验证，继续后续完整验收，不因一个切片通过结束总 Goal。

1. **GUI 导出（本机功能及原生验收通过）。** 完整持久历史的 Markdown／JSON 导出已接通，使用显式项目、会话和 AiO owner；主文件及核心事件伴随文件放入所选目录下新建的唯一子目录。Electron 658 passed/1 skipped、typecheck、core-types、build 及真实 Rust→Electron→Windows 原生目录选择→磁盘 7 项通过；143 条原文超出 UI 的 60 条分页，四种导出全部字节与核心相同，取消/错误不报成功，SQLite 原始行和草稿不变。稳定菜单截图已检查。新 UI build 851907f7dbfe8cba 尚未打新实包；旧 ce7c1e39666c6dec 不能认证新 UI，详见 [导出验收](session-export-20261129.md)。
2. **NVIDIA 来源迁移（内核／终端／Electron 本机功能检查通过，完整验收未完成）。** 已接通命名来源、12 个 Python 目录及逐模型请求行为、脱敏快照、配置管理与来源限定刷新；release 内核 `1f2402e2` 的 HTTP 16 组／24 请求、NVIDIA ConPTY 5 组、ModelScope 12 组／40 请求及完整 TUI 19 组已有成功收据。workspace 333 passed／3 ignored、UI 660 passed／1 skipped 为此前保存结果，本轮未重跑这些套件。2026-11-30 实跑 `nv-electron-release/case-AKWCT7/report.json` 通过 6 组／3 HTTP：12 卡片、凭据脱敏、来源限定刷新且不激活、当前会话 MiniMax xhigh、显式工作区默认 high 后新会话继承、旧会话隔离和 SQLite 两条用户消息各一次；三张截图已检查。未改产品配置作用域：当前会话选择不能隐式改变新会话默认。隐藏 datalist、父 Git／磁盘不足及错误验收作用域的失败保留。仍需当前实包、真实服务、模型质量及完整 GUI 产品质量验收。详见 [NVIDIA 计划与证据](nvidia-migration-plan.md)。
3. **磁盘检查点。** 保留 `checkpoint-recovery-plan.md` 的 R0–R6 合同及其“附件／AiO 批次提交后”前置。当前没有提交授权，先推进独立任务，不擅自提交或把上下文恢复称作磁盘恢复；进入该前置时再请维护者决定。
4. **空间回收（三个路径已批准；debug 已不在）。** 维护者已批准项目内 `.runtime/rust-3.0/target/debug`（原盘点 1.60 GiB）、`ReverieCli-py/build/venv`（0.32 GiB）和 `ReverieCli-py/build/lib`（0.019 GiB）。历史只读预检见台账目录 `approved-cleanup-preflight.json`；此前助手的删除命令被自动审批以 `blocked by policy` 拒绝，没有成功执行删除。2026-11-30 读回确认 debug 已不存在，两个 Python 构建目录仍在；`.runtime`、当前台账和验收虚拟磁盘仍在。8,714,387,456 bytes 是先前 G 盘空闲快照；2026-11-30 02:28:55 -07:00 读回为 1,336,819,712 bytes，不能将差额归因为助手清理收益。不能扩展为整删 `.runtime`：保留用户输入、全部历史证据及其夹具／SQLite／媒体原文件、旧候选、虚拟磁盘及配置、参考树和 D 盘 target；只保留报告 JSON 不足以复验。`python-2.5.5-closeout/windows-clean-vm` 是指向 D 盘的 Junction，不递归清理其目标。`windows-final-active/vm-offline/acceptance.vmdk` 仍在，占 31,773,425,664 bytes，须连同 VMX/NVRAM 等保留。详细保留清单见 [runtime 保留说明](runtime-retention.md)。
5. **项目存储目录碰撞（已实现并通过 Windows 本机内核／进程验收，完整 3.0 未完成）。** 归属明确的旧目录原地复用；碰撞的新项目使用原名前 102 字符加既有 16 位 workspace 路径摘要；原 workspace ID／旧名算法不变。父目录原生文件锁串行认领，sidecar、会话 SQLite／旧 JSON 和 Context root 共同核对；未知／混合／损坏归属拒绝，失败切换保留当前 kernel/config/store。13 项定向回归 RED→GREEN，Windows 超长配置原子写 RED→14 项 GREEN；fmt、locked Clippy、workspace 347 passed／3 ignored 和 release build 成功。新 release SHA-256 `78d9e9bc412ae3bdb2b552bd7136005583b52c448fdb74567390eafeb381e2b5` 的存储 7／7 HTTP、ModelScope 12／40、NVIDIA 16／24、附件 11／25、MCP 媒体 5／21、NVIDIA ConPTY 5 组及完整 TUI 19 组均有通过收据；另行执行的 OAuth／LSP／MCP 原生 Cargo ignored 夹具分别 11／8／3 组通过，不能等同 release 或外部服务验收。未改冻结 Python，原始失败保留；ModelScope 夹具碰撞及 TUI SQLite 长路径已定因修正，未放宽断言。新内核搭配 UI dist `50f7524d703858d3` 的真实 Electron 原生复验 `long-path-final/electron-nvidia/case-t63RfR/report.json` 已实跑通过 6 组／3 HTTP，三张截图已检查；旧 Electron 收据仍只认证旧内核。新实包与剩余产品矩阵继续待验；该次运行的 Settings 顶部 AiOPanel 未样式化问题已在后续第 6 项单独修复复验。命令、身份和证据见 [存储碰撞计划](storage-collision-plan.md)。

6. **Settings 顶部布局（本机指定状态修复复验通过）。** 将 AiO 与配置范围移入现有 Settings 滚动区并匹配主题控件；旧 UI 布局 RED 保留。UI 全套 660 passed／1 skipped、typecheck、build exit 0，新 UI build `6503e6050b932035`；同 release `78d9e9bc` 的最终 Electron `settings-layout-20261130/settled/case-inEbC3/report.json` 通过 7 组／3 HTTP。默认及 1100×760 窗口等待动画结束后四边不溢出，36／30 px 点击高度与固定导航受测，两张布局截图已检查；现有 NVIDIA 凭据／推理／scope／旧会话／SQLite 检查保持通过。未重跑 Rust 套件，未重建实包，全部主题与 AiO 长内容状态未验；不是完整 GUI 产品签核。详见 [Settings 布局计划](settings-layout-plan.md)。

7. **Context exclude 原生监听（Windows 本机切片通过）。** 仅修改 `.git/info/exclude` 即可更新结构索引；Windows 改用单工作区根递归监听，避免 Git／源码子目录句柄阻止父目录重命名，其他平台保持原生布局并补齐必要的 Git 元数据目录。先保存 exclude 超时及 `.git`／嵌套仓库目录重命名 Access denied 的 RED，再通过两项原生 watcher 回归、fmt、locked Clippy、workspace 349 passed／3 ignored／0 failed 和 release build。最终 EXE SHA-256 `7bd1fd0912f8bb00a16680aafa1e3009e6ba1eea3b93ad43e5d11f605b2548bb` 的真实 SDK `final-sdk-anchored/case-F4r5A3/report.json` 通过 19 组，覆盖元数据父目录生命周期、嵌套规则、噪声过滤、暂停／真实重启／追赶、普通源码和 `.gitignore`；关闭后 SQLite 完整性与文件集合均受测。首次最终 SDK 的无锚定根规则导致 SQLite 预期错误，已用同 EXE 探针定因后仅将根夹具改为 `/source.md`，原断言和失败保留。后续同内核 Electron 通过 7 组／3 HTTP；独立 Windows 解包 build `6a4b0f98dee27e36` 通过包内 GUI 4 组及附件恢复 3 组／3 进程（1 HTTP／1 user turn／1 原会话），截图已检查。运行后读回 545 个源码摘要、输入、109 payload、689 暂存资源及三处内核均一致，详见证据根 `desktop-package-readback.json`。未重跑既有编译或长期测评；完整资源、正式安装器、真实厂商／模型质量、四平台、网络文件系统、事件溢出／并发、语义质量及完整 Context 继续开放，详见 [exclude 监听计划](context-ignore-watch-plan.md)。

8. **Context linked worktree（自研实现及 Windows 本机定向验收通过）。** 维护者选择自研，现由 Reverie 解析 gitfile／commondir，保留锁定 ignore 0.4.25、非 Git 工作区行为和原有规则匹配；不 vendor／升级依赖。扫描四项 RED、外部 watcher 超时和 Windows 重叠句柄重命名 os error 5 均保留；最终四项 watcher、fmt、locked Clippy、workspace 369 passed／3 ignored／0 failed 及 release build exit 0。新 EXE `abf530d910fe036f06d3a8dbc4e6a8386bf68705206057164600c248f8f6bba5` 的真实 Git orphan／separate 工作树 SDK 15 组及普通／嵌套仓库 SDK 19 组均 driver exit 0：元数据切换、旧根／Git 噪声零自动周期、info 重建、暂停／实际重启／显式恢复及两库精确文件集合受测。首次 SDK 的隐藏 gitfile EPERM 经无 watcher 副本复现，仅修 verifier 打开方式；原失败与诊断保留。1162 项基线及独立读回见证据根 `context-linked-worktree-20261130/final-readback.json`。详见 [续接计划](context-linked-worktree-plan.md) 和 UNVERIFIED 75；总 Goal active，其他平台、网络文件系统、溢出／完整并发、语义质量及新实包仍未验。

9. **失败卸载语义资源的租约保留（Windows 本机切片通过）。** 取消、其他 owner 占用和 active.json 写入失败不再提前丢弃原模型对象／共享租约；选择记录提交成功后才释放当前对象，独占或写入失败恢复原租约。三项原生回归 RED→GREEN，旧 7bd1fd09 实际 SDK 也复现写入拒绝后丢租约。fmt、locked workspace/all-targets Clippy、完整 core 315 passed／3 ignored／0 failed 和 release build exit 0；workspace 仍因第 8 项的两项 gitfile RED exit 101，不能称全绿。新 EXE SHA-256 `489b6a9c5576fc6d97be965f949cc5abcc0402980ea49b5fdfcf4663ff0a86e2` 的真实 SDK 5 组通过，4 个进程正常关闭，记录、目录、锁及解除故障后重试受测；825 项源码／脚本／输入摘要前后不变。微小 manifest 只用于 OS 租约，未加载真实模型；完整生命周期故障、四平台、新内核 Electron／实包和其他原始门槛继续开放。详见 [租约修复计划](semantic-removal-cancel-plan.md)、UNVERIFIED 76 及证据根 `semantic-removal-cancel-20261130/verification-readback.json`；总 Goal active。

10. **语义资源删除失败后的显式恢复（Windows 本机切片通过）。** 已按维护者确认的方案持久保存原 digest 与待清理目录；停用已提交后遇到重命名、部分删除或最终清账写入失败，重启只展示“等待重试删除”，用户确认后按当前 revision 重试。取消／旧 revision／租约占用不改变原记录和文件，路径穿越、链接和双目录歧义拒绝，未知旧残留不自动认领。原生与 UI RED 保留；完整 core 323 passed／3 ignored、fmt／locked Clippy／release 及 UI typecheck／core-types／build exit 0，UI 独立全套 662 passed／1 skipped。首轮 UI 10 failed／652 passed／1 skipped 和未处理拒绝保留，原因尚未定。workspace 仍仅第 8 项两项 gitfile RED（exit 101）。新 EXE SHA-256 `437fd00e812c922e8856e0ad0f55fa0a9f12f9b55619c7c2dda933bb27b561f7` 的真实 SDK 11 检查和 production UI `62ead7d83166fc31` 的两次 Electron 原生取消／确认重试均通过，截图已检查；随后同一 release 的 Windows ConPTY 两次终端启动通过 5 项检查，覆盖状态展示、默认取消后全字节不变与新状态响应、再次启动显式确认、终端显示空记录和 revision 7→8 后正常退出；0 模型请求／消息／task run，SQLite 完整性 ok。终端证据见同根 `tui-final/case-cJ0bwl/report.json` 与独立 `tui-verification-readback.json`，原失败及中间结果保留。每次接受的删除或重试仅递增一次 revision。完整并发／真实模型／四平台／新实包和原 47／50 门槛保持开放；详见 [恢复计划与证据](semantic-removal-recovery-plan.md)、UNVERIFIED 77 和证据根 `semantic-removal-recovery-20261130/verification-readback.json`。完整 Goal active，未清理、暂存、提交、推送或发布。

第 10 项补充（2026-11-30）：同一 `437fd00e` release 另通过真实 E5／BGE CPU 推理与映射 ORT DLL 的 6 项 SDK 恢复检查。三次顺序进程正常退出；首次卸载保留映射运行库并递增至 revision 8，重启只展示，原生 DLL 无删除共享句柄使显式清理失败后保留原 digest／quarantine 于 revision 9；再次重启仍不自动删，旧 revision 拒绝，显式重试清账至 10。基础检索持续可用，三库完整性 ok，0 模型 HTTP／消息／task run，原会话、全部模型字节／硬链接计数及产品／输入摘要不变。证据 `semantic-runtime-removal-20261130/case-pPZ6Rh/report.json`，首轮数据库表名误用的 harness 失败独立保留；详见恢复计划 Task 5。这里只新增该本机真实运行库链路，不核销完整并发／故障、模型质量、四平台或新实包，不重复既有构建或暂停的长期测评，总 Goal active。

11. **扩展损坏后的回退及冷启动恢复（Windows 定向产品进程已验证，完整 driver 退出仍有限制）。** 回退验证选中的健康 previous，保留损坏 current；只读技能状态显示 Plugin 诊断并保留管理入口，真实任务仍在消息／task 写入和模型请求前严格拒绝损坏内容。原生七项、完整 core 326 passed／3 ignored、fmt／locked Clippy／release build 通过；workspace 仍为第 8 项两项 Context RED。新 EXE `0990e6c0c11f97539d4282b0d4df8f42aaa4260ca8bd836cec52108eddf02563` 的真实 SDK 七组／三个正常进程通过；同 EXE 与 production UI `62ead7d83166fc31` 的三个 Electron、三个实际 ConPTY 产品流程及各自退出通过，取消全字节不变、精确 profile 同意与确认分开、revision 6→7／Hooks off、损坏目标拒绝及重启受测，截图已检查。原父 Node driver 因 ConPTY worker 挂起而被定向停止，最终收据 **-1**；最小真实探针确认退出策略修正后 exit 0 且无残留，但未重跑六个已完成流程，修正后完整 driver 正常退出仍待最终集成验收。SDK 首轮 SQLite 长路径及原始产品 RED 保留；产品／输入／UI／EXE 身份及 SQLite 独立读回见 `plugin-rollback-recovery-20261130/startup-verification-readback.json`。详见 [回退恢复计划](plugin-rollback-recovery-plan.md) 和 UNVERIFIED 29／30／78；完整扩展、实包、四平台及总 Goal 保持开放。

第 11 项补充（2026-11-30）：第 12 项最终 `1b367145` 内核已完整重跑回退 SDK 七组及三个 Electron／三个 ConPTY，五个回退截图已检查，父 driver exit 0。补齐的是新候选的完整退出证据；原 `0990e6c0` 的 -1 收据保留，完整扩展和四平台门槛仍开放。

12. **扩展提交前取消（Windows 本机定向验收通过）。** 将 CancellationToken 传入九个实际写入口，写锁等待可取消；同一锁覆盖新版本发布与激活记录提交，提交前失败只撤回本次新目录。另用原生 Windows 无删除共享读句柄复现 atomic_json 替换重试忽略取消的问题，现每次 persist 前检查取消，成功提交立即返回，原同步接口兼容。旧 EXE／原生和 mutation RED 全保留；fmt、locked Clippy、workspace 375 passed／3 ignored／0 failed、release build exit 0。最终 EXE SHA-256 `1b3671456f54f89a3794f6d6df16eb94d5d737bb7ab95d54396ca50a9b21fd89` 的五个完整 runtime driver 均 exit 0：九入口等锁取消、重试、重启及双 SDK revision 竞争共 19 检查，替换重试中取消 4 检查，回退 SDK 7 检查，取消 Electron／ConPTY 各两次和回退各三次。取消在占用解除前结束，记录／历史版本不变；正常重试只提交一次，完成后 stop=false。最终十张截图已检查；GUI 仍直接显示原底层取消／拒绝英文错误，文案质量单独继续。1166 项构建基线与输入、EXE、SQLite、空暂存、无候选残留及空间由 `plugin-cancellation-20261130/final-readback.json` 核对，限定范围作者自审见同根 author-review.md。详见 [取消计划](plugin-cancellation-plan.md) 和 UNVERIFIED 79；完整 29／30 矩阵、四平台、新实包及总 Goal 继续开放。两个已批准 Python 构建目录的删除再次被自动审批以 blocked by policy 拒绝，命令未启动、文件未删除；未绕过拒绝，未暂存／提交／推送／发布。

本次实现、最终二进制身份、302 项 workspace 测试、专用 MCP/OAuth/LSP 夹具及真实进程结果见 [2026-11-28 续接记录](continuation-20261128.md)。原失败、包资源限制和 D 盘启动失败独立保留；以下完整矩阵及原验收门槛不变。

13. **扩展取消状态本地化（Windows 本机 UI 切片已验证）。** `PluginsView` 只将十二种完整已知取消诊断及已观测到的 Electron `core:request` 包装映射为本地化状态；原始诊断仍可展开查看，未知／附加清理失败继续作为错误。`cancelled=true` 或点击停止后，操作在 Promise 结束前仍展示 pending。聚焦测试 38 passed，UI 全套 694 passed／1 skipped，typecheck、core types、build exit 0；build `d102104db62cea83` 有 >500 kB chunk 警告。既有 release `1b367145…` 的真实 Windows runtime report 通过两次 Electron 与两次 ConPTY，四个阶段 exit 0，检查停止／重试／重启；8 个 SQLite 完整性均为 `ok`，截图已查看。1166 项源码基线无缺失，1.txt／2.txt 不变。首个 core-types 默认 G 盘 target 调用 ENOENT 后改用已有 D 盘 target 通过；一次 surfaces smoke 参数准备和一次测试日志路径错误均保留原收据并已纠正。独立读回 `plugin-cancellation-ui-20261130/final-readback.json`。本切片未重打 Electron 实包，不签核完整扩展、全平台或完整 GUI 质量；总 Goal 继续 active。
14. **扩展失败摘要本地化与可访问诊断（Windows 生产 Electron 已验证）。** 未完成取消、拒绝及其他插件失败保留 `alert`，只播报中文／英文本地化摘要；完整内核诊断置于默认折叠且可展开的技术详情。失败与未知取消不会被误降为状态；取消正常完成仍沿用第 13 项状态呈现。完整 UI 696 passed／1 skipped，1311 翻译、86 模板 typecheck，core-types 一致性和限定 `git diff --check` 通过。当前 UI/Electron 在新目录构建，build ID `5658320504049cda`，未覆盖原 `dist`；release SHA-256 `5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a`。四个真实 Electron 阶段（zh-CN/en-US 的拒绝／原生重试／锁占用取消和冷启动）均正常退出；SQLite 完整性通过、消息及 task_runs 零行、窄窗无横向溢出，八张截图已检查。结果见 `.runtime/rust-3.0/plugin-errors-ui-20261130/runtime-short-sqlite2/case-tRX0EK/report.json`，任务记录见 `plugin-cancellation-ui-plan.md`。这是插件 UI 错误反馈切片，不表示扩展 29／30 完整矩阵、实包或 3.0 GUI 全面质量已完成；总 Goal 保持 active。

### 此前实施顺序（2026-11-27）

1. 在原生内核保留每个可隐式使用技能的目录摘要。取消目录整体的 8,192 字符限制，显式调用、固定正文、模式和同名遮蔽仍按现有规则处理。用超过旧上限的单元测试和实际发往回环模型的请求，逐项核对目录与发现结果。
2. 从维护者指定的原包引入 Reverie Motion。逐文件核对发布副本、原始许可和来源文件，确认原生程序旁和桌面打包目录都包含同一份资源。审查实际入口、传入路径、预览浏览器和导出依赖后，才将这个具体入口接入现有命令策略。
3. 用 release 二进制和 SDK 验证 Motion 的隐式发现、遮蔽、正文与资源、doctor、design、真实浏览器 preview、export、strict 拒绝及会话授权、read_only 和审计。保留 Rust 工作区测试和现有功能 smoke；本轮省去新增跑分与长期性能测评。
4. 接通四档权限的 SDK、终端和桌面设置。Strict 审批所有新工具调用，Normal 审批终端命令，Auto 对每项调用独立按 ID 取模型审查结果，Full Access 免交互审批。显式只读始终拒绝写入和命令。一次、会话、项目和全局授权中，普通工具按身份记住，终端须匹配命令及参数。验证跨运行和重启复用、换参数重新询问、跨项目隔离。Auto 的默认处理可选等待人工或直接拒绝；用真实 SDK 验证独立工作能够继续、待审批调用仅在批准后执行。
5. 浏览器继续接入 Electron 侧栏，默认使用 Reverie 专用持久 profile，支持临时会话，独立 CLI 按需启动同一组件。继续按第 5.1 节补齐其余可运行功能，完整交付时单独核对各平台和发行资产。

第 1 至 4 项已接入开发版。Windows 解包程序的 Skills smoke 核对了全部 26 个有效目录条目、Motion 的完整制作流程、命令审批和审计。四档权限、终端完整参数授权和非阻塞人工回退的行为记录见[权限说明](native-approval-notes.md)。

第 5 项已接入十四个浏览器动作，包括后退、前进、刷新、文件上传与下载。桌面侧栏和模型都能操作导航历史。Windows 已验证跨文档和页内历史、刷新网络请求、网页编辑、截图、过期目标拒绝、持久和临时配置。桌面和独立 CLI 共用 Electron 网页宿主。浏览器的入口和复验方法见[浏览器运行说明](browser-runtime.md)。

文件上传单独申请人工授权，下载沿用浏览器权限，Full Access 免交互，显式只读禁止传输。Windows 已实际核对服务器收到的文件字节、带 Cookie 经重定向的下载、拒绝、覆盖保护、取消和后台标签截图。开发提交 `8bc6c4d` 的 [Test 45925679239](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/45925679239) 六项通过。

6. Computer Use 已接入 15 个原生工具。Windows release 通过 SDK 在测试窗口完成控件查找、写入、滚动、勾选、选择和保存，并验证 Strict、只读限制及取消原生进程。打包来源、运行方法和边界见[桌面控制说明](computer-use.md)。
7. 已接入窗口截图、裁剪、缩放与模型视觉输入。Windows release 使用真实窗口颜色和回环请求的 PNG 字节验证了视觉与纯文本两条路径。
8. Windows 已通过截图坐标点击和拖拽验收。自有窗口的事件日志记录了实际落点；过期引用、窗口移动、遮挡和 Strict 拒绝均没有增加输入计数。两个独立 SDK 内核已验证同一桌面的占用、取消与恢复。纯文本会话也已验证由夹具注入的系统 Escape 取消原生等待。[桌面控制说明](computer-use.md)
9. Windows SDK 已在真实编辑框中聚焦、选区插入中文和 emoji，并核对了保存文件。指定窗口的普通组合键已通过 release 验证。Strict 拒绝后没有保存，授权后换用不同组合能选择单词或整行并读回；在目标处理组合键时取消任务，窗口收到释放事件并确认三个按键均已弹起。应用内 Escape 能关闭 WinForms 菜单、原生菜单和模态对话框，用户亲按 Escape 会停止桌面任务。当前普通组合键需要目标已在前台。四档物理 DPI 和跨平台正式发行沿用第 4、5 节的验收要求。[操作与复验方法](computer-use.md)
10. 标准模型的环境变量选择器已连到 Rust SDK。Windows release 和桌面表单实际验证了变量名建议、切换密钥来源、保存后保留上下文长度与自定义请求头，以及向回环服务发送认证请求。SDK 另测了四种模型协议。本轮验证使用独立测试变量。
11. Rust 终端可用 `/model add <id> <base_url> [api_key_env] [--provider <transport>]` 添加标准模型，默认使用 OpenAI Chat。验证时用同一模型名创建 OpenAI Chat、OpenAI Responses、Anthropic 和 Gemini 四份配置，按配置 ID 选中，逐一检查实际 HTTP 路径、认证头、请求体及终端收到的回复。各厂商的在线目录、账户登录和真实模型质量仍按第 2.3 节跟踪。
12. 桌面模型选择、目录刷新、上下文长度和图片能力使用标准配置的 `profile_id` 区分同名模型。编辑或删除前重新按配置 ID 查找当前记录。验收覆盖普通配置文件和 `provider_files.standard` 分文件、无 ID 的旧数据、确认框打开期间列表变化、工作区默认与已有会话的独立选择，以及桌面实际发出的 HTTP 请求。
13. 具名 ModelScope 来源已接通 Rust、SDK、终端和桌面。内置目录有 6 个当前模型，另保留 3 个旧模型供已有会话选择。终端从 `/modelscope` 进入，桌面在“模型与提供商”中设置地址和密钥来源。会话保存模型、思考档、输出上限和超时，连接及凭据由共享 Provider 配置解析。在线刷新按地址与凭据绑定目录，成功的空目录可以覆盖旧列表，刷新失败继续使用上次成功结果。
14. Rust 终端的 `/modelscope status` 显示当前模型、连接地址和凭据来源。`/modelscope key` 在遮罩输入框接受密钥或 `env:变量名`，`/modelscope endpoint` 可编辑或恢复默认地址。按维护者确认，`/modelscope activate` 切换当前会话，并设置以后新会话的默认来源，其他已有会话保留原选择。`/modelscope model <id>` 只切换当前会话。Windows release 的伪终端验收分别读取了三个会话的配置，并验证取消启用、两种凭据发起的实际请求，以及录入密钥期间到达的模型提问。[终端验收入口](../../scripts/verification/rust-tui-smoke.mjs)
15. 在 Rust 终端用 `/model` 查看标准模型编号，用 `/model delete <编号>` 或 `/model remove <编号>` 删除配置。确认框默认选中取消，并显示模型、协议和配置 ID。Windows release 已验证同名配置、确认期间移除前一项、目标被另一客户端删除和越界编号。删除当前会话使用的配置后，重启终端能打开原会话，重新选择之前发出的模型请求数为零；选择替代配置后，回环服务收到请求，回复写回原会话。[终端回归](../../scripts/verification/rust-tui-smoke.mjs)
16. 接通 Writer 的终端入口。`/mode writer` 进入当前会话的写作模式，`/wstyle` 复用 Rust 内核已有的风格卡、审稿和提取命令。验收使用 release 伪终端检查离线列卡、正文、小说绑定和带空格的样本路径。在线操作核对实际 HTTP 请求、章节引文、提取来源哈希、取消后的诊断文件及其他会话的模型与模式。补测审稿完成时已打开的模型菜单，以及模型配置被删除后仍能进入 Writer 使用本地卡片。[Writer 复验入口](../../scripts/verification/rust-modes-smoke.mjs)

第 15 项的终端夹具修复已在四个 Rust 平台复验。`bc2c13b` 的六个 CI 作业全部通过，Windows x64、Linux x64 和两个 macOS 架构均完成 Skills 与终端检查。[开发版 CI](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/46126408302)

功能提交 `4e29505` 的 Windows release、桌面暂存和解包 CLI 三处 SHA-256 一致。解包版隐式目录为 26 项、10,605 个字符；Chrome 156 生成 8 帧并导出三种文件。Cargo 有 172 项通过，3 个专用夹具由各自 smoke 执行，28 组原有功能 smoke 正常退出；具名 ModelScope、独立浏览器、Electron 侧栏和 Computer Use 状态也已复验。Linux CI 首次在第二个伪终端启动时缺少光标位置应答，夹具现为每次新进程恢复启动握手，启动后继续验证关闭应答时的正常输入。

Windows 解包内核 `dc97928` 的终端进一步实测了第 14 项的实际发送行为。启用当下的会话和之后从终端新建的会话均向 `/named/v1/chat/completions` 发送 Qwen 请求。重新打开的旧会话向 `/v1/chat/completions` 发送原标准模型请求。三次都核对了终端底栏、服务端收到的模型和鉴权、写回原会话的回复。同批解包 CLI 的隐式目录共 10,615 个字符，26 项各出现一次；真实 Chrome 完成 8 帧 Motion 预览和导出。Windows Cargo 通过 171 项，3 个专用夹具由各自 smoke 执行，28 组现有功能 smoke 全部通过。

两种新建命令 `/session new [name]` 和 `/new [name]` 都保留完整名称并继承默认模型。修复前，`/new "Alias session" 后续` 在数据库中只保存“后续”。修复后的 Windows release 通过真实终端创建了“Alias session 后续”，并核对了它继承的 ModelScope 配置。

旧格式兼容已用实际 SDK 导入复验：带有模型快照的旧会话继续使用原模型。缺少快照且标记为 `legacy-workspace-default` 的会话在接手实现中沿用默认来源。维护者现已确认：启用 ModelScope 前固定这类旧会话当时的有效模型；当前及之后新建会话使用 ModelScope。实现和新增验收按上方续接执行计划第 2 项进行，此决定不代表代码已完成。

第 13 项的 Windows 独立及桌面解包 release 分别通过了 28 次回环 HTTP 请求，覆盖内联和分文件配置、四个模型家族、会话重启、密钥切换、慢请求期间换地址、空目录和禁用来源。独立终端、实际 Electron 窗口及指定独立 ModelScope 审批模型也已验收。桌面在 Qwen 的思考菜单选择“低”后，服务收到 `/named/v1/chat/completions`、正确的鉴权和 `reasoning_effort=low`。这批使用本机夹具凭据，厂商账户、配额和线上可用模型按第 2.3 节继续跟踪。[SDK 复验入口](../../scripts/verification/rust-modelscope-smoke.mjs)

同批 Windows 解包 CLI 的普通请求列出全部 26 个有效技能，共 10,519 字符。实际浏览器完成 Motion 预览后，命令导出 CSS、WAAPI 和类型声明；Strict、只读和审计也通过。上一开发提交 `8d5b23d` 的四平台 Rust、桌面和文档共六个 CI 作业均通过。[Skills 验收入口](../../scripts/verification/rust-skills-smoke.mjs) · [上一提交 CI](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/46104855421)

复查 API 目录和内置目录冲突的情况时，`97c46af` 的解包 CLI 在 Qwen 已声明禁用思考后仍发出了 `enable_thinking=true`。现已改为遵守实时目录的能力声明。对禁用思考的 Qwen 和固定思考的 GLM，设置界面隐藏档位，实际请求省略思考参数。扩展后的 Windows release 检查发出了 34 次本机 HTTP 请求，并检查了两种配置布局。[复验脚本](../../scripts/verification/rust-modelscope-smoke.mjs)

`a9edb9a` 的 Windows release、桌面暂存和解包内核 SHA-256 均为 `9a02a3da5a1a44398f6efcb1ae4636a16976233bb3099e41609fe696fbcaa792`。解包版的隐式目录有 26 项、10,525 字符；30 个 Motion 文件与原包和 Git 对象逐一匹配，Chrome 156 生成 8 帧。独立及解包 CLI 均完成 34 次 ModelScope 回环请求。本机 Cargo 通过 171 项，3 个专用夹具由 smoke 执行，28 组现有 smoke 均通过。LSP smoke 首次在原生用例成功退出后读漏最终输出；改为等待子进程标准流关闭后，原有断言全部通过。打包 GUI 在 C 盘逐文件核对的 260 个桌面运行文件上完成了设置、选低思考档和发送消息。D 盘解包 CLI 原地通过，D 盘正常启动 GUI 时的 GPU 退出问题仍在发行验收中。[功能提交](https://github.com/Lin-Silver/Reverie-Cli/commit/a9edb9a7cb1e3e8cf29f8e9c3b7a3c013b8f2c7d)

第 12 项已在 Windows release 和真实 Electron 窗口复验。切换前的请求到达第一份配置的回环地址，切换后的三次对话请求全部到达第二份配置的地址。两种存储布局均通过旧配置身份恢复、目标消失时拒绝写入、删除前一行后保留默认模型，以及模型改名后重新打开会话的检查。手工写入重复配置 ID 时，按 ID 的操作会报告歧义。复验入口见[桌面 smoke](../../scripts/verification/rust-electron-smoke.mjs)和[Provider smoke](../../scripts/verification/rust-provider-smoke.mjs)。

分文件布局的回归还检查连续三次切换工作区默认模型，仅将选择写入主配置，逐字节核对 Provider 库存并比较备份文件列表。提交 `3ad8c41` 的 D 盘解包 GUI 在正常启动时记录了 Chromium GPU 进程退出码 `0x80000003`。将 260 个桌面运行文件逐一校验后放在 C 盘，打包 GUI 选中第二份配置，实际请求到达对应的回环地址。D 盘原地的解包 CLI 通过 Skills/Motion 全流程。

提交 `b2923f4` 的 Windows release 通过 164 项 Cargo 测试和 28 组已有 smoke，Cargo 单独标记的 OAuth、LSP、MCP 三项由对应 smoke 执行。四个平台均通过 Skills/Motion，六个 CI 作业全部成功。Windows SDK 在应用内关闭了两种菜单和一个模态对话框，随后继续任务。该批次的两次实体 Esc 人工验收都到时由 SDK 停止。[四平台 CI](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/46087861812)

Motion 的打包验收逐项核对安装副本中的实际文件名和 SHA-256。工作区外的入口在执行前也检查清单，并拒绝额外、缺失或被改写的文件。回归使用一个额外的无害文本文件覆盖旧版仅校验清单内文件的情况。

`c296323` 的 Windows release 和桌面解包内核 SHA-256 均为 `1085861d6de1bbe21f2da9aa45da1d0e3d37d6ff1c11e838518c22fd8b077f4f`。两者分别通过 17 项 Skills/Motion 检查，解包版的隐式目录为 10,427 字符、26 项。加入清单外文件后，SDK 在启动前拒绝了 doctor。还原原包后，doctor 执行成功，两次结果均有审计记录。实体 Esc 与应用内 Escape 已在同一解包内核分别验收，详见[桌面控制说明](computer-use.md)。

同一功能提交的本机 Cargo 通过 164 项，3 项专用夹具由 smoke 单独执行，28 组既有 smoke 全部正常退出。GitHub 的六个作业通过，Windows x64、Linux x64 和两种 macOS 均执行了独立 Skills 检查。[功能提交 CI](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/46090924125)

`7f17e62` 的 Windows release 与桌面解包 CLI 具有相同 SHA-256 `e3147a5056ff8adce388f6934317731beb23097c05a83909ed5bc913e71ad2a4`。两者均通过 17 项 Skills 检查。解包版发给回环模型的普通请求中，技能目录共 10,439 个字符，26 个有效技能各出现一次。Motion 在真实 Chrome 中生成 8 帧并导出 CSS、WAAPI 和类型声明。原包、仓库、release、桌面暂存和解包目录中的 30 个 Motion 文件逐一匹配。Windows Cargo 通过 163 项，另有 3 项由独立夹具执行。28 个既有 smoke 均正常退出。GitHub Test 六个作业全部通过，其中 Windows x64、Linux x64、macOS arm64 和 macOS x64 均通过 Skills 检查。[四平台 CI](https://github.com/Lin-Silver/Reverie-Cli/actions/runs/46005355224)

Windows 独立浏览器仍有路径相关的发行限制。D 盘解包目录的首次 `open` 返回 `adapter_rejected`。将同一包的 CLI 和浏览器运行文件共 258 个逐一校验后置于 C 盘，同目录自动发现及 5 项浏览器检查通过。复制整包时 Defender 处置了另一个既有技能的一份资源。Motion 已在 D 盘原地复验，完整安装包与四档物理 DPI 继续按第 4.4、5.5 节验收。

### 此前执行决定（2026-11-23）

- 结束 Python 2.5.5 收尾与继续本地扩展测评；正式标签、Release 和 `Reverie-Cli-py` 固定到 `070fa25`。
- 收拢开发和历史归档分支；删除前将其提交和引用保存到本地可恢复 Git bundle，不再创建额外分支。
- 后续源码直接提交、推送 `main`。完整测试、性能归因、真实 DPI、长期稳定性和跨平台产品验收交云端或具备环境的独立验收执行者。
- 本地已经完成的发行包启动、冷/热完整索引、桌面空闲内存、1,440 次质量返回及 960 次基础检索保留原始证据。
- 下文开发分支、阶段 0B 完成前置及本会话全量验收的旧安排，以本节为准；功能范围、未证实事实和未决接口不能被静默缩减。
- 浏览器按维护者方向建设 Chrome in Reverie：复用 Electron 已有 Chromium，在侧边栏查看；Rust 负责工具权限、任务归属、观察修订、取消及交付记录。后续确认的 profile 和 CLI 方案见上方当前实施顺序。
- 完整 IDE／VSIX 宿主由实施者按收益评估。本轮继续现有 AI 工作台、Rust Context Engine、语言服务和 MCP／Skills 路线，不引入完整 VS Code 扩展宿主；评估及来源许可见 [浏览器与 IDE 评估](browser-ide-assessment.md)。
- Auto 审查严格绑定工具调用 ID。缺失、重复或陌生 ID 进入设置指定的等待人工或直接拒绝流程。显式只读在执行前检查。

## 一、目标、当前状态与实施前置

### 1.1 Rust 3.0 的完整交付目标

在 `G:\Reverie\Reverie-Cli\ReverieCli-rs` 建立 Rust 工作区，重写 Python 承担的第一方内核、上下文引擎和终端程序，保留 Electron/React 桌面并连接同一 Rust 内核。

3.0.0 的范围包括：

- 现有全部第一方功能、命令、模式、工具、会话、记忆及任务行为的迁移。
- 更强的本地 Context Engine，包含结构索引、基础检索、向量召回、混合融合及神经重排。
- 滚动式终端，以及完整的桌面与终端管理流程。
- 四个内置市场、手动来源、通用扩展组件和普通 MCP。Connector/F 及相关 UI 沿用已确认的延期，相关设计保留供后续实施。
- 保留 Gamer 既有入口与权限，验证项目、数据和存档兼容，如实说明功能限制。完整制作闭环见后续目标 §2.6。
- 官方 Live2D/Cubism 已按用户决定移出范围，见本计划顶部修订。
- 四平台真实构建、原生包验证、旧数据接续和正式 GitHub 交付。

第一方内核与终端运行不依赖 Python。Blender、Ren’Py、ComfyUI、第三方 Skills/MCP 等外部生态使用其自身运行时，由扩展管理器管理依赖与状态。

本次只修改 Reverie CLI 仓库。独立 Reverie Engine 项目保持本轮范围之外，现有连接能力按本仓库协议迁移。

### 1.2 接手来源、历史归档与纯 Python 候选身份

当前正式纯 Python 2.5.5 的来源为 `070fa25b07692c90c56a6b00a9a969ff2abb7804`，源码树为 `b7835e45d0cea95e9e5b0790d24b7604c7681002`，注释标签对象为 `c3c160329c2af044ef8e2061266a48df03aca5ee`。正式 Release `454958491` 已于 2026-11-23 04:17:20 UTC 公开，共 17 项资产。正式标签解引用和完整项目归档分支 `Reverie-Cli-py` 保持该来源；`main` 已按维护者最新决定推进 Rust 开发，实际实现状态见 [实施记录](progress.md)。

维护者已明确将 Python 阶段剩余真实单屏 DPI 验收延至 Rust，Python 最终包该项记录为未验证。其余软件、四平台原生包、CLI/SDK/Context Engine、历史索引备份恢复和实际资产身份核对通过。Rust 仍须通过真实 100%、125%、150%、200% 验证。详细身份与边界见 [最终 Python 基线](python-baseline.md)；历史失败及各候选继续按原来源保存在 [实施记录](progress.md)。

以下保存接手时公开的原混合版及后续候选身份；其中“等待 DPI／等待公开”等描述均为当时状态，不覆盖上述最终决定。

接手时本地及 GitHub `main`、正式 `v2.5.5` 标签解引用后的来源均为：

`f029496d19138176b857bedb54f7eeb225973471`

源码树为：

`98316a5246dc4b64ed0f016637f6ef91fd5a6172`

原混合版共有 17 项资产，现由 `history/python-2.5.5-mixed-f029496` 保留原注释标签对象 `6b941a075204df72a449ab906157fd4229725601` 和 Release `454302327`，原资产未更换。`ReverieCli-rs` 尚不存在。

**原混合版 2.5.5 的 Context Engine 已部分 Rust 化。** 其入口会在找到 Rust 程序时启用 Rust 索引后端，原发行包也包含它；Python 负责上层组织和上下文处理。

你已决定将最终 Python Context Engine 完全恢复 Python，并重新发布 2.5.5。后续 Rust 主基线使用重新验收的纯 Python 版本，原混合版保留历史对照。

2026-11-22，第一次纯 Python 标签候选为 `20ac69e249fafafc4c133d6167fb5270cf0b2234`，注释标签对象 `6d2ec4307bcfad94a6629f3d8324583e38f9630b`。其最终 Intel 输入 p95 检查失败，原失败记录保留；标签对象随后保存到 `history/python-2.5.5-pure-20ac69e`。

后续候选 `b293b7a46718a9373752672518d291bb476df5cc` 的开发 CI、四平台实际包和 14 项候选文件核对通过。`main` 正常推进到该来源，第二次注释标签对象为 `a294896801d6407ba9a2d7af9de7c907324abc27`。标签 CI 的四平台原生检查也通过，但发布阶段在创建空草稿后查找 Release ID 失败，17 项资产尚未上传。草稿 ID 为 `454721664`，未公开；其来源字段 `main` 也需要固定为提交 SHA。

该轮继续修复草稿 ID 传递及来源绑定，新的候选必须重新验收，来源与引用以 [实施记录](progress.md) 和独立资产证据核对。当时目录级忽略兼容行为、最终程序四档真实 DPI 和正式公开仍未完成；后续用户决定及新候选结果分别记录如下。不能将原资产或其他候选成绩写成新正式版本通过。

随后来源 `84e3c92c4c5a80e491e9da97b2e26735ece3a048` 的开发及 main Test、开发与标签四平台原生构建通过；main 正常推进，版本标签对象为 `8897f9afad472c9b4ea3eddc36e216b362268be4`。标签 CI 生成了含 17 项资产的草稿 ID `454761433`，但独立回读发现其标签字段为 `untagged-…`。原状态已保全，显式绑定版本和来源后保持同一 Release ID、17 项资产及未公开状态。工作流继续补齐最终标签、来源、草稿标志及数量的回读门槛，修复后的新来源仍须真实 CI 验收；这份草稿不能作为纯 Python 正式重发或 Rust 开工完成证据。

来源 `3147b7b287fbc38ac87050219779e3f586c0eff3` 的最终标签 Build `45085155620` 五个作业通过，草稿 `454850045` 的标签、固定来源和全部 17 项实际下载资产核对通过；四平台原生包及 Windows CLI、SDK、Context Engine 和历史数据库接续检查也通过。用户已确认 2.5.5 保留目录忽略的历史兼容行为，3.0 再明确 Git 语义，最终 EXE 的 11 项相关行为检查通过。

真实单屏验收在 100% 完成普通、最大化、吸附窗口的四种图像输入检查后，在 125% 发现 Python 命中检测受线程 DPI 虚拟化影响，实际可见的拖拽端点被误判为遮挡。这份草稿保持未公开，不能作为 Rust 开工基线。最小修复仅在命中检测时临时使用逐显示器 DPI 上下文并恢复调用线程状态，保留真实遮挡、旧图和权限检查；新候选须重新完成软件、四平台、最终资产及四档真实 DPI 验收。完整 Rust 范围及全部门槛继续保留。

修复来源 `6567ab1afdc5ffd51f37d340c7da3b24fc4dca1b` 的开发 Test 八作业、四平台 Build 通过，发布作业 skipped。新 EXE 的 125% 缩小图点击及拖拽通过，但固定 900×520 物理边界的窗口从 125% 切回 100% 后，旧图仍实际投递点击，独立计数增加，确认窗口身份缺少显示缩放绑定。后续修复在截图前后及坐标输入前比较显示身份、物理边界和缩放快照；源码实机链路已拒绝旧图并完成新图点击拖拽，相关 115 项测试与条件变异检查通过。这些源码结果不能代替新候选及最终资产的四档真实 DPI，纯 Python 公开、正式基线和 Rust 实施仍未完成。

### 1.3 阶段 P：工程收整与最终纯 Python 2.5.5

这部分是 Rust 开工前置，不替代后续 Rust 实施阶段。

**工程收整：**

- 必要源码、测试、文档、许可证、锁文件、静态资源和构建脚本提交 GitHub。
- 私有配置、凭据、会话、原稿、真实模型响应及用户资产保留本地。
- 九个额外 Git worktree 先比较与 `main` 的差异，将独有必要源码保存到归档分支，再按正确的归档和 Git 移除流程清理。
- 必要公开验收记录经过脱敏；发行程序和必要失败包通过 Release 或证据资产保存，构建产物不进入 Git 源码提交。
- 清理目标逐项核对绝对路径、Git 管理状态、占用及链接属性，避免递归进入项目外目录。
- 用户已接手可再生残留的手动清理；本会话提供核实后的具体清单并继续独立工作，不再自行删除这些残留。软件、四平台实包、重发及 Rust 性能门槛继续保留；Python 真实单屏 DPI 按最终明确决定延后。
- 保留 `ReverieCli-ui/build` 中受 Git 管理的启动器和安装脚本。
- 已确认相同的根目录 WStyle Card 在引用核对后清理重复副本。
- 当前实际构建或运行依赖的 ComfyUI 资源和网页 bundle，必须存在经验证的等价生成路径后才能清理。

此前只读统计发现 `.runtime` 约 98.43 GiB、根目录 `dist` 约 14.91 GiB。数字属于逻辑文件大小，包含稀疏文件或共享硬链接，也包含受保护数据，不能直接视为可回收空间。

大体积 SDK 改为构建时按固定来源、版本、大小和 SHA-256 校验下载。Blender 5.1.1 官方下载及校验文件已核实可访问，摘要与本地 ZIP 一致；保持插件内嵌 SDK 的行为及许可材料。

**恢复纯 Python Context Engine：**

- 以现有 Python `CodebaseIndexer` 和上层引擎为基础，保留 2.5.5 后续修复，逐项撤去 Rust 接入。
- CLI、SDK 和桌面统一使用 Python 后端，不再根据已有 Rust 文件自动切换。
- 用 Python 保留 `--context-engine` 的索引、检索、路径、符号、状态、服务、帮助和版本能力。
- 保持增量更新、忽略规则、重命名/删除、写入失败保护、缓存接续及正常关闭行为。
- 识别原 Rust 数据库及快照；先一致性备份，兼容读取或重建派生索引，保护原始数据。
- 将原 Rust 专用测试转换为 Python 行为契约测试，保留原工作量及关键断言。
- Python 替代通过验收后，撤去 Rust crate、适配器、构建准备和发行接入；历史代码由原提交和归档保留。

**重新发布 2.5.5：**

- 保留原混合版提交、标签对象、资产和证据，建立不触发版本发布 workflow 的历史标签。
- 纯 Python 候选完成完整软件回归、四平台真实构建及实际 CLI/SDK/Context Engine 验证；按用户确认的“CI 先生成草稿，最终验收后公开”顺序准备最终资产。
- 保全原版后，推进候选来源及版本标签以生成稳定草稿；更新标签使用已核对的旧标签对象作为保护条件。草稿准备不代表重发或 Rust 开工前置已通过。
- 稳定版 CI 生成并上传完整 17 项资产后保持草稿；本会话完成实际下载资产身份及候选未决事项后公开。Python 最终四档真实单屏 DPI 已获维护者明确延后，状态保持未验证；Rust 稳定草稿仍必须验证对应最终程序的四档 DPI 后才公开。已有正式 Release 在修改前先保全原版身份和资产，执行次序见 [发布转换记录](release-transition.md)。
- 独立核对实际下载的来源、版本、平台、架构、大小、SHA-256、内核记录及资产清单。
- 公布原版和重发版身份区别。旧版测试结果不得改称新实现通过。
- Git 标签与 GitHub Release 的变更采用逐步核对和恢复路径，不承诺跨接口原子完成。

原八小时 AiO、物理多屏、完整前台/干净宿主、完整真实模型产品和文学验收的未完成项，按你本轮决定豁免其作为 Rust 开工前置，继续标为未验证。2026-11-23 UTC 维护者又明确将 Python 的剩余真实单屏 DPI 验收延至 Rust。纯 Python 软件、Context Engine、四平台实包与重发身份核对已通过；这项豁免不改变 Rust 真实 DPI、性能、质量或两小时稳定性门槛。

### 1.4 正式 Rust 交接

前置完成后：

- 从最终纯 Python 2.5.5 建立 `Reverie-Cli-py`，保留完整项目快照及 Python import API。
- 从同一来源承接已完成的合同和测试语料，收拢到 `main` 实施，不保留额外开发分支。
- 冻结功能、协议、数据、语料、验证方式和迁移状态矩阵。
- 在 Rust 候选提交中完成版本、打包及旧 Python 主线引用清理，再执行最终验收。
- 每个可构建、基本行为通过的实施增量直接提交并推送 `main`，不创建 PR；正式发行与完整验收状态另行记录。
- 3.0 正式交付后，产品开发集中到 Rust；Python 源码及 API 留在归档分支。

## 二、Rust 架构、完整功能迁移与 Context Engine

### 2.1 工作区的六个主要职责

采用 Rust 1.96.0、Edition 2024，冻结工具链和依赖，使用锁文件构建。按六个主要职责组织工作区，扩展管理、授权和调度共用内核能力。

| 职责 | 完整范围 |
|---|---|
| 协议 | 内核握手、SDK actions、请求 ID、流式事件、错误、取消、用户询问、能力声明、插件和平台接口类型 |
| 内核 | Provider、模型、Agent、模式、工具、权限、会话、记忆、任务、扩展、授权及资源生命周期 |
| Context Engine | 扫描、解析、符号、引用、依赖、历史、文档/小说/资源索引、基础检索、语义推理、融合、重排和上下文预算 |
| 平台能力 | 文件、进程、命令、浏览器、Computer Use、多模态资源、系统凭据及平台适配 |
| 终端 | 滚动对话、输入编辑、流式输出、命令、询问、审批、管理面板及终端状态恢复 |
| 游戏运行时（后续目标） | 场景、预制体、游戏逻辑、渲染、输入、音频、动画、UI、存档、验证和独立导出 |

Electron 连接支持多会话的常驻 Rust 内核，终端直接调用同一内核库。项目索引、Provider 客户端和后台资源在明确归属下共享；会话模型、规则、任务和权限保持独立。

网络请求、工具、索引、模型推理及后台任务统一处理取消、错误和正常关闭。取消必须区分尚未执行、已执行和交付不确定的操作，保留既有恢复与权限语义。

### 2.2 公共接口与数据兼容

保留以下接口：

- `reverie` 入口、现有命令与别名。
- `--kernel-info`、`--sdk-bridge`。
- UTF-8 JSONL、请求 ID、流式事件和既有 SDK actions。
- `reverie.kernel.v1`、`sdk-bridge.v1`、既有核心接口契约。
- 官方插件 `-RC` / `-RC-CALL` 1.0。
- 本仓库实际实现的 RAT/RATS、RTP 身份、权限、工具发现及 schema 校验。

Rust 协议类型成为前端类型生成的权威来源。市场、授权、Hooks、询问等新增能力通过 actions、事件和能力声明扩展，验证旧客户端与新能力协商。

阶段 0 清点每个 action 的输入、输出、事件、取消和生命周期。此前约 109 个 action 属于历史静态清点，不能作为当前完整数量。

旧数据采用一致性备份后兼容接续：

- 停止相关写入，备份 SQLite、配置和资源清单。
- 执行必要迁移，分别处理原始数据与可重建索引。
- 验证项目、会话原文、Provider、记忆、任务、Writer Cards 和插件配置。
- 实际演练恢复，不以成功创建备份文件代替恢复验证。
- 明确二进制回退与数据格式回退的边界。

### 2.3 全部第一方功能迁移矩阵

按可运行功能链路迁移，每项关联正式 Python 基线及实际验证。

| 功能域 | 必须迁移的内容 |
|---|---|
| Reverie 通用模式 | 对话、代码任务、模型与规则配置、工具调用、附件、流式输出、取消、重试、压缩和交付 |
| Atlas | 现有研究、资料组织、检索、工具和任务链路 |
| Writer/WStyle | 长文原文、章节状态、连续性、风格卡、规划、审稿、提取、恢复及完成验证 |
| AiO | 独立会话配置、四路执行、持久任务、长期记忆、更正/删除、暂停、停止和恢复 |
| Gamer 完整编排（后续目标） | 需求、范围、系统、资产、任务、项目生成、运行验证和导出管理 |
| Provider 与模型 | 现有 Provider、模型目录、账户/API Key、环境变量、模型选择、辅助调用和失败处理 |
| 文件与命令 | 读写、搜索、编辑、补丁、工作区边界、命令执行、结果及 Git 集成 |
| 浏览器与 Computer Use | 原生能力、页面和窗口观察、输入、图像坐标、取消、错误及实际效果验证 |
| 多模态与交互视图 | 图片、视频、音频、附件、RIU/MCP Apps、内联/全屏/画中画和视图工具调用 |
| 扩展与代理 | Skills、Plugins、MCP、子代理、Hooks、LSP、配置和外部运行时 |
| 会话与记忆 | 持久化、恢复、归档、压缩、handoff、记忆注入、修正、删除及导出 |
| 权限与生命周期 | 既有审批模式、任务归属、隔离、取消、进程/数据库关闭及故障恢复 |

迁移过程中保留实际用户行为与数据契约。只有代码编译或接口返回成功，不能代替产品流程通过。

此前已有 Rust 索引代码可在正式开工后按来源和许可审查择用；3.0 的完整引擎必须以独立 Rust 运行证据验收。

### 2.4 Context Engine 的完整实施结构

**结构索引：**

- 增量扫描、忽略规则、文件变化和工作区身份。Rust 默认采用已确认的 Git 标准忽略语义：父目录被排除时，必须先重新纳入父目录才能重新纳入其中的文件。用独立兼容夹具核对这项有意差异；性能对照语料固定同一纳入文件集合，不能借排除更多文件达到门槛。
- Tree-sitter 解析、符号、引用、依赖及位置。
- Git 变更与历史。
- 配置、文档、小说和游戏资源。
- 正式基线支持的语言和文件类型。
- 解析失败、超大文件、重命名、删除、缓存修订及重启恢复。

**基础检索：**

- 精确标识符、符号、路径、锚点和词法检索。
- 排序、过滤、去重和证据定位。
- 依赖扩展、历史、长期记忆及指令发现。
- 上下文预算、压缩、片段选择和缓存失效。
- 查询到上下文组装的完整链路。

**语义增强：**

- 真实向量索引和近邻召回。
- 词法、结构与向量结果的混合融合。
- 有限候选神经重排。
- 中英跨语言、无精确标识符和跨文件难例。
- 统一返回路径、位置、内容版本和来源证据。

**一致性与生命周期：**

- 项目共用索引和修订管理，保护竞争写入。
- 基础索引及时更新，语义索引按修订追赶。
- 查询验证内容版本，准确展示更新进度和可用范围。
- 新一代索引完整建立后切换，失败保护上一可用状态。
- 关闭与取消释放模型、数据库、线程及进程资源。

### 2.5 本地语义资源

默认组合为：

- `multilingual-e5-small`，384 维。
- `bge-reranker-base`。
- Rust/FastEmbed/ONNX 本地推理。

语义向量化与神经重排全部本地运行。CPU 为基线，GPU 为可选加速；GPU 初始化或执行失败时明确报告并回退 CPU。

资源包独立发行，支持：

- 显式安装、离线导入、校验、更新和卸载。
- 原模型修订、模型/tokenizer 哈希、量化工具、许可证和运行时要求。
- Windows x64、Linux x64、macOS arm64/x64 CPU 推理。
- 模型及索引按需加载、首次预热和后台索引进度。
- 缺资源、损坏资源、更新中断、模型变化与索引重建。
- 默认通用 INT8 方案及量化前后质量对照。

通用 INT8 和四平台加载仍需真实验证。不能将仅针对 AVX-512 的资源当作 AMD 与 ARM 通用基线，也不能把资源下载成功当作查询能力验收。

### 2.6 Gamer 的完整组件内容（后续目标）

本节保留完整制作能力的验收设计，尚未验收。依据[基础版范围决定](gamer-basic-release-scope-20261213.md)，不要求首发完成本节。首发仍要验证已有行为、数据兼容、权限和实际随包组件。

Gamer 保留普通完整 2D、2.5D 游戏和 3D 小游戏范围，使用成熟 Rust 游戏库。保留现有场景、预制体、项目和数据格式，补齐需求到独立导出的制作闭环。

采用 Bevy 0.19.0，并通过 `bevy_rapier2d/3d 0.36.0` 锁定兼容物理依赖。适配器依赖的底层 `0.35.0-glamx0.2` 与底层 Rapier 0.36.0 分别记录。

游戏运行时为独立、按需启动的 Rust 组件，覆盖渲染、输入、音频、动画、UI、物理、存档、运行验证和打包。

| 完整作品 | 必需内容 |
|---|---|
| 2D 平台游戏 | 关卡推进、碰撞、失败/重试、完成状态、菜单、音效及存档 |
| 2.5D 探索游戏 | 场景、探索目标、交互、进度、完成状态、菜单及存档 |
| 3D 竞技小游戏 | 控制、战斗、敌人/回合、胜负、音效、设置及进度 |
| Galgame | 分支、结局、角色演出、回看、快进、设置及存读档 |

四个作品各约 10–30 分钟，能够从开始运行到结局，并在具备必要依赖的目标系统独立运行。Galgame 本身必须完整，角色演出与通关独立于官方 Live2D/Cubism。

重新核对现有 23 个类型和三种维度，冻结完整适用矩阵。适用组合必须有配置、系统、运行和导出证据，不能在验收失败后改为不适用。

3A 路线保留为后续决策：Unity/UE MCP＋Skills，或 Reverie Engine＋RAT/RATS＋Skills 插件路线。本次不实施该路线。

官方 Live2D/Cubism 原实施段已按用户决定撤销；Rust 控制入口、C ABI、Native 运行库、渲染及许可/导出均不再安排实施或验收。历史设计与移除证据不作为发布前置。

## 三、扩展市场、授权、能力合并与 GUI/TUI

### 3.1 四个内置来源与手动市场

恢复原计划确认的四个来源：

1. [Anthropic 官方插件](https://github.com/anthropics/claude-plugins-official)
2. [Anthropic Skills](https://github.com/anthropics/skills)
3. [OpenAI Plugins](https://github.com/openai/plugins)
4. [MCP Registry](https://registry.modelcontextprotocol.io)

支持手动添加 Git 仓库、清单 URL、本地目录和离线包。详情展示来源、版本/修订、组件、依赖、许可、兼容及状态。

适配通用 Agent Skills、Claude/Codex 插件布局、Agent Plugins 格式、Reverie 插件和标准 MCP 配置，完整覆盖 Skills、MCP、命令、子代理、Hooks、LSP 和配置。

平台专属 App 引用按实际依赖显示状态。存在公开 MCP 的服务进入 Reverie 授权流程，不能推断公开接口具备平台私有能力。

### 3.2 同类能力合并

| 能力 | 统一实现及保留边界 |
|---|---|
| 内置、本地、市场 Skills | 共用发现、选择、按需加载和资源读取，保留来源及优先级 |
| 子代理、插件代理、AiO 任务 | 共用执行、调度、模型、取消、权限和日志，保留工作流语义 |
| 既有命令与插件命令 | 共用注册、参数解析、执行及记录 |
| 手动与插件 MCP | 共用连接、发现、授权、调用和健康状态 |
| Context Engine 与插件 LSP | 共用服务器发现、项目绑定、诊断、启动及退出 |
| 内置事件与插件 Hooks | 共用事件分发、执行结果和权限管理 |

同来源重复安装去重，名称冲突使用可检查的命名空间。模型、工具、权限和配置映射必须可检查，未解析配置显示待配置。

外部运行时及缓存由管理器管理，避免重复部署。应用级安装与项目级启用、配置分别记录。

### 3.3 信任与 Connector 授权

- 信任由用户显式授予，主要到插件级；官方身份只作来源标识。
- 受信任扩展默认自动更新。
- 信任并启用后注册插件命令。
- Hooks 默认关闭，首次启用展示事件、入口和权限并明确确认。
- 来源、执行能力、权限、连接目标、依赖或条款变化暂停确认。
- 安装、启用、信任、授权和健康状态分别呈现。

Connector 首版采用公开 MCP＋OAuth，覆盖标准服务发现、PKCE、适用客户端注册、刷新、恢复、重新授权、撤销和 API Key。

凭据使用系统安全存储，不进入日志和模型上下文。MCP 的工具、资源/模板、提示词和客户端能力按实际实现声明，并兼容已有传输与配置。

真实授权验收包含授权、工具调用、刷新、恢复和撤销；模拟 token 不能替代真实服务验证。

### 3.4 扩展更新的完整校验要求

| 校验项 | 内容 |
|---|---|
| 来源身份 | 对应已安装来源及插件，固定提交/发行修订；发布者、来源或信任密钥变化需确认 |
| 内容完整性 | 对照可信清单的 SHA-256、大小及资产身份；Git 内容对应固定提交；安装后及切换前复核 |
| 数字签名 | 验证内容绑定和可信密钥；无效签名拒绝，来源要求验签时不降级 |
| 清单与组件 | schema、身份、版本、入口、必需文件、名称及统一注册映射 |
| 兼容性 | 内核/组件协议、系统、架构、运行时、ABI；模型资源另查维度、tokenizer 和推理接口 |
| 权限与配置变化 | 新执行能力、Hooks、权限、目标、依赖及条款；不能扩大原批准范围 |
| 安装路径 | 绝对路径、穿越、越界链接/reparse point、重名覆盖及入口范围 |
| 依赖与许可 | 版本、取得方式、安装动作及许可材料；新增依赖和脚本先确认 |
| 运行健康 | 受控解析、启动、握手、必需注册和配置加载；不执行业务 Hooks/命令或发起新授权 |

现有目录变化检测“signature”不能作为发布者数字签名。

缺少发布哈希、可验证签名且无法按固定 Git 内容验证的更新，保留候选，不自动启用或运行入口。用户批准具体候选哈希后，才继续验证。

哈希错误、无效签名、身份不符、损坏、越界或明确不兼容直接拒绝。对缺依据候选的批准不能绕过这些失败。

**原子切换：**

1. 下载、解包和校验在独立版本目录完成。
2. 切换前复核当前版本、信任、启用状态及批准范围。
3. 原子提交单一激活记录，绑定版本、内容身份和受管注册。
4. 已运行任务固定旧版本；独占组件等待旧任务结束，不强制终止。
5. 新版必需健康失败时恢复上一可用激活及注册。
6. 保留上一可用版和仍被任务引用的版本。
7. 重启恢复一致状态，避免混合新旧文件。

原子保证针对安装及激活状态。业务数据迁移另走一致性备份；不能证明回退兼容时暂停自动更新并确认恢复方案。

验收覆盖篡改、截断、缺依据、无效签名、来源替换、错误平台/协议、危险路径、新权限/依赖、健康失败、并发、中断、重启和 Windows 文件占用。

### 3.5 GUI 完整管理和交互

保留现有视觉体系，扩展 Skills、Plugins、SubAgents，并提供市场、Connectors、Hooks、语言服务和 Context Engine 页面。

- 左侧“…”支持悬停、点击及键盘展开完整页面列表。
- 页面可固定、解除固定、保存顺序。
- 切页保留草稿、对话、任务和授权流程。
- 加载、空状态、离线、失败、缺依赖、授权、更新和回退分别呈现。
- Provider、模型、账户、环境变量及连接状态保留完整管理流程。
- 保留交互视图的内联、全屏、画中画、状态及工具调用归属。

结构化询问由 GUI/TUI 共用：

- 普通澄清提供 1–3 个有效选项及自定义回答；三项时自定义为第四项。
- 默认单选，明确要求时多选。
- 明确提交，不把预选或等待时间视为回答。
- 问题绑定任务，支持取消、恢复及运行中回答。
- 普通回答和权限批准分别处理。
- 保留既有询问工具及别名，避免阻塞式终端输入破坏 SDK。

换行和输入保留 Enter 发送、Shift+Enter 换行，处理输入法、粘贴、补全菜单和运行中发送。普通回复单换行可见，流式与最终一致，代码、列表及复制原文正确。

### 3.6 滚动式终端

终端默认滚动对话，保留 scrollback、复制、命令、多行、CJK、Emoji、粘贴、流式输出、询问和审批。

市场、扩展、授权、Hooks、子代理、LSP 和上下文管理调用与 GUI 相同的内核接口。管理面板支持键盘，终端支持时增加鼠标；退出面板恢复对话和输入状态。

实际验证终端尺寸变化、取消、异常退出及状态恢复。

### 3.7 Chrome in Reverie 与语言服务

桌面浏览器复用当前 Electron 的 Chromium 和受管 WebContentsView，提供侧边标签、地址、页面观察及有限输入动作。网页使用独立 Session partition、sandbox 和 contextIsolation，不取得应用 preload、核心 IPC 或系统凭据接口。网页登录与 MCP Connector 授权分别处理。

Rust 浏览器控制接口绑定项目、会话、运行、profile、宿主代次、标签及观察修订；输入使用已观察的目标，导航和内容变化使旧观察失效。原始 CDP 与固定宿主脚本只在可信适配器内部使用，不能作为模型工具任意执行。开始发送后的取消保留交付不确定状态，不自动重放。私有适配器控制消息须在桌面日志和 renderer 转发之前截获，凭据不进入模型或任务记录。

有限动作、截图元数据、真实网页效果、关闭及崩溃恢复分层验证；仍保留 Rust 候选的四档真实 DPI 项。默认持久或临时 profile、跨任务标签接续及独立 CLI 的浏览器组件交付逐项明确，不能以桌面宿主存在代替纯终端浏览器迁移。

第一方语言服务驱动采用 Rust，按项目和内容版本管理外部服务器、诊断、定义、引用、超时和退出。Rust 编写的成熟服务器优先使用；其他语言的既有服务器按实际运行时及许可管理，不能将服务器自身运行时误报为 Rust 内核的 Python 依赖。内置服务器的启用及来源策略仍须完成明确接入；市场和手动服务器继续遵守显式信任流程。

完整 VS Code 扩展宿主会增加 API、激活事件、文档模型和扩展进程兼容范围，当前工程评估不足以支持该成本。保留现有工作台；Monaco、Open VSX 和具体扩展不因本次评估自动成为依赖或第五个内置市场。Void 的固定源码主要为 TypeScript 的 VS Code 分支，其许可与市场访问限制按 [评估记录](browser-ide-assessment.md) 分开核对。

## 四、阶段 0、性能质量、真实 DPI 与产品验收

### 4.1 阶段 0 的只读整理

已整理的候选快照和语料草案见 [阶段 0A](phase0A.md)。清单对应固定来源，不提前冻结正式基线或题集。

继续保留此前已获准的提前只读工作：

- SDK actions、输入输出、事件、取消及验证证据。
- 桌面、插件、RAT/RATS、RTP 类型和生命周期。
- 代码、文档、小说、游戏资源语料及查询标签草案。
- 历史性能的版本、入口、硬件、缓存、样本和限制。

小说正文和游戏资源采用维护者已授权的本仓库独立测试语料，明确沿用 MIT 许可并记录原始字节。代码与文档使用正式纯 Python `070fa25` 的固定公开快照。正式题集由独立标注与交叉复核后冻结；26 条公开开发查询和16条已审阅候选继续标为草案，不冒充独立验收难例。新语料、补充语料修订、查询语言、证据片段和难例分组分别固定。

维护者已确认正式评价的输出预算：每个实际返回片段最多72行，总预算12,000 tokens；保留返回顺序，去除完全重复片段后取前10。命中必须完整覆盖对应的预标注证据片段并匹配内容版本。补充证据不进入必需Recall分母；不得补读未返回的文件内容、扩大返回范围或使用仅文件名匹配替代证据命中。

读取提交快照，不实施 Rust，不提前冻结正式题集，不与 Python 修正会话抢占发布状态。

### 4.2 正式性能基线与可达性

主基线使用重发并验收的纯 Python 2.5.5。原混合版保留对照，不能混用两版数据。

每个版本、场景的冷启动和预热各至少 30 次，分别计算中位数和 p95。

本机硬门槛采用已确认 Windows 参考机：Ryzen 5 5600X、6 核 12 线程、约 24 GiB 内存。固定系统、线程、并发、语料、缓存和输出契约。

- 区分进程冷启动、索引缓存缺失和文件系统缓存状态。
- 固定语言、文件、符号、过滤、结果数、位置、上下文预算和持久化。
- 启动计时到界面及必要内核连接可用。
- 结构索引计时到约定索引及持久化完成。
- 基础检索计时到结果及上下文组装完成。
- 必要工作不能通过延后执行退出计时。

分解启动、扫描、解析、序列化、IPC 等待与传输、排序、上下文组装、数据库及快照成本。正式包未插桩 wall time 判定门槛，追踪只作归因，记录开销、重叠和关键路径。

| 阶段 | 当前可达性判断 |
|---|---|
| 启动 | Python 引导及重复初始化有改善空间；Electron 和原生库固定成本须测量 |
| 扫描 | Rust 编排可能改善 Python 路径，文件系统成本仍形成下界 |
| 解析与图更新 | 数据组织、复制和图操作有空间，原生解析本身不能假定减半 |
| 序列化与 IPC | 最终纯 Python 的内核与索引已同进程，索引 IPC 为零；Electron JSONL 桥接保留，不能将历史 Rust worker 的 IPC 当作新基线优化空间 |
| 排序与融合 | SQLite 和原生检索成本需实测，不能仅凭语言转换承诺 |
| 上下文组装 | 预算、依赖扩展、去重和复制可能改善，尚未验证 |

这些是推断。最终纯 Python 发行来源已经固定，阶段 0B 的耗时样本尚未完成；当前没有足够证据确定各阶段占比及减半可达性。

阶段 0 给出原始样本和 Amdahl 下界。保留成本超过整体 50% 时，仅优化其他部分无法使整体减半。

**启动、完整结构索引、基础检索的中位数与 p95 均须≤主基线的 50%。** 诊断小段不另设减半门槛。整体不可达时保持未通过，提出明确定义的替代口径由你决定。基础检索以冻结的 16 条 basic 题按固定顺序组成的完整批次为判定单位；冷启动与预热分别采集 30 个完整批次，分别计算批次总耗时的中位数与 p95，再与主基线相应指标比较。逐题耗时保留作诊断，不单独决定该项门槛。

### 4.3 质量、语义延迟与轻量门槛

- 基础检索质量不下降。
- 冻结难例 Recall@10 至少增加 10 个百分点。
- Recall@10 按已确认的证据片段口径评价：身份绑定固定语料版本、文件、位置及内容摘要。评价时每个原生片段仅计前 72 行，保留完整原文供审计；Rust 产品实际片段仍须最多 72 行。总预算 12,000 tokens，按返回顺序以完整原生片段去除完全重复项后取前 10，不拆成更多片段；完整覆盖预标注证据且版本一致才算命中。每题运行 30 次，每次以命中的 required 证据数除以该题 required 证据数，先取单题 Recall 均值，再逐题等权宏平均，各领域及范围、波动另报；supplementary 不进入 Recall 分母。独立标注和交叉复核通过后冻结，不以扩大片段、重复计数、改变预算或事后调整切块改善成绩。开发草案不等同于正式题集，准备与核验见 [阶段 0B](phase0B.md)。
- nDCG@10 只观测，不恢复早期推导的“相对提高 15%”门槛。维护者已确认 required=2、supplementary=1，完整覆盖且内容版本一致才获得等级，DCG 增益为 `2^等级−1`。按返回排名进行一对一匹配，每段最多计一项证据，每项证据只计一次，优先 required；同等级采用增广匹配消除歧义，理想序列取全部冻结证据的等级降序前 10。基础/难例观测宏平均为约 0.209155 / 0.035001，[逐次观测与原始返回摘要](python-ndcg-baseline-v1.json) 单独保存，冻结题集及 Recall 合同不变。
- 固定 Python 源码 API 的 48 题×30 次质量基线已完成并独立审计：基础宏平均 21.8750%，难例 5.2604%；据锁定门槛，Rust 分别须不下降和至少达到 15.2604%。实际判定使用 [完整精度及逐次样本](python-quality-baseline-v1.json)。这项结果不代替发行包性能，也不证明 Rust 已实现或通过。
- 12,000 tokens 使用维护者确认的 Python 历史任务预算算法 `floor(len(context_string) / 4)`，按 Unicode 字符数计，明确是估算值；两版采用相同算法并报告正文字符数，不能宣称真实 tokenizer 精确计数。
- 先测 Recall 基线；超过 90% 时报告数学上限，由你决定目标形式。
- GPU 关闭、单查询并发、`N=16` 重排候选，预热完整语义链 CPU p95≤2 秒。
- 固定输入长度、线程和缓存策略；模型预热、缓存命中和实际推理分别报告。
- Windows 本机承担性能硬门槛，其他三平台做原生、功能、兼容验收并报告性能。

#### 2026-12-01 Rust Context Engine 实际采集（正式验收仍未验证）

与当前未提交 Rust 输入绑定的 release（SHA-256 `8e91eb64cda5d71c131715b89964a589b4df64d6ba527afb5bd5e619041e3242`）完成 48 题 × 30 次真实检索，共 1,440 个唯一调用，另有 16 次预热；冻结质量没有正式通过结论。正式运行前冻结语料由最初核验的 1,588 个文件、42,841,997 字节变为 1,587 个文件、42,773,226 字节，缺失 Markdown 的路径、SHA-256、隔离事件和索引影响见报告的 `corpus-quarantine-impact.json`。共享评分器初次评分时因 `raw_lines` 末尾换行与 Rust `join(LF)` 保留尾空行的适配差异拒绝 270 条记录；维护者随后同意仅用现存 `numbered_lines` 规则作诊断重算：对 300 个差异片段逐一核对冻结源文件 SHA-256 和精确行范围，再把已核实的末尾空源行带入诊断投影并调用未修改的 scorer；1,440 条采集记录全部评分，48 题均完整。诊断 Recall basic/hard 为 50.0000% / 27.3438%、nDCG@10 为 0.4630 / 0.2346；由于采集前冻结语料已缺少 1 个文件，仍不是冻结正式分数；至少 94/130 条 required 证据在全部 30 次中未进入 top-10，损失阶段未确定。

基础完整 16 题批次冷态与预热态分别测 30 批；相对 Python JSON 基线的 median/p95 比率分别为 0.3159/0.3068、0.3605/0.3589，但扫描集合差异、预热批次并行 CPU 负载及未控制 OS 文件系统缓存使严格可比性仍未验证。完整语义链在外部 CPU 负载下预热 N=16 的 p95 为 4,534.7536 ms，高于 2,000 ms；受控空闲机 p95 仍未验证。上述结果只作为阶段证据，完整复核入口见 `C:/Users/Raiden/.codex/worktrees/reverie-rust-3-0/Reverie-Cli/.runtime/rust-3.0/context-quality-assist-20261201-021100/README.md`。

轻量三项不得退于最终纯 Python 2.5.5：

| 指标 | 口径 |
|---|---|
| 桌面空闲内存 | 同工作区、历史、配置和功能，统计 Electron 与相关进程工作集及私有提交量，使用固定稳定窗口 |
| 安装包体积 | 同格式和功能集合，报告压缩、解包、组件及总量；语义资源单列 |
| 无索引冷启动 | 同机、同数据和就绪契约，对比中位数及 p95 |

基础内存使用语义模型未加载、Gamer 未运行的状态；语义预热和游戏成本另行完整报告。

历史桌面记录曾显示进程树工作集峰值 958.01→522.17 MiB、私有提交峰值 770.81→429.84 MiB。它属于旧版启动后采样，只用于恢复测量口径，不能作为当前空闲基线。

### 4.4 真实 DPI 与系统窗口

真实单屏 DPI 是核心候选包必需验证。

在同一物理显示器切换 100%、125%、150%、200% 系统缩放，每档验证：

- 桌面及窗口截图，原图、裁剪图和缩小返回图坐标。
- 普通、最大化、吸附分屏窗口边界及截图原点。
- 实际点击、拖拽，以控件状态或结果回读验证命中。
- 启动时 DPI 和运行中切换后的更新。
- 缩放、位置或尺寸变化后旧截图失效及重新观察。
- 完成或中断后恢复原缩放和环境。

延续 `image_id` 与 `returned_image_pixels` 契约，区分 DIP、屏幕物理像素和返回图像像素，依据捕获、裁剪和缩放元数据转换。

Windows 的窗口命中与遮挡检测也必须使用屏幕物理像素。调用 Win32 查询时核对线程 DPI 上下文，临时切换后恢复原值；坐标口径或恢复无法证明时拒绝输入，不能关闭遮挡检查。125% 实测已确认 DPI 未感知线程可能把有效物理端点识别为其他窗口，原代码及新候选结果分别留证。

窗口截图也必须绑定显示身份、物理边界及缩放快照，在捕获结束与输入前复核。真实运行中切换缩放的验收包含窗口物理边界保持不变的场景；不能只依靠窗口尺寸变化或图像自然过期证明旧图已失效。无法取得显示几何和缩放时拒绝坐标输入。

记录实际缩放、边界、图像尺寸、转换参数、投递位置和效果。模拟公式或字体变化不能代替实际命中。

真实验证 Windows Snap/Snap Layouts、虚拟桌面、窗口移动恢复、弹窗、焦点和后台任务的自然兼容。物理多屏保留设计与模拟覆盖，真实多屏作为额外观测。

### 4.5 核心与独立组件验收

核心候选包含：

- 全部模式和关键工作流的实际运行。
- 数据接续、原文完整性、隔离、权限、取消及退出。
- 本地语义、缺资源、损坏包、更新和 GPU 回退。
- GUI/TUI 管理、询问、换行、真实 OAuth。
- 扩展更新正反例和恢复。
- 单屏四档真实 DPI、分屏及虚拟桌面。
- 四平台实际发行程序和桌面载荷验证。

同一候选包执行单次连续 7,200 秒 AiO 四路稳定性验收，八小时仅额外观察。替身只证明对应协议行为，不能替代真实服务及模型能力结果。

基础版 3.0.0 验证 Gamer 已有入口、项目与数据兼容、权限限制及实际交付内容。完整运行时、四作品、类型矩阵及其导出独立跟踪，不阻塞首发。

后续组件记录产品归属、来源提交、构建身份及兼容契约，不移动产品标签，不拆分产品版本。全部必需组件通过后，才能称整个 3.0.0 全部完成。

## 五、实施阶段、依赖许可、CI 与 GitHub 交付

### 5.1 实施阶段与完成条件

| 阶段 | 交付与验证 |
|---|---|
| P：Python 前置 | 工程归档清理、纯 Python Context Engine、重新验收及 2.5.5 重发完成 |
| 0A：只读整理 | 接口、类型、语料草案和历史证据对应提交快照 |
| 0B：冻结基线 | 最终来源、备份恢复、冷/热样本、耗时分解、质量及轻量基线完成 |
| 1：首条运行链 | Rust 工作区、Provider、权限、工具、会话、SDK、终端及桌面实际连通 |
| 2：Context Engine | 结构、基础、语义、预算、修订、一致性及性能质量门槛通过 |
| 3：模式与平台 | 全模式、编辑、命令、浏览器、Computer Use、Writer、AiO、恢复取消通过 |
| 4：生态与界面 | 四市场、手动来源、完整组件、OAuth、更新回退、GUI/TUI、询问换行通过 |
| Gamer 后续目标 | 按 §2.6 单独验收完整组件、作品、类型、模型、导出及许可，不影响基础版首发 |
| 5：核心候选 | 四平台真实构建、实际包、数据接续、DPI、硬门槛及两小时稳定性通过 |
| 6：主线交付 | 已验收内容切入 main，发布 3.0.0，核对源码、标签和实际资产 |
| 7：完整产品 | 补齐首发必需组件，发布适用的验收清单，确认整个产品完成状态 |

每个任务记录来源、依赖、输出、验证命令及状态；Rust 计划使用专属记录，不覆盖其他会话的计划。

最终版本、打包和旧 Python 主线引用清理先进入候选提交。验收后影响发行的变更必须重新验证。

### 5.2 工具链与许可事实

| 项目 | 事实与限制 |
|---|---|
| Rust/Cargo 1.96.0 | 本轮本机再次核实；采用 Edition 2024 |
| Bevy 0.19.0 | 此前核实上游存在，MIT OR Apache-2.0，MSRV 1.95；新栈未本地集成 |
| bevy_rapier2d/3d 0.36.0 | Apache-2.0，适配 Bevy 0.19，按适配器固定底层兼容版本 |
| 底层 Rapier 0.36.0 | 与适配器同名版本分开记录，不混用 |
| FastEmbed 7.7.1、ort rc.15 | 此前核实 Apache-2.0、MIT OR Apache-2.0；离线加载及平台组合未验收 |
| E5-small、BGE-reranker-base | 官方模型卡标 MIT，E5 为 384 维；通用 INT8 和本机推理仍待验证 |
| ONNX Runtime 原生库 | CPU 候选固定 1.31.0；官方 NuGet 完整摘要、三平台原生文件和许可材料已核对，Windows 实际加载及 API 24 表通过；模型推理和四平台加载待验收，wrapper 许可不能替代原生库材料 |

2026-11-22 的只读复核再次确认本机 Rust/Cargo 1.96.0、表中指定 crates 的版本及许可声明，以及两个官方模型卡的 MIT 标记、E5 的 384 维配置。已经取得并校验 `ort-sys 2.0.0-rc.15` 源码包；它的默认预编译清单没有 Intel macOS 条目，本轮官方 ONNX Runtime GitHub 入口返回 404。后者只说明本轮未取得该入口的证据，不能据此判断项目不存在或整个方案不可用。

维护者已确认：Windows x64、Linux x64、macOS arm64 使用已核实的官方 ORT 1.31.0 包；Intel Mac 从固定同版本源码构建，保持相同模型、本地 CPU 推理、四平台和性能质量门槛。官方 NuGet 包 159,626,085 字节，SHA-256 为 `7e35fdb4f5adb62f01e60798e2e5ed05108f5fbbe1cca03fbcc37903cf7c5e3b`，完整 SHA-512 与官方元数据一致；包内 LICENSE、ThirdPartyNotices.txt、原生格式及架构已检查，签名文件存在但包签名验证尚未完成。

包清单绑定源码提交 `402979ac1bef89dcd55add41eaa7277c407599eb`。当前该提交的 API、原始文件及归档入口均返回 404；搜索可见的官方发行摘要与包清单相符，但不能替代完整源码及固定依赖的取得。Intel 构建须核对源码版本、Git 内容身份、依赖摘要、许可集、目标架构、最低系统版本、实际 API 24 和两个模型的 CPU 推理；可构建源码尚未取得，不能将同版本构建写为已通过。Windows 只证明原生库载入、版本及 API 表，尚未创建模型 session。核验记录和最小缺失证据见 [阶段 0B](phase0B.md)。

维护者已确认开工顺序：完成 Python 基线后，先实施不依赖 ORT 的协议、内核、终端和基础 Context Engine。Intel Mac 同版本源码及实际构建的证据缺口继续作为 3.0 正式发行门槛；四平台本地语义推理、相同模型和性能质量门槛均保留。

参考实现固定到已审查修订：

- Codex：`1145028ae47e8119955323d38ce34122d418f951`，[LICENSE](https://github.com/openai/codex/blob/1145028ae47e8119955323d38ce34122d418f951/LICENSE) 和 [NOTICE](https://github.com/openai/codex/blob/1145028ae47e8119955323d38ce34122d418f951/NOTICE)。
- ZCode：`fec975905a2abd4c07e35c40d51fa097a2258ec9`，[LICENSE](https://github.com/zai-org/ZCode/blob/fec975905a2abd4c07e35c40d51fa097a2258ec9/LICENSE)、[NOTICE](https://github.com/zai-org/ZCode/blob/fec975905a2abd4c07e35c40d51fa097a2258ec9/NOTICE.md) 和[第三方声明](https://github.com/zai-org/ZCode/blob/fec975905a2abd4c07e35c40d51fa097a2258ec9/THIRD-PARTY-NOTICES.md)。

两者第一方许可证已再次核实为 Apache-2.0。Codex NOTICE 包含 Ratatui MIT 派生署名；ZCode 第三方附录原文件已只读取回，其依赖和素材按具体条目处理。

复制代码保留版权、许可证、适用 NOTICE 和修改标识；按实际复用文件核对第三方许可。独立实现参考交互时记录设计来源，品牌和素材分别处理。

官方 Live2D/Cubism 的模型及 SDK 分发许可不再是 3.0.0 验收门；范围移除不代表取得其发布许可。其它实际交付组件仍须核实来源与适用许可。

### 5.3 CI 与候选资产

开发分支执行：

- Rust 锁定依赖构建、测试、格式检查、Clippy 及依赖/许可检查。
- 协议和前端类型生成一致性检查。
- 前端测试、类型、翻译及 renderer/Electron 构建。
- Context Engine 语料、质量和一致性验证。
- 平台能力和实际包检查。
- 官方插件和语义资源的独立构建验证。若随包交付 Gamer 组件，对实际内容执行构建和许可检查。

第一方验证与构建工具转为 Rust、Node 或 shell。第三方资源生产工具链单独管理，不成为第一方客户端的 Python 运行依赖。

候选资产包含来源 SHA、运行身份、系统、架构和大小。开发分支不得更新 `latest`、`plugins-latest`、正式标签或 Release。

### 5.4 发布守卫与事件矩阵

| 事件 | 发布行为 |
|---|---|
| `main` push | 自动运行 Test CI；核心不自动发布；插件仅构建 |
| 非 main 验证或 PR | 只读验证及候选资产，不新增常规开发分支或 PR |
| 核心 workflow 手动运行或 `v3.*` 标签 | 当前仅四平台候选构建和 smoke，权限为 contents: read，不创建 Release 或移动标签 |
| main 手动插件发布 | 当前要求 main + workflow_dispatch，job 与脚本检查后才更新 plugins-latest 并上传资产 |
| 核心正式发布（待实现） | 在 main 或合规版本标签核对同一来源、版本、Test 和资产门槛；稳定版先草稿，实际资产及 DPI 验证后公开 |
| 非法标签 | 禁止发布 |
| Python 归档分支 | 不得影响主线发行资产 |

以上当前行为依据现有 `test.yml`、`build-core-release.yml` 和 `build-plugins.yml` 核对。核心正式发布仍待实施，不能把候选工作流或此前 Python 发布守卫记为 Rust 已完成。新增发布 job 必须限制 `main` 或合规版本标签，将写权限集中于发布 job，复核事件、版本、Rust 来源、相同 SHA 的 Test 及真实资产验收；版本标签生成稳定版草稿。保留插件现有 main 双重守卫及 Python 归档隔离。

### 5.5 正式 3.0.0 资产与完成状态

保留四平台 CLI 和桌面发行格式：

- Windows x64：CLI、安装包、便携包。
- Linux x64：CLI、AppImage、deb。
- macOS arm64/x64：CLI、桌面 DMG。
- 独立语义资源、官方插件和实际随包的 Gamer 资产（如有）。

发布核对来源提交、版本、标签、架构、大小、SHA-256、内核记录、依赖资源和许可材料。实际包验收后不得悄悄更换未验证资产。

状态分别记录：

- 规划完成。
- 第一方功能实现。
- 实际构建与运行通过。
- 性能和质量通过。
- 3.0 核心正式发布。
- Gamer 完整独立组件的后续验收单独记录，不计入基础版首发条件。
- 整个 3.0.0 完整产品验收完成。

正式纯 Python 基线、阶段占比、Recall 上限、量化质量、四平台推理及实际交付的原生库许可属于待取得证据。发现目标不可达、接口无法保持或许可不允许时，给出具体证据和备选方案由你决定，实施者不得自行缩小范围或降低门槛。

### 续接执行记录（2026-11-30）

本轮继续执行总 Goal，没有关闭完整 3.0。已按维护者确认的 ModelScope 策略完成最小实现和同一 release 的真实进程复验：只有目录 `vision=true` 的模型接收图片，视频继续拒绝；技能隐式目录固定 8192 字符并公平轮转 Built-in/App/User/Workspace。具体命令、二进制 SHA-256、报告路径和后续顺序见 [2026-11-30 续接记录](continuation-20261130.md)。本轮仍不核销真实 ModelScope 服务、模型质量、完整 Electron AiO、磁盘 rollback、Context/扩展/市场、四平台、正式安装器或发布。


#### 完整 Goal 续接增量（2026-11-30 晚间：Context Engine release 实跑与空间回收）

本增量不关闭完整 Goal、不提交或发布。当前 release D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe SHA-256 5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a，已重新跑现存 Context 验收脚本：

- rust-context-smoke.mjs：22 项通过（CLI/SDK 索引与查询、CJK/符号/依赖、变更/删除/重命名、陈旧证据拒绝、执行根边界与进程重启），报告 .runtime/rust-3.0/context-rerun-20261130/basic/case-ysiE8y/report.json。
- rust-context-linked-worktree-smoke.mjs：15 项通过（真实 Git separate worktree、gitdir/commondir 切换、外部 exclude 变更、watcher 生命周期与进程重启），报告 .runtime/rust-3.0/context-rerun-20261130/linked/case-jvsrJC/report.json。
- rust-context-watch-smoke.mjs：使用已保留 int8-gather-v2 语义资源包，6 项通过（本机 Windows E5/BGE/HNSW 监听、暂停/恢复、取消、重启、删除证据与损坏数据库隔离），报告 .runtime/rust-3.0/context-rerun-20261130/watch/case-xX4moe/report.json。首次运行以真实 os error 112 失败，原错误保留；释放经批准的 Python 构建目录后，使用相同二进制与资源重跑通过。
- rust-context-management-smoke.mjs：9 项通过（六动作及别名、持久原文、完整消息分组、实际回环 Provider 请求、检查点读回、Strict 审批与停止），报告 .runtime/rust-3.0/context-rerun-20261130/management/case-TSXhWI/report.json。模型请求是本机 loopback fixture，不代表真实模型质量。

以上均为本机单一 release 的定向验证，不核销冻结正式题集、召回/延迟门槛、四平台语义资源、网络文件系统、全量并发/故障矩阵、真实模型质量、Electron 包验证或完整 3.0。

空间回收只依据此前逐路径批准：.runtime/rust-3.0/target/debug 在复核时已不存在；仅删除 ReverieCli-py/build/venv 和 ReverieCli-py/build/lib，二者复核字节数分别为 342,733,804 和 19,954,168。清理后两个精确路径均不存在，G 盘可用空间从 382,550,016 bytes 增至 787,730,432 bytes（净增 405,180,416 bytes；Windows 四舍五入/分配单位会使净增小于扫描文件逻辑字节总和）。保留整个 .runtime、所有验收失败/成功收据、语义资源、SQLite、媒体及虚拟磁盘；1.txt/2.txt 未变。清理通过 workspace 文件 API 完成，未触及批准清单以外路径。

后续顺序：先处理无需提交的 Context/GUI/TUI/扩展/模式集成独立切片；磁盘 rollback 仍需尊重 checkpoint-recovery-plan.md 中“批次提交后”的依赖，但当前未授权提交，因此不在本阶段实现该项。保持完整 Goal active。

#### TUI Windows 分块粘贴边界（2026-11-30）

`ReadConsoleW` release 的常规 TUI 19 项通过；分块 bracketed-paste 标记探针在显式 Enter 前提交 `0~PASTED_中文😀`。独立诊断构建记录到完整粘贴的 `ReadConsoleW` 返回值含完整 ESC 标记，而延迟分块场景的返回值以 UTF-16 `0030 007E`（`0~`）开始、没有 ESC。当前源码不含诊断钩子。`node-pty@1.1.0` 探针把原始分块传给 ConPTY 输入 socket；现有证据把丢失范围限定在注入调用与 `ReadConsoleW` 返回之间，尚未确定 host 写入、Console/ConPTY 内部处理或真实终端主机的具体行为。2026-12-01 新构建 SHA-256 `8E91EB64CDA5D71C131715B89964A589B4DF64D6BA527AFB5BD5E619041E3242` 的标准 TUI 19 项通过，split-marker 场景再次复现提前提交。该边界继续列在 `UNVERIFIED.md` 第 42 项；SHA-256、原始跟踪、失败收据和后续验证项见 [2026-11-30 续接记录](continuation-20261130.md)。在证明不会改写合法 `0~` 文本前，不做启发式剥除，也不降低验收标准。总 Goal 保持 active。

#### TUI 分块标记写入间隔与 ReadFile 对照（2026-12-01）

在当前 Windows release（`D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`，SHA-256 `8E91EB64CDA5D71C131715B89964A589B4DF64D6BA527AFB5BD5E619041E3242`）上，标准 TUI 验收仍为 19/19 通过，证据 `.runtime/rust-3.0/tui-smoke-current-20261201/case-rfVup4/report.json`。隔离副本脚本改变两次 host write 的间隔，拆分 ESC bracketed-paste 标记的 0／1／5／20／50／100 ms 六组均在显式 Enter 前提交 `0~PASTED_中文😀`，断言 `2 !== 1`；正文／CRLF 分块但不拆 marker 的 0／20／100 ms 三组均通过全部 19 项。证据在 `.runtime/rust-3.0/tui-split-probe-20261201/`，只改隔离验证脚本，没有改原脚本或产品源码。

独立 MinGW `ReadFile` 探针（`.runtime/rust-3.0/tui-readfile-probe-20261201/readfile_probe.exe`，SHA-256 `CFB7E9A1AB1C28FB5EF9EF76037B4C0D01B656C3AACF8009885D40413A674600`；结果 `.runtime/rust-3.0/tui-readfile-probe-20261201/report.json`，SHA-256 `62E354893F99F7BD56DB0EB24B397EE98B9FC52A4084A5B118AE395B77D6ED14`）记录了 6 组 one-shot 与 6 组 marker-split 输入。one-shot 原始字节保留 `ESC[200~`／`ESC[201~`；split 结果六组一致，以 `0~` 开始并以 `~` 结束，marker 已不在读取结果中。该程序输出中 CJK／Emoji 变成 `?`，因此只用于判断 marker 字节边界，不用于证明 Unicode 保真；报告也没有保存运行器 console 诊断日志。

结论仅适用于这组 node-pty／ConPTY 验证路径：间隔变化不能避免复现，且丢失发生在该 `ReadFile`／`ReadConsoleW` 探针读回之前；尚未识别内部具体组件，也没有真实交互终端主机证据。`UNVERIFIED.md` 第 42 项保持未解决；不剥除合法 `0~`，不降低断言。下一步是人工真实交互终端粘贴，或可观察更低层 ConPTY／Console 边界的只读探针。本轮未保留诊断钩子，未改产品 TUI 代码。

#### TUI 独立系统 ConPTY 探针补充（2026-12-01）

独立 C 探针以同步 WriteFile 和原始 ReadConsoleW UTF-16 在系统 ConPTY 中复现开头标记丢失，范围收窄到 host 写入与 console API 返回之间，尚未确定内部组件。对应 release 的常规 TUI 19/19 通过，但 split-marker 仍复现提前提交；合法字面 0~ 与分块标记存在字符流碰撞，因此没有安全无损的启发式修复。第 42 项保持 UNVERIFIED；完整报告、605 项哈希清单和原始收据见 [2026-12-01 续接记录](continuation-20261201.md) 及其链接的独立证据目录。

### 2026-12-02 阶段证据增量（不核销完整门槛）

- Context Engine N04 只读候选窗口诊断已记录在 2026-12-02 续接记录（仅本地记录），并由 `.runtime/rust-3.0/context-quality-n04-production-window-20261202T124611Z/` 封存。该单题／单索引结果显示扩展请求 128–4096 时目标未进 200 个 ANN 候选，34,968 时在生产排序第 39 位出现；只说明本例对候选窗口敏感，不足以调整生产参数，也不代表冻结 Recall 或性能通过。正式冻结语料仍缺 1 项；CPU GPU-off、预热 N=16 p95 仍未运行。
- NVIDIA Nemotron 3.5 Super VL 的真实本机 Electron→Rust release→项目 SQLite→loopback Provider 图片链路已有 9 项阶段检查和标准模型 8 项回归通过。Release SHA-256 `653a245d008a2bf678a86b784c3d653ce27c7b34072554c0234d5542e64af1c7`，UI build `11339a51cf70f3ee`；独立只读读回、报告和原始证据见 `ReverieCli-rs/.runtime/rust-3.0/supervl-electron-20261202/` 及 [NVIDIA 迁移计划](nvidia-migration-plan.md)。这不核销真实 NVIDIA 服务、账号／额度、模型理解质量、物理输入、跨平台、正式包或完整 GUI 验收。
- 同一 Super VL release/UI 的真实 Windows 原生文件选择器导入、Electron→Rust→NVIDIA loopback 图片请求及 SQLite 重启恢复场景新增 9 项检查通过；5 次请求均为预期 NVIDIA 路由，恢复请求保留原图片摘要。证据与截图限制见 2026-12-02 续接记录（仅本地记录） 和 [NVIDIA 迁移计划](nvidia-migration-plan.md)。这是本机协议与恢复阶段证据，不证明真实 NVIDIA 服务、理解质量、物理输入、正式包或完整 GUI 验收。

- 本机 Electron GUI 询问／审批 smoke 记录 11/11 检查通过、0 错误，release SHA-256 653a245d008a2bf678a86b784c3d653ce27c7b34072554c0234d5542e64af1c7。报告、构建元数据绑定限制、截图读回及取消／pending 重启缺口见 2026-12-02 续接记录。此为 GUI 阶段证据；UNVERIFIED.md 第 31 项保持开放，不核销完整 GUI/TUI、IME、物理输入或完整 3.0。
- 2026-12-03 询问生命周期增量已核实普通／AiO 回答与取消，以及普通 pending 正常退出后的 interrupted、旧 ID 拒绝、冷启动不自动执行和“继续任务”新 ID 原题重问。最终 Rust release SHA-256 `64024b4a52d553a37f7ec35513285323062a314c16e04a2cfbfa217e08655da9`，UI build `43080868d040e99d`；workspace 389 passed／3 ignored、UI 705 passed／1 skipped、fmt／Clippy／构建通过，SDK shutdown 6/6、基础 release 6/6、Electron question 7/7、Strict 11/11。独立 SQLite/HTTP/IPC 读回证明 PENDING 用户轮次只一条、已完成命令不重放、仅完成原未结束的问题结果；823 native／9 UI-runner／109 UI 构建文件无漂移。完整证据见 [询问计划](question-lifecycle-plan.md)、续接记录（仅本地记录） 和 `.runtime/rust-3.0/question-lifecycle-20261203T061735Z/README.md`。此前失败保留；后续两处集成修复的独立复核、AiO pending 重启、异常退出、TUI/EOF、物理输入、跨平台和最终实包仍开放，UNVERIFIED 31 不整项核销。WStyle 深 TEMP 敏感性另记第 85 项，短 TEMP 全绿不等于深路径修复。

以上只补充可追溯的阶段证据；全量 3.0 各目标、原门槛和 UNVERIFIED 项保持有效，完整 Goal 仍为 active。

2026-12-04 UTC 03:53 续接：上一轮分类为 progress，04ad592 存储提交及三项 AiO 修复的 RED/GREEN 有实际收据。当前仍为 main/04ad592，index 空且无遗留产品/构建进程。原生三文件已局部 rustfmt；读回确认原生 7 passed、fallback 控制 4 passed。新 aio-projection-attempt03 的37个选定路径已写入既有验证树，未改变主工作区构建。首次 amendment guard 发现验证树已含上一轮定向 GREEN 的未格式化修复，因此在写入前拒绝；逐项确认后归档全部旧选中字节，仅允许旧版、新版或三份文件格式化后与新版完全一致。完整 fmt/Clippy/workspace/release/UI 检查正以 aio-exact-validation-attempt04 串行执行，新真实运行尚未开始。两份只读 Python 测试参考被纳入前后摘要检查；不执行 Python，不访问缺失/隔离资源。A 构建和运行勾选保持开放，B/C/D 全部原范围与门槛不变，总 Goal active，无新提交/推送/发布。

2026-12-04 UTC 04:23 后续：精确 AiO 投影新候选已完成 fmt/Clippy/release workspace 279 passed、3 ignored/release，UI typecheck/core-types/suite 746 passed、1 skipped/build；EXE 7367446fb5569a2a4bb885f08ddeffe023782570f3f26eb8785fa95b5d9bbfae，UI30035f25069bf945。独立三项修复复核报告 aio-checkpoint-review-fixes.md 未发现新代码 MUST-fix，但实际运行尚未闭合。真实 Provider18、modes13、shutdown6已过，旧模式 verifier 的 unavailable 断言已按现有 Windows 实现修正并纳入第38个选定路径，编译源码/UI未变，明确复用原构建收据。验证树缺少 EXE 旁原生桌面组件导致首次桌面失败；仅从项目内现存 computer-use-source 复制了与 embedded manifest 完全一致的 agent-desktop.exe，原件不变，无恢复隔离资源。随后实际收据证明 native timestamp 比 Node 上界即时采样晚1ms，verifier在采样上界前增加真实25ms事件循环等待，严格时间比较保持不变。再次运行通过前台/角色检查后复现产品取消文案回归：同批后续写入已经 cancelled/not_started 且未执行，但 pause boundary 将原因改成 Run cancelled while paused，原 before-tool-execution 断言失败；新聚焦 Rust RED 正在编译。本轮全部失败与逐次投影保留，A保持开放。主工作区旧7989/47d78构建已按字节归档，便于后续主集成候选构建。没有新提交/推送/发布，总Goal active。
