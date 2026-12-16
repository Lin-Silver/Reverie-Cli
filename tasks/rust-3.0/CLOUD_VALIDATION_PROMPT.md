2026-12-04 UTC 05:22 当前状态：完整 Goal active，A 的新候选运行和提交门仍开放。三项原审查修复已复核，后续实际运行又复现取消边界文案及手动控制事件缺 owner。取消修复 attempt05 已通过原生 280 项／3 ignored 和 release；完整 UI suite 745 passed／1 failed／1 skipped（原 15 秒归档恢复用例超时），原四项单独重跑通过且未改门槛。owner 最小修复已纳入38路径 attempt08，attempt06 正串行验证，完整 UI 仅采用单 worker。最终新 EXE／UI 身份及真实 Electron 矩阵、物理读回、唯一性仍待收据。旧候选与所有失败保留；B/C/D 未完成，不可将本地未提交代码假定为云端已有。

> 文档导航修订（2026-12-12）：[主计划、专项合同与历史证据入口](README.md)统一说明各文档职责。下文旧‘当前’、接口数、原件路径和保留要求均属于各自日期；2026-12-11 部分原件已按单独授权退役。历史通过、授权和仍在运行的描述不能推定为今天状态；当前验收须绑定实际候选。官方 Cubism 已移除的决定优先于旧要求。

**2026-12-13 基础版范围更新**　[九项首发重点与 Gamer 边界](gamer-basic-release-scope-20261213.md)优先于下文冲突表述。Gamer 完整运行时、四部作品、类型矩阵及配套独立导出留作后续目标，不阻塞 3.0.0。首发保留既有入口、数据兼容和权限回归，核验随包内容与许可。后台控制及其余适用验收要求不变。

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制及其它适用要求保持。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

# 云端 Agent 验证提示词

2026-12-03 本地续接以仓库根 `Plan.md` 和 `continuation-20261203.md` 为入口，完整 Goal 继续 active。维护者本轮允许已验证依赖闭包的本地提交，不允许推送／发布；云端不可假定这些本地变化已同步。独立 WStyle 修复已本地提交 `ec19cab`，其余统一基线仍在收尾。

当前续验（2026-12-04 UTC）覆盖后文旧快照：原生 `7989ff97` / UI `47d78c22d118a16d` 的自动验收阶段七组及执行阶段 Answer/Cancel/Stop 均已有真实运行和独立读回。后者为 12/12/11 项实际检查与 11/11/10 组独立核验；最终截图和稳定输入/输出唯一性已检查。目录恢复、Windows 点/空格和 queued/paused orphan 入口的真实 RED 已修复。存储基础层 HEAD+八路径精确投影已过 fmt/Clippy/release workspace 239 passed、3 ignored/release/真实存储进程 8 组、7 HTTP，已本地提交 04ad592；AiO 37 路径投影正在独立验证，A 的提交门仍开放。不能用完整 dirty 工作区的通过认证未验证投影。本轮证据 `A-validation-current.md` 及全部历史失败保留在 `.runtime/rust-3.0/continuation-20261203T120018Z/`。B/C/D 和全部原门槛继续开放，无推送或发布。

当前实际 Windows 原生候选 SHA-256 `d03ab05e847d2a28ba6fb7e768c6104b4c640d0de1188cdd5bf7d8494499a74b`，fmt/workspace395 passed/3ignored/Clippy/release成功，Provider18、附件14/26HTTP、MCP媒体5/21HTTP、模式13/51HTTP、shutdown6和ConPTY19通过。AiO review child事件owner、Stop映射、durable cancelled已接通；UI0249bd18的Answer/Cancel、UIa276804d的Stop分别有实际通过，但最后截图发现执行回复重复，补强真实断言后的case-qmZjeE为2!==1，renderer正在修复。不能把这些旧切片混用为最终UI或完整Task A通过。执行证据在`.runtime/rust-3.0/continuation-20261203T101119Z/`，历史失败全部保留。

Custom Provider/C1合同测试仅准备且未注册／运行，不代表迁移完成。维护者明确要求Gemini `/provider … test`使用原生Gemini探测；累计reasoning缓存、完整终端/probe、三布局与恢复仍按Plan实施。Checkpoint仍等待依赖完整基线提交后实施R0–R6，不修改冻结v7。

你负责 Reverie CLI 3.0.0 Rust 重写的独立验收。本地主会话继续实施 Rust；请检查当前 `main` 的真实状态，不能把计划、旧 Python 成绩、模拟服务或编译成功写成完整产品通过。

仓库：`https://github.com/Lin-Silver/Reverie-Cli`。仅保留 `main` 与 `Reverie-Cli-py` 两个分支，不创建额外分支或 PR，不移动归档分支，不修改版本标签、Release、latest 或 plugins-latest。最终纯 Python 2.5.5 的源码为 `070fa25b07692c90c56a6b00a9a969ff2abb7804`，标签对象为 `c3c160329c2af044ef8e2061266a48df03aca5ee`，Release ID 为 `454958491`。Python 已结束本会话收尾，不重新构建或重发 2.5.5。

先读取仓库的适用指令和 `tasks/rust-3.0/plan.md`、`phase1.md`、`phase0B.md`、`UNVERIFIED.md`、`progress.md`。固定当前 `main` 的提交 SHA、Rust/Cargo 版本、系统、CPU、内存、缓存策略和输入摘要。实施状态以源码和实际运行结果为准；发现尚未实现的功能，列为未实现，不用占位响应验收，也不因缺实现而降低题集或门槛。

附件批次续接实现包含手动上下文检查点恢复、旧会话默认模型固化、会话生命周期、附件/fresh/resume、Anthropic 媒体、MCP 图片/音频投影及 AiO。2026-11-29 该批来源内核 SHA-256 为 0c8710b3d8e19843337d73dfbc3d1df6640a02f531673dba6acf2176028eff47；workspace 310 passed/3 ignored，Electron 627 passed/1 skipped，fmt/Clippy/release/typecheck/build/Windows unpacked 打包通过。这是后续 NVIDIA 迁移前的历史身份；当前 NVIDIA 状态见下段及 nvidia-migration-plan.md。本批仍是 main 的本地 dirty 工作，尚未提交/推送；云端必须先核对自身来源是否包含这些变更，不得假定远端已经同步。当前和历史证据分别见 [2026-11-29](continuation-20261129.md)、[2026-11-28](continuation-20261128.md)，不可混用程序身份。

Windows 候选 build ce7c1e39666c6dec 的 asar 107 个构建输入及单独 build receipt、可信清单与上述内核核对一致，536 个源码摘要与 1.txt/2.txt 未漂移。附件 11 项/25 HTTP、MCP 媒体 5 项/21 HTTP、实际 picker/Composer/双根/重启完整组合 8 项（总计 5 HTTP）、包内三进程纯附件恢复 3 项（1 HTTP/1 条用户消息）、GUI 4 项通过。历史媒体现由 SQLite 不透明 source_id 绑定原根及完整 marker；没有字节快照，未知/伪造来源、缺失或篡改原文件继续拒绝，不读新根同名文件，旧 marker 兼容。原文件仍在上一隔离根，故此前“等待快照/当前根二选一”不再构成本批阻塞；fork/resume、软删除、backup 及原始历史行不变有回归。AiO 同一当前内核原生窗口 7 项/37 次回环模型及 Computer Use 23 项（含双内核互斥/取消/按键释放）通过；本批完成不代表完整 Electron 主动调度、真实模型、四 DPI 或 7200 秒通过，见 2026-11-29 记录。

原失败不得改写：旧 7721 内核 electron-attachments/case-9QcEkv 首阶段 6 项通过、恢复失败，父脚本退出 1、整体 passed:false；旧 case-Rmhw7o 的首阶段 passed:true 不算整体成功。当前来源首次 case-FohcaQ 在 renderer 初始化超时、未进入附件断言，原因未定；相同脚本后于 sr-ea-retry/case-8rwxe2 取得整体 8 项成功，没有放宽超时或断言。原 AiO 焦点/时间戳失败和 D 盘旧 GPU 启动失败继续保留，当前 G 盘候选成功不证明旧失败已定因。

附件候选 689 个已暂存文件与包逐字节匹配；唯一打包占位排除是已核对大小 0 的 .gitkeep。仍缺少 1 份被 Defender 阻止的旧技能参考文件，未读/未恢复，full_asset_set_verified 为 false；旧 948 项属于历史口径，不能称当前完整资产验收。NVIDIA 后续迁移已有下段本机证据，ModelScope 视觉仍明确拒绝；外部真实 Provider、真实 OAuth 账户、其他平台、Context Engine 全质量门槛、扩展全生态、Gamer 既有入口与数据兼容回归、正式发布仍未完成或未验证。按主计划“后续开发规划与检查”推进独立验收；测试样本不能替代真实服务、模型或发行验收。
后续 GUI 会话导出已使用同一 0c8710b3 内核及新 UI build 851907f7dbfe8cba 完成本机源码 dist 的 Electron 验收：81 个测试文件通过/1 skipped，658 tests passed/1 skipped，typecheck/core-types/build 通过；真实 Windows 原生目录选择下普通/AiO 各 143 条消息、Markdown/JSON 及伴随文件字节相等、两次取消、错误传播、SQLite 原始行和草稿不变共 7 项通过。见 [导出验收](session-export-20261129.md)。这不是新实包；上文 ce7c1e39666c6dec 与 627 tests 是前一批历史证据，不能认证新 UI。复验命令为 `node scripts/verification/rust-electron-session-export-smoke.mjs <绝对内核路径> <项目内证据目录>`，使用隔离数据和实际原生选择器，不连接真实供应商。核对内核摘要、UI build、完整 report.passed、所有文件与 SQLite 收据后再报告。完整产品 Goal 保持 active；清理仅覆盖主计划列出的三个已批准精确缓存路径，不覆盖历史证据或整个 `.runtime`。

后续 NVIDIA release 为 `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`，SHA-256 `1f2402e212b0f65199e36c22b7b1e0a7c1b99a48b7a0ec4f1d8ec77844fd093e`，UI dist build `50f7524d703858d3`；尚无对应新实包。保存的 workspace 333 passed/3 ignored、UI 660 passed/1 skipped、NVIDIA HTTP 16 组/24 请求、release ConPTY 5 组、ModelScope 12 组/40 请求、TUI 19 组见 [NVIDIA 证据](nvidia-migration-plan.md)，本轮未重跑上述套件。2026-11-30 实跑 Electron 源码 dist `nv-electron-release/case-AKWCT7/report.json` 通过 6 组／3 HTTP，含 MiniMax xhigh／high 两次 POST、当前会话与工作区默认的显式作用域、新会话继承、旧会话隔离和 SQLite 去重／不落凭据；三张截图已检查。原 run8 磁盘失败及本轮 case-TKAmy3 错误继承假设、case-4Fw962 设置页导航失败保留，未将失败改写为成功。当前功能通过不认证实包、真实服务、模型质量或完整 GUI 质量，Settings 顶部未样式化 AiOPanel 仍在。三个缓存路径已获批准；debug 已不存在，两个 Python 构建目录仍在，G 盘读回 8,714,387,456 bytes 可用；助手未执行删除，不能扩展为整删 `.runtime`。保留完整失败、SQLite、历史媒体／夹具、旧候选、验收 VM 及项目外 Junction 目标。存储碰撞兼容方案已确认但未实施：归属明确旧目录原地复用，冲突新项目加路径摘要，混合 owner 不自动拆分；短路径 smoke 不等于修复。完整 Goal 继续 active，不提交/推送/发布。

按以下顺序工作：

市场来源增加 `node scripts/verification/rust-markets-smoke.mjs`，检查四个按需来源、手动目录/固定 Git/HTTP/MCP Registry、不同清单共用仓库、分页与 cursor、清单 SHA-256、来源版本、损坏缓存保留、并发修改、取消及重启。来源中的 command 只作元数据，不得执行；不得把目录内容哈希当成发布者签名。Windows 隔离 Git/HTTP 检查不替代四个远端完整原生下载、包安装、许可、OAuth 和更新验收。`dcb99f4` 的六个 CI job 已回读通过，市场新增来源仍须按实际提交另验。

原生 Skills 增加 `node scripts/verification/rust-skills-smoke.mjs`，须将最终程序连同相邻 `builtin_skills` 用于独立部署。检查已有两个上游清单的 25 个摘要与许可、注册目录、用户/工作区同名优先级、Gamer 模式限制、YAML 及显式调用策略、Unicode 全正文分块、引用文本边界、会话/草稿/重启和修订保护。固定正文在模型请求前完整加载，记录正文 SHA-256/字符数/complete；缺失、空正文及整个强制块超 128,000 字符必须阻止执行且不请求模型。随后验证全部模式、分叉/轮换、插件来源、真实模型遵循和完整平台矩阵；这段原生 Skills 增量不代表市场、OAuth、Hooks 或自动更新已经完成。

原生后台监听增加 `node scripts/verification/rust-context-watch-smoke.mjs <实际程序> <真实资源目录> <manifest-sha256>`。验证原生文件事件、嵌套目录替换和忽略规则变化、结构与语义修订追赶、暂停恢复、项目范围取消、上一完整代际保护、进程重启和不兼容语义库隔离。GUI 自动更新开关与 `/context watch on|off` 使用同一 `auto_index` 设置。Windows 基本结果不能替代 Linux/macOS、网络文件系统、事件溢出或完整并发故障矩阵。

exclude 单独变化与父目录生命周期增加 `node scripts/verification/rust-context-ignore-watch-smoke.mjs <实际程序> <独立输出目录>`。2026-11-30 本地未提交开发候选 `7bd1fd0912f8bb00a16680aafa1e3009e6ba1eea3b93ad43e5d11f605b2548bb` 已通过 Windows release SDK 19 组，最终 SQLite 完整性／文件集合受测；最终源码 workspace 349 passed／3 ignored，fmt／locked Clippy／release 均 exit 0。Windows 现用工作区根原生递归监听避免子目录句柄阻止祖先重命名；Linux 仍须原生核对 `.git`／`.git/info` 两级监听。保留 `/source.md` 根夹具和嵌套独立规则，别恢复被根规则遮蔽的断言。后续同内核 Electron 7 组／3 HTTP、独立 Windows 解包 build `6a4b0f98dee27e36` 的 GUI 4 组和附件恢复 3 组／3 进程均通过，截图及源码／输入／包身份读回见 `context-ignore-watch-20261130/desktop-package-readback.json`；复用已有安全资源，`full_asset_set_verified=false`，不是正式安装器或真实厂商／模型质量签核。命令、身份、旧失败与探针见 `context-ignore-watch-plan.md`；完整资源、正式安装器、其他平台、linked worktree／外部 common-dir、网络文件系统、事件风暴／溢出与完整并发仍开放。先取得维护者指定的实际源码，旧提交或旧 Electron 成绩不能认证该未提交候选；不要重复已完成阶段。

新增四种模型协议的基本检查为 node scripts/verification/rust-provider-smoke.mjs：运行实际 Rust HTTP、文件工具及持久化，不能把测试用不透明签名当成真实模型签名验证。Linux／macOS 运行 PTY 前须用 npm_config_build_from_source=true npm rebuild node-pty --prefix ReverieCli-ui 生成原生验证依赖；这是第三方 node-pty 的构建准备，客户端不依赖该构建时的 Python。原 CI 的缺模块和 posix_spawnp 失败保留，不通过跳过终端用例使其通过。

新增原生命令检查为 `node scripts/verification/rust-command-smoke.mjs`，须运行当前来源的真实 Rust 程序，验证实际 argv、stdin、双路 Unicode、输出上限、权限／审计、取消、超时、正常退出后的后代回收；平台的脚本审查是启发式策略，不能改称系统级沙箱。桌面探针已增加命令进度的单卡片和审批后运行状态，终端探针增加完成前可见输出；应根据 `run.finished` 判断完成，运行中可输入的 composer 不应被当作已结束证据。提交 `5a479f8` 和 `9ca0212` 的四平台 Test 现已回读通过，后续代码仍须按其实际新来源独立验证。

Context Engine 的实际检查增加 `--context-engine lookup` 的七种查询和 `rust-run-smoke.mjs` 的显式 `codebase-retrieval`。重点验证父子作用域、歧义／未解析引用、变更源文件与引用目标后拒绝旧证据、schema 2 一致性备份及实际恢复、Windows 深层索引路径、关闭自动索引时的显式查询，以及切换项目后原任务仍使用原执行目录。严格权限只在已配置 `strict_allow_read_only=true` 时豁免读取审批，不能扩大该规则。当前推断解析和文本 task／explore 不等于完整语言服务器、语义、记忆或历史；这些功能须继续按真实实现验证。

增加 `node scripts/verification/rust-parser-smoke.mjs`，检查十种新增原生语法的定义、正文和内容摘要，再扩展全部语言构造、导入／别名、动态接收者与文档／配置矩阵。相同文件 stem 中的同名定义必须保持歧义，不能因集合去重变成唯一目标。解析修订变化必须重建派生分析。`4b1d087` 的四平台 Context Engine 检查通过，但 macOS arm64 的终端取消检查失败：旧探针只等服务端发出数据就取消，未等 Rust 接收。当前探针先核对原生显示与 SQLite 部分文本，再取消并保留原断言；必须以新来源的真实 Mac CI 确认修复，不能把 Windows 通过改称 Mac 通过。`b38e130` 的 Apple Silicon 新语法检查通过，但终端在碎片粘贴阶段提前退出；失败日志保存继续完善，不假定其根因等同前一个取消问题。

执行 `node scripts/verification/rust-resources-smoke.mjs` 和 `cargo test --manifest-path ReverieCli-rs/Cargo.toml -p reverie-context --test resources --locked`。分别核对清单固定身份、模型／tokenizer／runtime／许可文件、实际大小／SHA-256、原生架构及危险路径拒绝；被暂存的目录不能被当作已激活模型。夹具只有格式头和测试字节，不证明 ORT 或推理健康。后续真实包必须取得原始模型及量化过程摘要，并验证加载、更新、回退、卸载和取消。

真实模型检查：取得适用平台的固定资源包后执行 `node scripts/verification/rust-semantic-smoke.mjs <actual-executable> <real-bundle> <manifest-sha256>` 和 `node scripts/verification/rust-semantic-sdk-smoke.mjs <actual-executable> <real-bundle> <manifest-sha256>`。Windows 通用 Gather INT8 候选 manifest 为 `f87fd5c838935dfdb5ede89886d9896000aa76a4a9592d9cdb8553abeb3f7d91`，共 449,946,508 字节；不要将 Windows 包用于其它架构。资源健康、原子激活、坏模型拒绝、Agent 版本固定、回退、取消和重启后删除已有本机 10 项 SDK 证据，GUI 管理页及 `/context` 终端命令已接入同一内核。当前已使用 USearch 2.26.6 的持久 HNSW 图；图和向量同事务提交，schema 1 先一致性备份后迁移，fork 共享校验后的图缓存。另查 ANN 召回损失、损坏图、恢复、自动语义追赶及完整质量、延迟、并发与四平台加载。资源生产脚本是外部 Python 工具链，Rust 第一方程序不调用它。

具备实际 Electron 环境时，可执行 `node scripts/verification/rust-electron-smoke.mjs <output-directory> <real-bundle> <manifest-sha256>`，验证资源页、真正的本地推理和删除确认。检查必须等待桌面宿主完成结果交付、输入框恢复与异步资源列表加载；仅收到内核 `run.finished` 不能证明宿主交付已结束。核对实际提交序列与权限请求归属，不跳过重复提交、中文显示、审批或原文断言。本机终端曾实际暴露缺省字段崩溃及汉字间多余空格，现有 9 条原生 PTY 检查包含原文显示回归；完整物理键盘和终端矩阵仍未验收。

1. 执行 Rust 锁定构建、测试、格式和 Clippy：`cargo fmt --manifest-path ReverieCli-rs/Cargo.toml --all -- --check`、`cargo test --manifest-path ReverieCli-rs/Cargo.toml --workspace --locked`、`cargo clippy --manifest-path ReverieCli-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings`、`cargo build --manifest-path ReverieCli-rs/Cargo.toml --release --locked`；缺少工作区时明确记录缺失，不能伪造命令成功。
2. 对实际构建的程序运行 `node scripts/verification/rust-smoke.mjs`、`node scripts/verification/rust-session-smoke.mjs`、`node scripts/verification/rust-context-smoke.mjs`、`node scripts/verification/rust-run-smoke.mjs`、`node scripts/verification/rust-tui-smoke.mjs`，以及帮助、版本、`--kernel-info`、`--context-engine` 和 `--sdk-bridge`；先 `npm ci --prefix ReverieCli-ui --ignore-scripts` 准备实际 PTY 和 headless xterm。检查 UTF-8 JSONL、请求 ID、事件到最终响应、实际文件工具、审批和自定义回答、并发项目隔离、取消、EOF 和正常关闭，确认第一方运行进程树不依赖 Python。本地 HTTP 模型夹具只能证明协议及真实 Rust 工具行为，不证明外部真实模型的质量或服务兼容。扩展终端探针设置 `REVERIE_TUI_SPLIT_HOST_MARKERS=1`，核对跨 host write 的边界；本机 ConPTY 已实测失败，不能将正常完整边界通过改称该扩展用例通过。
3. 比对 `sdk-protocol-baseline-v1.json`、`component-protocol-baseline-v1.json` 的全部协议与生命周期；按实际已实现 action 执行配置、独立会话、原文持久化、Provider、流式响应和真实工具链。
   桌面桥接另执行 `npm run build:main --prefix ReverieCli-ui` 和 `node scripts/verification/rust-desktop-bridge-smoke.mjs`；具备 Electron 原生窗口环境时，再执行 `npm run build:kernel --prefix ReverieCli-ui`、`npm run build --prefix ReverieCli-ui` 和 `node scripts/verification/rust-electron-smoke.mjs`。先检查 `npm run check:core-types --prefix ReverieCli-ui`，不可重新生成类型掩盖契约差异。核对三选项加自定义、明确提交、普通询问与权限状态分离、后台会话、原文和中断恢复；基础窗口夹具不等于完整产品或真实模型验收。
4. 运行 `node --test scripts/verification/context-evaluation.node-test.mjs scripts/verification/context-ndcg.node-test.mjs scripts/verification/audit-python-baselines.node-test.mjs`；读取冻结语料与标签摘要，不能修改题干、证据、切块和返回预算以改善分数。
5. 冻结题集共 48 题、四领域各 12，16 basic／32 hard；每题 30 次。每个原生片段评价只计前 72 行，完整原文保留，按完整原文去除完全重复片段后取前 10；预算使用 Python 历史 Unicode 字符数÷4 的向下取整估算 12,000 tokens。证据须完全覆盖且文件、位置、内容版本一致；逐题取 30 次 Recall 均值后宏平均，分领域、范围及波动另报。
6. 基础检索质量不能下降，hard Recall@10 须至少比 Python 的 `0.05260416666666667` 高 `0.10`；nDCG 只观测，required=2、supplementary=1，增益 `2^grade−1`，返回片段与证据一对一、优先 required、同等级增广匹配，理想排名取全部证据降序前 10。
7. 同机、同语料、同输出和持久化合同，冷进程及预热各至少 30 次，测启动、完整索引、基础检索中位数与 nearest-rank p95。必须等实际正文组装和索引提交；缓存返回不算完整重建，分别报告新进程、索引缺失及文件系统缓存。减半的基础检索汇总单位未定，报告逐题和整组 16 题两种分布，不能自行宣布硬门槛通过。
8. Windows 性能参考机为 Ryzen 5 5600X、6 核 12 线程、约 24 GiB；本地 CPU 语义链关闭 GPU、单查询并发、N=16，预热 p95≤2 秒。云端硬件不同时只报告实测和限制，不与该参考机直接判等。
9. 校验 E5／BGE 固定模型、tokenizer、量化和运行时资源的许可与摘要，验证四平台本地 CPU session、离线导入、损坏包和 GPU 失败回退；Intel ORT 1.31.0 固定源码当前取得失败，列为缺失证据，不能替换其他版本后称同版本验收。
10. 执行旧数据一致性备份、兼容接续与实际恢复；执行全模式、市场、通用组件、真实 MCP／OAuth、扩展更新校验／原子激活／失败回退，以及 GUI／TUI 询问与换行等产品流程。
11. 完成 `UNVERIFIED.md` 中环境允许的剩余项目；真实物理 DPI、多屏、真实服务凭据和实际交付组件的许可等环境不足时，精确说明缺少什么。云端虚拟屏幕不能证明维护者物理显示器四档系统缩放验收。
12. 在可用原生 runner 上构建并运行 Windows x64、Linux x64、macOS arm64／x64，保存实际程序、摘要、来源与运行证据。不要在 Linux 的交叉编译结果上宣称 Mac／Windows 原生运行通过。

所有输出保存在当前仓库的 `.runtime/cloud-validation/<来源SHA>/`，源码与许可明确的测试资料才能提交；不得提交凭据、真实模型隐私输出、用户会话或大体积构建缓存。本次默认只验收与报告，不修改正在实施的产品源码。发现缺陷时记录实际重现、最小原因与修复建议，交给主会话；若维护者另行授权修复，只触碰直接相关文件，提交并推送 `main`，事先重新核对主会话最新变更，不覆盖并发工作。

最终交付一个自包含报告：实际来源、命令、退出码、通过／失败／未实现／未验证状态、原始证据路径、平台与硬件限制。同步更新 `UNVERIFIED.md`，保持一行一个编号点，按用户明确决定移出的范围标记 REMOVED_BY_USER，不计为通过；其它项目只在有当前来源实际证据证明通过时核销；不得以历史成绩、静态检查或服务替身替代真实验收。

### 2026-12-03 新会话统一候选复验

UI c9ccf7fa464cf420 / 原生 d03ab05e 的真实 Electron Answer、Cancel、Stop 分别通过 12、12、11 检查，六个产品进程正常退出；独立 SQLite／HTTP／IPC／Git／文件及保存 DOM 分别通过 11、11、10 组，原输入与执行输出各一次，三张最终截图已检查。当前 fmt/release 构建 exit 0，EXE SHA-256 未变。既有同源原生 395 passed／3 ignored、UI 768 passed／1 skipped 等完整收据按摘要复用，未冒称重新运行。当前仅余 A 的本地依赖闭包审查／提交；B／C 和完整 AiO、资源、实包、四平台及原完整验收门槛继续开放。新证据：.runtime/rust-3.0/continuation-20261203T120018Z/A-validation.md 与 aio-independent-readback.json。原始失败保留；新 reader 首次误用 DOM 文件名属于取证脚本错误，已改为实际存在的 restart-settled-dom.txt 后完成读回，没有重复六个产品流程。完整 Goal active，无推送／发布。
