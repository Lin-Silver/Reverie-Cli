# Context linked worktree 忽略与监听续接计划

**Goal:** 保留非 Git 工作区的现有忽略行为，使 gitfile 指向的实际 Git 元数据及 linked worktree 公共 `info/exclude` 正确影响 Context 扫描和原生增量监听。完整 Rust 3.0 Goal 继续 active，本切片不代表完整产品验收完成。

**依据：** 主计划 §2.4、UNVERIFIED 18／45／51／73；延续 `context-ignore-watch-plan.md` 的普通及嵌套仓库验收，不覆盖其历史收据。

## 已验证现状

- 2026-11-30 用真实 Git bare repository 和 `git worktree add --orphan` 创建独立夹具，无 Git commit、无项目仓库修改。`git check-ignore -v source.md` 确认公共 `info/exclude` 的 `/source.md` 生效。
- 复现时 release SHA-256 `7bd1fd0912f8bb00a16680aafa1e3009e6ba1eea3b93ad43e5d11f605b2548bb` 的实际 SDK 查询仍返回 `source.md`。RED 保存在 `.runtime/rust-3.0/context-linked-worktree-20261130/red-case-qvcGtU`，不能当作通过。
- 锁定的 `ignore 0.4.25` 在 `require_git(false)` 时不读取 `.git` 类型，因此未解析 gitfile。直接改成 true 会破坏已有非 Git 工作区 `.gitignore` 合同及现有回归，不能作为修复。
- 复现时原生监听只发现工作区内的 `.git` 目录，并过滤所有工作区外事件。扫描修复不能替代监听修复的独立证据。

## 已确认方案与接口

维护者选择“自研”：不复制、补丁或升级 `ignore 0.4.25`。Reverie 自行解析 `.git` 文件与 `commondir`，相对路径以引用文件所在目录为基准；无 commondir 时使用实际 gitdir。只读必要元数据，不执行 Git config 或更改用户 Git 文件。

- `scan/git.rs` 负责元数据定位及 `info/exclude` 的作用域；通配符仍使用现有 GitignoreBuilder。禁用 walker 自带的 git_exclude，其他 `.gitignore`／`.ignore`／`.reverieignore` 与非 Git 工作区行为保留；补充的 exclude 是低优先级，显式纳入和被排除父目录的剪枝分别测试。嵌套仓库使用其自身元数据，不借公共目录扩大源码扫描根。
- `scan::watch_paths(root, cancelled)` 同时返回源码／元数据目录及精确元数据文件；core callback 使用每轮快照，不在文件事件回调里扫描磁盘。Windows／macOS 复用工作区递归句柄，并为实际引用的外部元数据注册去除后代重复的递归根，以保留 info／父目录重命名；其他平台继续必要目录的非递归监听。元数据根缺失时只监听最近存在的祖先以捕获重建。
- 精确放行 `.git` 引用、实际 gitdir/commondir、实际 common-dir/info/exclude 及这些文件的祖先生命周期事件。HEAD／index／objects 和无关外部文件不得触发索引；gitfile／commondir 切换后移除旧映射。扫描 API、ContextMonitor 产品协议、版本／revision 语义保持。

### Review Focus

- 绝对／相对 gitfile、绝对／相对 commondir 和没有 commondir 均绑定正确的工作区。
- 公共 exclude 的锚定、否定、父目录剪枝及三种更高优先级忽略文件；非 Git 行为不退化。
- 嵌套 gitfile 与普通仓库隔离，公共目录内源码永不进入结果。
- 仅编辑外部 exclude 即自动更新；info 重建、commondir／gitfile 切换后继续更新并过滤旧元数据和噪声。
- stop/drop 释放、暂停／重启追赶和现有 Windows 嵌套仓库重命名回归保持。

## 执行与验收

1. [x] 增加扫描器回归，先保存 RED：绝对 gitfile＋公共目录；相对 gitfile＋无 commondir；exclude 与 `.gitignore` 重新纳入的优先级。保留既有非 Git 工作区和普通／嵌套仓库回归。
2. [x] 增补优先级／嵌套边界扫描 RED，然后按上述自研接口实施最小扫描修复；扫描回归与 Context 套件通过。
3. [x] 只为实际读取的 Git 元数据注册必要原生监听，保持工作区外监听范围有限、噪声过滤、路径切换、取消和资源释放；保留 Windows 祖先重命名能力。先取得原生监听 RED，再实施和验证。
4. [x] fmt、locked Clippy、workspace 测试和真实 release 构建；随后同一 EXE 运行真实 Git 工作树的 SDK 索引／变更／暂停／重启及 SQLite 检查。保存命令、exit code、二进制和输入摘要，旧包仅作为历史。
5. [x] 更新主计划、UNVERIFIED 和持续台账；明确未执行的平台、网络文件系统、事件风暴、语义质量及正式打包限制，不关闭总 Goal。

## 执行边界

- 延续 Superpowers systematic-debugging、writing-plans 和 TDD：先复现，再测试，后最小实现；不放宽断言或原验收门槛。
- 在现有 main 续接，不暂存、提交、推送或发布；Python 冻结，保留全部 dirty/untracked、`1.txt`、`2.txt` 和成功／失败证据。
- 证据位于上述项目内目录，Cargo target 沿用 `D:\Reverie-Cli-build\3.0-u1\target`。2026-11-30 本次现场 G 可用 614,653,952 bytes；不生成大包，不新增长时间测评，不擅自清理或迁移。
- `.runtime` 当前仍存在；保留内容与精确清理授权见 `runtime-retention.md`，本批没有删除文件。

## 本轮结果

- 两项扫描器回归已实际运行：cargo test --locked --manifest-path ReverieCli-rs/Cargo.toml -p reverie-context scan::tests::gitfile -- --nocapture，exit 101，0 passed／2 failed；失败均为被 exclude 排除的 source.md 仍出现在扫描结果，不是编译或夹具初始化错误。日志及命令收据为证据根 red-scanner.log 与 red-scanner-receipt.json。
- 上述 RED 阶段只增加测试和计划／证据记录，未修改产品逻辑、依赖或现有 release；后续维护者已明确自研，现续接实现，不以历史 workspace／包内成绩认证新场景。

## 自研实现与最终本机验收（2026-11-30）

- `scan/git.rs` 在 Reverie 内解析 gitfile／commondir，仅借用现有 GitignoreBuilder 处理规则；没有 vendor、依赖补丁或版本升级。保留 `require_git(false)`，补充低优先级 exclude、三种更高优先级忽略规则、父目录剪枝和嵌套仓库边界；原 `watch_directories` 接口保留，新增 `watch_paths` 供 core 使用。
- `self-red-receipts.json` 保存四项扫描 RED 和外部元数据 watcher 超时 RED。首个实现的 `green-self-scanner.log`／`green-external-watch.log` 实际仍失败，原因是 `ignore::Walk` 不对深度 0 调用 filter_entry；改为预加载根 layer 后取得 Context 套件及三项 watcher GREEN。随后新增缺失 gitdir 的 Windows 父目录重命名回归，`red-missing-gitdir-rename.log` 实际为 os error 5；工作区根与外部根一起排序、去除递归重叠后四项 watcher 均通过。失败日志没有覆盖。
- 最终 `final-build-receipts.json` 五步均 exit 0：4 项 native watcher、fmt、locked workspace/all-targets Clippy、完整 workspace **369 passed／3 ignored／0 failed**、release build。原 ts-rs serde attribute 提示保留，不称无告警。
- 新 EXE SHA-256 **`abf530d910fe036f06d3a8dbc4e6a8386bf68705206057164600c248f8f6bba5`**。`final-sdk-retry/case-v85J41/report.json` 和独立 driver 收据通过 **15 组**：真实 Git orphan／separate worktree，绝对／相对元数据引用，无 commondir，外部 exclude、info 重建、路径切换、嵌套库重命名、旧路径／HEAD／index.lock／objects 噪声零自动索引周期，以及暂停、真正 SDK 重启、显式恢复追赶。两个 SDK 正常 exit 0、stderr 空；SQLite integrity ok，最终精确文件为 `kept.md`、`nested.moved/source.md`。
- 同一 EXE 的 `final-ordinary-sdk/case-cYc7qR/report.json` 与 driver exit 0，**19 组**普通／嵌套仓库原生监听回归继续通过；关闭后的 SQLite integrity ok，精确文件仅 `nested/source.md`。不复用旧包成功认证新源码。
- 首次 SDK `final-sdk/case-CvZbsP` 在八组检查后遇到隐藏 `.git` 的 Node CREATE_ALWAYS 写入 EPERM，原 driver exit 1 保留。无 SDK／watcher 的独立副本复现同一 EPERM，`r+` 写入及截断成功，历史原文件摘要未变，见 `gitfile-open-diagnosis/diagnosis.json`。只修 verifier 的文件打开方式和一处检查标题，没有修改产品或重建 Rust。
- 1162 项构建输入基线为 `self-build-inputs.json`；独立读回脚本为 `collect-final-readback.mjs`，结果写入 `final-readback.json`。构建后允许的唯一输入差异是上述 verifier 修正，产品源码、用户输入和依赖摘要须保持相同。作者自审覆盖根 layer、路径基准、优先级／嵌套作用域、回调快照、旧监听释放及 Windows 根去重；没有新开 reviewer。
- 本切片仅为 Windows 本地文件系统及基础 Context；其他平台、网络文件系统、事件溢出／完整并发、大规模噪声、完整语言／语义质量、正式安装器和新 Electron 实包继续待验。完整 3.0 Goal active；不清理、暂存、提交、推送或发布。
