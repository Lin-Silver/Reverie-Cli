# Context Git exclude 监听修复 Implementation Plan

> **For agentic workers:** 使用 superpowers:executing-plans 逐项实施；保留完整 Rust 3.0 Goal。

**Goal:** 普通 Git 仓库及工作区内嵌套仓库的 `.git/info/exclude` 变化自动更新 Context 索引，保持 Git 对象与运行缓存不触发索引。

**Architecture:** 沿用当前扫描器的 Git 忽略语义和原生 notify 监听，补齐扫描器已经读取的 exclude 元数据及其父目录生命周期。Windows 复用 macOS 已有的单工作区根原生递归监听，避免源码或 Git 子目录句柄阻止父目录重命名；其他平台监听扫描目录及 `.git`／`.git/info` 两级非递归目录。所有平台保持精确事件过滤、取消和重建处理。暂不改变当前依赖对 gitfile／linked worktree／外部 common-dir 的解析行为。

**Tech Stack:** Rust、锁定的 ignore 0.4.25、notify 9.0.0、现有 SQLite ContextEngine。

**Spec:** `tasks/rust-3.0/plan.md` §2.4；`UNVERIFIED.md` 第 45／51 项。

## Global Constraints

- 在现有 main 工作树续接，保存无关 dirty/untracked、1.txt／2.txt 和历史证据；Python 冻结。
- 不提交、推送、发布或清理证据。checkpoint-recovery-plan.md 的提交前置不变。
- 只验证本次增量，不核销完整 Context、四平台、真实语义资源或长期稳定性验收。
- 证据置于 `.runtime/rust-3.0/context-ignore-watch-20261130`，Cargo target 沿用已在 D 盘的目录。
- 本项是已授权忽略规则合同的缺陷修复，无新增产品选项；按维护者持续实施授权执行，不重复请求已给授权。

## Review Focus

- exclude 文件创建、修改、删除后，搜索结果随索引更新。
- `.git/info` 与 `.git` 创建、重命名、替换后继续监听。
- 可扫描的嵌套仓库遵守自身 exclude；默认排除目录的内部事件仍被过滤。Windows／macOS 使用原生递归监听，其他平台只注册扫描目录及必要 Git 元数据目录。
- HEAD、index、objects 等 Git 元数据及 `.runtime` 事件保持过滤且不产生新索引修订；大规模事件风暴不在本批签核范围。
- 原有 `.gitignore`、普通源文件变化及 stop/drop 资源释放不退化。

### Task 1: 复现、修复和回归

**Files:** `ReverieCli-rs/crates/context/src/scan.rs`；`ReverieCli-rs/crates/core/src/context_watch.rs` 测试模块；必要的实际 release 验证脚本。

**Interfaces:** 保持 `scan::watch_directories(root, cancelled)` 与 `scan::watch_event_relevant(root, path)` 签名及 `ContextMonitor` 公共行为不变。

- [x] 添加真实 ContextEngine＋notify 测试，先证明初始 exclude 生效，再仅编辑 exclude，等待查询与修订更新；旧实现应在后一步超时失败，保存 RED。
- [x] 非递归平台在扫描目录下补充 Git 元数据监听；Windows 复用 macOS 的根递归监听以避免子目录句柄，Git 事件只放行 exclude 与两个父目录；两项原生 watcher 回归 GREEN。
- [x] 覆盖生命周期、嵌套仓库与 Git／缓存噪声；旧 watcher 测试一起通过。
- [x] `cargo fmt --manifest-path ReverieCli-rs/Cargo.toml --all -- --check`：exit 0。
- [x] locked workspace Clippy（all-targets、`-D warnings`）、workspace tests、release build：exit 0，13 个测试汇总合计 349 passed／3 ignored／0 failed。
- [x] 同一新 release EXE 的 SDK 19 组真实监听检查通过，SQLite integrity_check 为 ok，最终文件集合为 `nested/source.md`；二进制身份及全部失败样本保留。
- [x] 更新本计划、主计划、UNVERIFIED 和持续台账，完整 Goal active。

## Ledger

- 2026-11-30：真实 notify＋ContextEngine 回归确认初始 exclude 生效，仅清空 exclude 后 15 秒仍为 revision 1；测试 exit 101（0 passed／1 failed），日志 `red-native-watch.log`。已证实目录监听与事件过滤同时漏掉该路径。
- Pre-flight: scanner 提供目录集合和事件过滤，core watcher 消费这两个接口；只补齐已经被扫描器读取的元数据，其他索引和语义代际接口不变。
- SDK 首次夹具在 auto_index=false 下未创建 ContextEngine，随后仅设置 true 没有启动未存在的引擎，超时停于初始准备阶段；保留 `red-sdk` 失败，不算产品 RED。脚本现与既有 watcher smoke 一样先建立索引，再开启监听。
- Ruling: 使用现有项目台账和证据目录，不创建新 worktree，不执行技能默认 commit 或 workspace 删除；遵守维护者的 main 续接和保留证据要求。
- 第一版修复通过 fmt、locked Clippy、workspace 349 passed／3 ignored 和 release build；EXE SHA-256 为 `5f8b15165018a6ac3f5f837f1a952888714b96b7565ba48aaaf2b580e55bd06a`。真实 SDK `green-sdk/case-LME2Ca` 前 9 组成功后在 `.git` 重命名返回 EPERM，整体失败，不能作为完整运行 GREEN。
- Windows 独立最小探针 `rename-probe-UR95Fi/report.json`：无监听、仅父目录、父目录递归或工作区递归时重命名成功；监听 info 子目录时 EPERM，关闭句柄后成功。已定位为 Windows 子目录句柄阻止父目录重命名。
- Ruling: Windows 仅为 `.git` 使用一个原生递归监听句柄，避免新增 info 子目录句柄；源码目录非递归和精确事件过滤不变。这是保留既有目录替换能力所必需的修复；其他平台不扩大递归范围。
- 独立只读审阅未确认 Critical／Important 产品缺陷，指出嵌套 exclude 初始断言会被根同名规则遮蔽。已增加在根规则清空后、嵌套规则清空前仍不可见的断言；不放宽原断言。真实 SDK 发现的 Windows 句柄问题另外修复，审阅结果不代替运行证据。
- 扩展真实 notify 回归后，第一版实现于 `fs::rename(.git)` 确认 Access denied（Windows code 5），0 passed／1 failed、exit 101；日志 `red-directory-replacement.log`。在这份 RED 后才修改 Windows 句柄布局。
- Windows 句柄修复后的首次定向运行重命名已成功，但新增测试在有效文件集合未变时错误要求 revision 增加；`lib.rs` 的索引提交条件确认无变化不增修订。保留 `green-directory-replacement.log` 的 1 passed／1 failed，夹具改为重命名前先恢复 exclusion，并核对隐藏→可见→隐藏的实际查询变化；不修改产品 revision 语义。
- `.git` 单句柄中间方案通过两项原生 watcher 回归后，独立审阅指出句柄仍可能阻止整个嵌套仓库重命名；扩展同一真实回归后，在 `fs::rename(nested, nested.previous)` 确认 Windows code 5 Access denied，0 passed／1 failed、exit 101，日志 `red-nested-repository-rename.log`。中间 GREEN 不认证最终源码。
- Ruling: 以单工作区根原生递归监听取代 Windows 逐目录监听，取代上面的 `.git` 单句柄裁决 — 子目录句柄会阻止任意祖先目录重命名，回调无法在系统拒绝之前释放它；复用已有 macOS 布局是最小完整修复 — Windows 将收到过滤前的 Git／缓存树事件，大规模事件风暴及缓冲溢出仍需独立验收，第 51 项保持开放；不添加轮询或临时暂停规避。
- 最终监听布局的 fmt 与两项原生 watcher 回归均 exit 0；locked Clippy（workspace／all-targets／`-D warnings`）、workspace 349 passed／3 ignored／0 failed 和 release build 均 exit 0。最终 EXE SHA-256 为 `7bd1fd0912f8bb00a16680aafa1e3009e6ba1eea3b93ad43e5d11f605b2548bb`。首次最终 SDK `final-sdk/case-u1oy5Z` 完成 19 组监听检查后，SQLite 文件集合断言失败，整体 exit 1，尚不计通过。
- Ruling: 根 exclude 夹具使用 `/source.md`，嵌套仓库规则仍为 `source.md` — 同一真实 EXE 的 `ignore-pattern-probe-vHYQDf/report.json` 证实无斜杠规则会同时排除根及嵌套同名文件，而根锚定规则保留 `nested/source.md`；原最终 SQLite 预期与根夹具规则相矛盾 — 仅修正规则作用域，保留 19 组查询断言、嵌套独立断言和最终 SQLite 的非空预期，产品 Git 忽略语义不变，原失败与探针均保留。
- 最终完整 SDK `final-sdk-anchored/case-F4r5A3/report.json` 通过 19 组，进程重启、info／git／嵌套仓库目录重命名与重建、来源写入和 `.gitignore` 均保持查询／修订一致，暂停及 Git／缓存噪声不发布修订；关闭后 SQLite integrity_check 为 ok，文件集合精确为 `nested/source.md`。命令 exit 0；最终 EXE 与保留副本 `reverie-final-7bd1fd09.exe` 摘要相同。
- Final: fixed 独立审阅的 Important 嵌套仓库父目录重命名阻塞 — 同一原生回归 RED→GREEN，最终 workspace 349 passed／3 ignored，真实 release SDK 19 组通过；不把第一版或中间 GREEN 替代最终结果，不重复已经完成的构建阶段。原有 ts-rs 属性解析提示保留。
- Task 1: complete（未提交；维护者未授权 commit／push／publish）。本地结构监听切片完成，完整 Context、四平台原生、网络文件系统、事件溢出／并发、大规模噪声、语义质量及新内核的 Electron／实包仍待验，UNVERIFIED 45／51 继续开放。汇总与当前身份见 `final-evidence-receipt.json`。

### Task 2: 新内核桌面与解包候选续验

- [x] 沿用最终 `7bd1fd09` 内核与 `6503e6050b932035` UI，实际 Electron `electron-followthrough/case-mFCauM/report.json` 通过 7 组／3 HTTP；检查默认和紧凑窗口的两张设置截图，无 renderer error。
- [x] 核对磁盘余量后，在独立目录生成 Windows 解包候选，保留全部历史候选；核对 ASAR、信任清单、内核和已安全暂存资源的实际字节。
- [x] 用新候选执行包内 GUI 与三进程纯附件恢复；检查实际截图、Provider 请求与 SQLite，保留失败。
- [x] 读回所有收据与源码／输入摘要，更新主计划、UNVERIFIED、云端提示词与持续台账，完整 Goal 保持 active。

Ruling: 本步只对独立 Windows 解包候选做本机续验，复用已构建的最终 release 和未改变的编译后 UI；新内核信任摘要改变后重新生成构建身份，不重跑已完成的 Rust／UI 编译或长时间测评。保留现有安全资源暂存，未恢复 Defender 阻止的参考文件；完整资源、正式安装器和四平台仍未验。磁盘预检不满足则不打包、不自动清理。维护者未授权提交／推送／发布。

- 首次打包前置因 driver 未传已有 D 盘 `CARGO_TARGET_DIR` 而找不到默认 G 盘 release，保留 `package-followthrough-driver.log`；失败发生在暂存修改前。设置已有 target 后类型检查探针 exit 0，随后在新目录打包，不覆盖原失败或历史候选。
- 独立 Windows 解包打包 exit 0；新 build `6a4b0f98dee27e36`，ASAR SHA-256 `1f14c47ef524b33693a09eda0b463c681de86422144533d8345c9e90747dcfef`，release／stage／package 内核均为 `7bd1fd09`。109 个 ASAR payload 与 689 个已暂存资源字节一致；包内只略去已核实的空 `.gitkeep`。本次独立解包预检约需 0.90 GiB、当时约有 1.10 GiB，正式 Windows build 的 8 GiB 前置未修改或视为满足。
- `package-followthrough-final/gui/case-ZTq9Wv/report.json`：实际包内 GUI 4 组通过，原生 Unicode 输入／回复、停止后中性状态、部分回复／草稿保留与持久化受测；exit 0。实际检查 `packaged.png`，停止状态未显示失败标签。
- `package-followthrough-final/attachment-recovery/case-Kco4Ap/report.json`：3 组／3 个独立包进程通过，空 prompt 图片任务恢复一次，第三次不重放；最终只有 1 HTTP、1 user turn、1 原会话和 1 completed task，PNG 摘要一致；exit 0。实际检查 `recovered.png`。
- Task 2: complete（本机独立解包续验，未提交）。`desktop-package-readback.json` 在运行结束后确认 545 个源码摘要、1.txt／2.txt、109 payload、689 资源及三处内核身份未漂移，候选残留进程为 0；HEAD／main 不变、暂存为空、Python 无 diff。本批不重复已完成的 Cargo／UI 构建、349 测试或 19 组 SDK。`full_asset_set_verified=false`；完整资源、正式安装器、真实厂商／模型质量、四平台和主计划其余验收继续开放，完整 Goal active。原 `final-evidence-receipt.json` 保持历史原样。
