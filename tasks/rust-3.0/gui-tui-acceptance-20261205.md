# GUI/TUI 开发候选验收记录 — 2026-12-05

<a id="markdown-command-run-acceptance"></a>

## 2026-12-12 新增必需验收：Markdown 命令块运行

合同见[Markdown 命令块运行](gui-tui-completion-design-20261205.md#markdown-command-run)。以下为新增 MD-RUN 行，**全部 PENDING / 未验收**；本次没有 UI 实现、构建或运行结果。用户已确认 Shell 及 Python/JavaScript 等脚本范围，优先复用同项目空闲终端，否则新建。原 75 行编号、历史通过、失败和局部附项保留原义；完整 GUI 完成还必须满足本增补。

| ID | 必需检查 | 当前状态 |
| --- | --- | --- |
| MD-RUN-01 | Shell 与 Python/JavaScript 等支持的脚本块显示逐块 Copy 与三角形 Run，普通/未标记块只复制，流式未完成块不运行 | PENDING |
| MD-RUN-02 | 一次点击打开侧边“运行与终端 → 用户终端”、选中正确终端并立即执行，输出可见 | PENDING |
| MD-RUN-03 | 初始 cwd 独立读回为回复所属项目根目录，覆盖中文/空格路径及已有终端曾切目录 | PENDING |
| MD-RUN-04 | 复制与执行保留引号、反斜杠、中文及多行语义，只执行所选块，不混入围栏、说明或其它块 | PENDING |
| MD-RUN-05 | bash/sh、PowerShell、cmd、Python、JavaScript 分别用实际对应环境执行整块内容；环境缺失明确失败 | PENDING |
| MD-RUN-06 | 优先复用同项目可访问且兼容的空闲终端，否则新建；忙碌/并发/未提交输入不被打断，输出保留，数量上限正确失败 | PENDING |
| MD-RUN-07 | 点击期间切项目/会话与迟到回调不串归属，一次激活只提交一次，未知提交结果不自动重试 | PENDING |
| MD-RUN-08 | 正常输出、失败退出码、目录失效和创建/提交错误可见，现有手动输入/停止/关闭仍可操作 | PENDING |
| MD-RUN-09 | 渲染、流式更新、复制、折叠、历史加载与冷启动均零自动命令执行 | PENDING |
| MD-RUN-10 | 两变体/明暗主题/三字号/窄窗下按钮命中、提示、键盘和焦点可用，并取得同候选最终实包与平台证据 | PENDING |

组件测试只能证明对应渲染/事件合同。MD-RUN-02–09 须至少有真实 Electron→用户 PTY→命令输出/磁盘效果→独立读回，记录项目、会话、终端、实际 Shell、候选身份与自然退出；原生平台差异按完整 3.0.0 平台门分别核对，不能用 mock 或其它候选替代。

## 续接检查点（UTC 2026-12-06T06:36:35.739Z）

- UI build `984bd73f63a169d7`：真实退出收据 `continuation-02/full-ui-suite-headers-02.json` 为 899 passed / 1 skipped、89 passed / 1 skipped files，exit0/source_unchanged=true；typecheck/build、对应 c03 实际 EXE 类型生成/检查均 exit0。build 仅 dist/dist-electron 改动的身份审计另见 `headers-build-input-audit.json`。原 interface-slice 881/1 仍缺退出收据；未重写旧结论。
- continuation03 EXE SHA `1ff38a5fd6d15426027f21c4f72512d282ae2c120f2558b036ceae7b75ebf6de`；workspace-manifest SHA `ea6521c36c2d1082cea11fb698ad95e0e1aece840479a8f68dca159910ca6cf7`，1462 实际 records 逐 size/SHA匹配。原 TUI 插件5/普通19/LSP可信8检查 exit0，terminal refresh-v2 两叶 after SHA 已实际核对接收。不是最终联合闭包或新实包。
- Standard/OpenCode/Codex GUI 请求头编辑已实现（keep/完整替换/显式清空、不回填秘密），9项定向 GREEN；c03 native DTO/落盘预检通过。真实 Electron 驱动已准备但未运行：c03 合法省略 mode 的 initialize 是真实 RED，且桌面互斥窗口仍未确认释放。Custom 精确合同仅在内核 next staging，未冻结；Standard/Custom 认证头 rawHeaders 重复的 Provider wire RED 已交内核，落盘不等于覆盖成功。
- TUI headers 新增 masked form/独立默认Cancel确认，当前仅 c03 私有投影编译验证中；fmt exit0。新发现误贴 inline headers 的渲染私密判断尚缺，回归用例已写，实施/RED/GREEN待完成，不能宣称可用。
- 私有旧 c02+terminal2叶完整 workspace test 为 exit101：core 784 passed/1 failed/6 ignored，AiO authority 用例失败，余下targets未全认证；详见 `rust-workspace-tests-failure-04.json`。内核另报 c03完整批次的 Context Git-history用例 RED；后者仍由其冻结日志认证，本专项没有重跑或写成全绿。
- 最新路由：内核3 `01a249d7-7ab4-7c43-869a-7f5b35d137ff`、Provider2 `01a249d7-017a-7893-ab6c-949d33b2f9e5`、Contect Engine3 `01a249f6-c483-7d80-8c8f-8f7d77f96301`。sampling/elicitation、startup-once、Custom headers、Memory管理SDK/媒体Host均等正式冻结消费，不按staging猜成功。
- 最终同候选GUI/TUI/SDK/恢复/独立读回、真实DPI/IME/picker/宿主/平台、新实包与隔离安装卸载仍OPEN。GUI/TUI验收未完成；不关闭Rust3.0总目标。


## 最新续接增量（UTC 2026-12-06T05:42Z）

以下增量不回写认证旧包，也不替代后文仍开放的系统/平台/联合验收。收据根为 `.runtime/gui-tui-polish-20261205T115046Z/continuation-02/`。

- 新 UI `b413208f0a371917`：`full-ui-suite-01.json/.log` 为 **891 passed / 1 skipped，88 passed / 1 skipped files，exit0，source_unchanged=true**；定向 51 项、typecheck、生产 build 和实际 c02 类型生成/检查均 exit0。历史 interface-slice 的 881/1 只有完整汇总、没有可恢复退出收据，继续单列为退出未证实，没有将其改写为成功。
- GUI 插件更新：`plugin-electron-03/report.json` 在真实 c02 EXE `e8fd1ddc459a277f41577c5b4fc76a14315f6cc09cf6d04bc8a6d470905c3040` 上 6 项通过，含真实 Git/Host/IPC 进度、Stop 等原 Promise settle、重试、unchanged、坏候选保留及独立冷重启。已查看 activated/cancelled/failed-retained 截图；最小窗口结果区域的可见截图仍需补拍，既有 DOM 横向 fit 不能替代该图。
- TUI 原 RED：同步 refresh 阻塞输入，真实 held Git 请求期间 `/plugins stop` 在原 15s 门槛内不可处理。仅 `terminal/plugins.rs`、`terminal/mod.rs` 改用现有 operation job、绑定 operation/project 并保留完整终态 checks 于 scrollback。`tui-refresh-delivery-v2/manifest.json` SHA `047949d3c4d8c992ae21c16ade3f286a22785a8db8dc416fb0df260e016dafe4` 已发内核3；发送不等于接收。
- TUI GREEN：`plugin-tui-green-03/report.json` 为 5 项真实 ConPTY/Git/Host 检查，Stop 不改 activation 原字节；重试激活/previous、unchanged、坏更新保留、独立 SDK 冷启动与 TUI/SDK 自然 exit0。独立候选 `candidate-tui-refresh-01/reverie.exe` SHA `10c2f12b6ce46e3f79f8778453f462d0850087a3a2a334305f4d4ac16b0f2cb7`；1048 输入冻结，包含逐字节匹配的 911 c02 production 输入及另行捕获的实际 metadata/test/support，只有上述两叶 overlay。不是新的最终联合包。
- 此候选 fmt、完整严格 release workspace/all-target Clippy、locked/offline release workspace build 均 exit0且输入未变；`--protocol-types` 与现有生成声明一致。`rust-tests-04` 正在运行，未提前记为通过。Clippy 宏输出含 ts-rs 对 `deny_unknown_fields` 的解析 warning，未隐藏或放宽 `-D warnings`。
- 验证驱动原失败保留：首次隔离 Git 受继承 proxy 影响；Electron 首次失败收据未反映到退出码、第二次命中隐藏侧栏；已修正驱动并通过。TUI 坏更新字节断言曾错误跨过一次正常 unchanged 检查：诊断快照证明仅 revision 8→9、坏更新前后字节完全相同。现修正取样点并额外断言 unchanged 保留所有 plugins/projects，不放宽门槛。
- 原生输入仍阻塞：PID51088 / HWND12126124 / 唯一标记的 Reverie 进程、AX 与用户目视确认匹配，但重新截图仍显示 Codex。`native-system/native-input-blocker-03.json` 保留矛盾，未向该表面注入输入；专用窗口通过 quit marker 自然 exit0。根因未定，不归因产品；真实 125/150/200% DPI、中文 IME、最终原生文件框及 Linux/macOS 仍未验证。

| 范围 | 已实现 | 已接线 | 已本地验证 | 已联合验证 | 已实包验证 |
|---|---|---|---|---|---|
| 插件 refresh/Stop GUI | 是 | 实际 IPC/Host | 51 定向及 6 实际检查覆盖 | c02 开发联合切片；非最终候选 | 否，package07 不含增量 |
| 插件 refresh/Stop TUI | 是，两叶 | 实际 operation job | 5 实际检查，独立 release | 等内核3接收及同候选回归 | 否 |
| LSP/可信 option IDs/坏候选保护 | interface-slice 已实现 | 原切片已接 | 保留原切片有效证据 | 待新联合候选复验 | 否 |
| MCP sampling/elicitation、Memory 管理、媒体新合同等 | 各项分开保留原状态 | 等实际冻结 envelope，禁止假 schema | 不以 fixture 核销产品 | 未关闭 | 否 |

GUI/TUI 全部必需验收 **仍未满足**。当前独立 GREEN 不关闭 Rust 3.0.0 总发布；最新实包仍是后文 package07。

状态：本轮布局、交互和终端修复已实现并形成 Windows 开发包；**GUI/TUI 整体未达到 100%，不是可发布的正式 3.0.0**。联合后端合同和真实系统输入门槛继续开放，未用单测、美化或隔离候选替代。

2026-12-05 续作：新增 LSP 管理、可信选项及损坏插件候选切片，UI `b37d43680605d8c2`，私有 CLI `ce977b4b80f138cd53137e5f4daf2db5bf5e2f2cefe294235f10afe1ab0f619e`。新切片尚未打包进下面的 package07。精确结果与复验入口见文末“接口切片 01”；下文 package07 的身份及已通过记录继续只适用于原包。

## 候选身份与范围

- UI build：`90c95d00719a8fa4`；Rust：`951cdc1a67f19499e0958b00cfce13baa1d7698e82e2e49ffe0a91464e2d0bc0`。
- 878 项私有 Rust 输入 manifest：`c69ddbc24df86c0311e6a10c1d588bce3a30006e483320845d3bb148c4ab455f`。基线 HEAD `d3bfcd1983572b29fc43f2b49ae35c310bd760da`，保留 dirty 工作区，不提交、不推送、不发布。
- 最终包目录：`.runtime/gui-tui-polish-20261205T115046Z/package-07/`，版本 `3.0.0-dev`。安装包/便携包的 Windows 数字版本均为 `3.0.0.0`，显示版本保留 `3.0.0-dev`；未执行系统安装/卸载，未签名。
- package07 相对 package06 增加固定 node-pty 1.1.0 的输出关闭清理补丁。原始依赖文件已备份；构建脚本自动、幂等应用，未知版本/构造形状报错。无新依赖、无 native 二进制修改、没有强制退出冒充清理。
- 114 个 `dist/`、`dist-electron/` 文件逐一核对：113 个字节相同，唯一差异是 `reverie-build.json` 的 builtAt；其余身份字段相同。因此复用相同代码的既有 UI/核心测试与截图证据；新依赖补丁和新包另有真实运行证据。不能只凭 UI build ID 区分 package06/07，须核对包及依赖摘要。
- 该候选包含定向 Context CLI 最终输出预算 helper，**不包含其他专项尚未冻结的新 Host/SDK/MemoryOS/LSP 等完整联合闭包**。

## 已实现

1. 保留 classic/liquid-glass、深浅主题和保存偏好，统一尺寸、字体层级和间距。两基准视口中顶栏从约 58 收紧至 42 px，导航行从约 36 收紧至 29.5 px；侧栏会话恢复可见与操作空间。
2. 修复隐藏/inert/不可用控件参与焦点、菜单方向键、IME 组合事件误关闭/发送、菜单重命名取消后焦点丢失等问题。
3. 修复虚拟会话列表的行高/视口适配、活动项可见和字号滚动锚点；禁用与虚拟偏移竞争的原生 scroll anchoring，保留主动浏览位置。
4. 模型目录刷新按来源隔离 busy，手动目录仅本地读；陈旧响应和 inventory mutation 不覆盖较新选择。同名 profile 的真实 Electron 用例已通过。
5. 媒体目录失败显示可重试的真实错误，消除 callback 变动引起的请求/提示循环。Computer Use v2 使用同次验证的 Base64 快照，核对长度、SHA、PNG、上限与 owner/run，不重读 path；真实 SDK producer 联调仍待共同候选。
6. TUI 修复 CJK/宽字符光标、多行与超长粘贴尾部、小窗口和极小窗口布局、选中项与秘密输入。ConPTY 使用随包 DLL，保留合法 `0~`、中文/Emoji 和跨 write 的粘贴标记。
7. 终端输出关闭后释放输入管道和 conout worker；保持先排空后终止，避免关闭 Shell 后宿主仍被 MessagePort 保持。固定依赖的补丁测试 3 项通过，真实 native 资源断言核对到基线。
8. 按用户决定撤除 Connector 账号/OAuth/API Key 首发产品入口，导航保留普通 MCP。未删除/迁移凭据及用户数据；sampling/elicitation 仍为首发必需。

## 验证结果

证据根：`.runtime/gui-tui-polish-20261205T115046Z/`。下列构建/UI/TUI 收据与冻结代码对应；重建 package07 后的复用依据为 `package-07/compiled-ui-reuse-verified.json`。

| 检查 | 实际结果 | 主要证据 |
|---|---|---|
| UI 全套 | 873 passed / 1 skipped；86 passed / 1 skipped files | `full-suite-07.log` |
| i18n / TypeScript / 生成类型 | typecheck、core-types exit 0 | `typecheck-09.log`、`ui-core-types-03.log` |
| 生产构建 | exit 0；加入依赖清理后的 build11 也 exit 0 | `ui-build-10.log`、`ui-build-11.log` |
| Rust fmt / release Clippy / workspace test / build | 均 exit 0；私有输入与 EXE 已冻结 | `rust-fmt-release-entry.log`、`rust-release-entry-checks.json` |
| 主题/字号/页面矩阵 | 71 张图、118 检查、0 失败 | `qa-final-matrix-03/` |
| 最小窗口/滚动/活动项/重命名焦点 | 11 张图、19 检查、0 失败 | `qa-boundary-final-03/` |
| 基本 Electron / 独立询问 | 11 / 7 检查通过，实际 Provider/文件/会话读回 | `electron-native-final-02/case-mXqPlH/report.json`、`question-native-final-01/` |
| 普通 MCP GUI / TUI | 4 / 5 检查通过，账号入口缺席且基础管理保留 | `mcp-electron-final-04/`、`mcp-release-tui-green-02/` |
| 原生 TUI / CLI 输出预算 | 19 / 8 检查通过 | `tui-native-final-02/`、`context-cli-budget-final/` |
| 依赖清理补丁 | 3 项通过；关闭后 MessagePort 归零，PipeWrap 回到基线 | `node-pty-patch-tests-01.log`、`source-patched-conpty-diagnostic-02/` |
| package07 不可变内核绑定 | 通过，实际 asar 内 manifest 绑定 951cdc… / 90c95d… | `package-07/kernel-manifest-green.json` |
| package07 解包 GUI | 4 项通过：Unicode、Provider、停止界面和持久化 | `packaged-gui-final-02/case-ffLx3U/report.json` |
| package07 便携 wrapper | 4 项通过；wrapper/展开桌面/asar/依赖/内核身份一致 | `portable-gui-final-03/case-jE1FjN/report.json` |
| package07 ConPTY | 最终整组 7 passed / 0 failed / 0 skipped，exit 0；DLL/OpenConsole 均来自实际包目录，关闭后 MessagePort 0、PipeWrap 2 回到基线，进程自然退出 | `packaged-conpty-final-06.log`、`packaged-conpty-final-06/closed-resources.json`、`shell-lifecycle/packaged-native-paths.json` |

已有矩阵和便携实包截图已检查：正文、表格、长名、CJK/Emoji、Composer 和侧栏可读，没有观察到重叠。六条基线消息逐字节保留。截图/合成 composition 不能代替物理 IME。

## 实际产物

| 产物 | 字节 | SHA-256 |
|---|---:|---|
| `package-07/output/Reverie-Setup-3.0.0-dev-x64.exe` | 140789741 | `dfaa8258116e5fb36d6e012082a7af7ee594b31f3ce11a9b61fe83d00fcdc1a9` |
| `package-07/portable/Reverie-Portable-x64.exe` | 199677180 | `cde66137f43e36aeba21d08df21374bf055b345145b2c070a78679af3c2eec6f` |
| 包内 Rust EXE | 53624832 | `951cdc1a67f19499e0958b00cfce13baa1d7698e82e2e49ffe0a91464e2d0bc0` |
| 补丁后的 `windowsPtyAgent.js` | 见依赖 manifest | `692c5d78071a0ffcca537e398bf7e6ed1d975270140eff6a533f413cfbe11f25` |

完整文件、大小、版本与依赖来源分别见 `package-07/artifacts.json`、`version-info.json`、`desktop-dependency-manifest.json`。便携 cache ID `a258f601a9d517de` 不是 UI build ID。

## 尚未关闭的必需项

- **联合协议/实际 EXE**：MemoryOS 管理、检索与反馈，LSP 信任/启用，敏感询问 option ID，MCP sampling/elicitation，插件更新 operation/Stop，真实 Computer Use receipt，以及 Provider/恢复/模式等共同闭包。已收到精确增量并记录，UI/TUI/生成类型仍待相同冻结 EXE 后接线；没有造 stub 或把动作名加入列表充当实现。
- **新到的隔离切片**：RATS 三个交付摘要、9 个冻结源码副本和 37/37 原生收据已读回；其测试 EXE 不认证产品。LSP lsp01 身份与 19 请求的 SDK 报告已读回（5 组检查、passed=true），不是共同候选；内核仍在补 linked-worktree/可取消锁 delta 和敏感选择 ID，明确暂缓 UI 类型生成。本批没有借这些隔离结果关闭 GUI/TUI。
- **原生系统输入**：125/150/200% 真实 DPI、中文 IME Enter/Escape、最终原生文件选择器。两条原生入口均出现控件树为 Reverie、截图却为 Codex 的目标不一致；未向错误窗口输入，未改 OS 设置。证据 `qa-system-01/native-input-blocker.json` 和 `native-input-blocker-02.json`。
- **最终联合产品矩阵**：安装/卸载、全部业务、性能和其他声明平台/终端宿主仍须各自实际证据；当前 Windows 隔离开发包不能外推。

Connector 账号集成为用户明确的 `deferred_by_user`，不计作本轮待实现入口；普通 MCP、采样和 elicitation 不因此豁免。详细字段与 owner/取消/CAS 约束见本批 `pending-contracts.md`。

## 失败与证据保留

保留密度/焦点/虚拟滚动、旧模型选择、旧终端传输、旧包 trust manifest、便携数字版本、错误实包夹具路径、ConPTY worker 清理的 RED。package07 首次完整终端运行有一个 reader 启动超时，失败项按原 10 秒阈值复验通过；没有放宽阈值、跳过断言或删除失败记录。资产比对的首轮空集合及路径处理失败也保留，最终比对强制包含入口与终端模块，并逐项记录 114 个文件和唯一时间元数据差异。

## 接口切片 01 — 2026-12-05

证据目录 `.runtime/gui-tui-polish-20261205T115046Z/interface-slice-01/`。

- 从冻结 question01 EXE `a660ffbe430837491feb45cdc9c77e081bb1800ea46d2452f40233ec67991a19` 实际生成 UI 声明。仅新增原生 `UserQuestion.option_ids?` 和 `LspControlRequest`，没有手写替代生成声明。LSP 返回为 `lsp.status` 顶层 `project_root/servers/runtime`。
- GUI 与 TUI 的选项 ID 仅由明确选择产生，与原标签一起传递；同名自定义文字、取消及恢复的默认选择不授权。TUI 敏感问题初始为空自定义输入，空 Enter 保留问题并提示选择。原始 `reason` 在 GUI 敏感确认详情中默认展开，TUI 完整保留到滚动记录，便于核对精确提案。
- Context 页面新增语言服务管理；信任与启用分开，显示脱敏命令/参数、工作目录、环境变量名、配置/程序/参数文件摘要与原生运行状态。使用精确 identity/revision CAS，展示失效、缺失与错误。插件 LSP 仅显示固定 lease 归属。TUI 对应 `/context lsp help`。
- `invalid_descriptor` 或 `approval.available=false` 保留候选 SHA 与后端错误并阻止激活/审阅确认。终端同步拒绝审批此类候选；新后端联合 TUI 仍待同一 EXE 复验。

| 验证 | 实际结果 | 证据 |
|---|---|---|
| UI 定向组件/协议 | 61 passed；包含实际缺口的先失败记录 | `focused-02.log`、`questions-plugins-red.log`、`question-detail-red.log` |
| App owner/选项接线 | 246 passed，较早子集；最终全套另列 | `integration-01.log` |
| UI 类型/构建 | exit0，UI `b37d43680605d8c2` | `typecheck-03.log`、`ui-build-02.log` |
| LSP/可信确认真实 Electron | 11 项通过；1080×700、大字体、经典/Liquid Glass 与明暗主题、精确 SQLite/冷重启 | `electron-final-07/report.json` |
| release 终端测试 | 18 passed / 0 failed / 0 ignored | 本批根 `native-cli-test-02.log` |
| CLI 严格 Clippy / build | CLI `--no-deps -D warnings` 与 release build exit0；完整依赖检查保留冻结 core 的 7 条 lint 失败 | 本批根 `native-cli-clippy-01.log`、`native-cli-clippy-02.log`、`native-cli-build-01.log` |
| 新 CLI/ConPTY | 8 项通过，正常退出 code0；信任、启用、失效、撤销、空 Enter、custom/selected/cancel/Stop、SQLite 与重启 | `tui-final-01/report.json` |
| CLI 最终输出预算 | 8 项通过，0/tiny/默认预算再次实测 | `cli-budget-final/report.json` |
| 损坏候选真实 GUI | 2 项通过；native-v17 `1a5b2a3e…85c06` 的真实损坏描述/回退/GUI/冷重启，无新审批，文件/注册摘要不变 | `invalid-plugin-final-01/report.json` |

新 CLI 冻结身份见 `candidate/identity.json`：853 项 question01 输入与 CLI 覆盖、5 项明确补充的 Cargo 元数据；构建前后字节核对通过。该清单不宣称含 sysroot/linker 全追踪。生成声明同时与新 CLI 输出逐字节一致。给内核的八路径增量位于 `cli-delivery-v1/manifest.json`，SHA `da51b76e66bac8fb483a81da641a9b5bebdc7f46f01edb3ed8e158333ef97906`；既有文件 patch 已对 before 副本 `git apply --check` 通过，只新增 `terminal/lsp.rs` 与 `terminal/question.rs`，不覆盖其他专项后端。

本切片没有核销整包依赖 lint、Atlas/MemoryOS 全业务、MCP sampling/elicitation、更新检查、真实截图 producer、新 Provider/媒体、历史索引/ZIP Skills、联合实包或真实 DPI/IME。已验证的几何和 Electron 输入仍不能替代原生系统输入。CLI budget 已交当前内核“内核、SDK、工具、会话2”，原 lsp01 零预算 RED 保留，仍要求最终 union 重新运行原驱动。


## GUI2 checkpoint 2026-12-06T07:45:42.884Z

Formal continuation04 intake: EXE 652649ad63cfa0939175ded5c2b740a492cd478e45cbd9a36fa3e9f65576ac26; full workspace manifest 4675f955612bcc8f601ab79dd88371f1ba958ec34870e5e60ac2671d9db752ef, all 1510 size/SHA inputs independently matched. 922 compiler inputs are not the full test closure. Actual omitted-mode initialize returned state with 0 model HTTP and natural exit0 (c04-intake/initialize-3V0SRX/report.json). Official generate/check core types exit0; generated declaration remains 2d0d6ea68a33d57c6632ef7ac4019ec8f469f42d5b0d7c6229047c89ad973bbe.

TUI headers v2 exact three leaves were accepted into c04. Prior private c03+headers EXE a0e45c89... has real ConPTY 7 headers /19 general /5 plugin checks and natural runner exits; those remain historical per candidate. Custom Provider editing now uses native existing-provider object replace / omission keep / explicit {} clear and preserves backend errors; create retains its actual existing DTO. Custom 4 new focused cases, shared editor5, typecheck/build exit0. UI7aa63c391cd3ce25 build changes were audited as compiled outputs only.

Startup-once: original c04 TUI driver startup-tui-red-01 exited1 with a real missing automatic Git request; no failure was hidden. The minimal two terminal leaves now call the frozen Host API, retain its JoinHandle through Stop/settlement, display actual automatic progress/result, and await cleanup. Private c04 gt4 projection fmt exit0; release CLI tests are running, no GREEN yet. GUI ready-only events could precede renderer load/root resolution: a narrowly scoped plugin-startup presentation cache + project/operation-bound consumer now has16/16 focused GREEN. No approval/question/action is replayed. Official typecheck/build exit0; latest UI fc485a62be137542. Full UI run full-ui-suite-startup-custom-01 PID59024 is in progress; old899/1 is not this source's regression result.

Desktop reservation: Modes3 owns 07:35–07:55 UTC per desktop-reservation-modes3-03.json; no GUI headed/native work until explicit release. No same-final-candidate GUI/TUI/package/system acceptance is closed. True OS DPI/IME/picker/terminal hosts, non-Windows union runners, final package/install, Memory management/media-directory envelopes and additional module UI/theme consumption remain open. Media native/live errors are separate from headers. No GUI/TUI or overall Rust3.0 completion claim.


## GUI2 checkpoint 2026-12-06T08:18:34.244Z

TUI startup consumer: private c04+two-leaf EXE 11f7dff5ec4163984ef44fdec649b72e71db430506f9e2421d88a84435c75c9b passed fmt, strict release workspace/all-target Clippy, actual CLI23 with zero filtered, workspace build, and real ConPTY startup5. Two TUI processes exited naturally. Exact delivery tui-startup-delivery-v1/manifest.json SHA44527808b4438f9f328c676331874e35c476553d1142731457f4c269e9d1a796 is accepted for next kernel union; c05 excludes it. Main terminal/mod.rs and plugins.rs independently still match delivered after bytes. Root is now validating main Rust; do not write authored main Rust/lock/resources during run-main05.cjs.

Actual c04 Electron found Codex source config_fields absent and ProviderSettings .length crash. Minimal consumer fix uses the actual native source fixture, optional fields, and a header-only native save panel without inventing generic connection fields. Latest UI b1a7c3f828189b68: focused9, official typecheck/build and full UI910 passed/1 skipped (90 files passed/1 skipped), exit0/source_unchanged=true at 08:13:32Z. Receipt full-ui-suite-codex-source-01.json. Earlier fc485a62be137542 UI909/1 remains historical. Unit fixture URL authoring failures are explicitly classified, not product RED.

Header Electron01–05 failures remain. Real native OpenCode/Codex protected rejection, replacement and Codex clear reached three completed checks in 05 after the product fix. Its later Standard rename assertion used a mutable value locator; fixed to the existing stable display-name label, not rerun yet. Prior responsive sidebar, asynchronous catalogue and sticky expected-error toast driver preconditions were corrected while retaining hit tests, assertions and deadlines. Header06 is pending a fresh desktop window. Startup GUI driver now has actual early-start and early-complete native-event replay scenarios, but has not run.

Kernel c04 complete workspace receipt independently read:1013 passed/0 failed/6 ignored,25 targets, authored source unchanged; raw LSP runtime drift retained and separate. Not UI/package acceptance. Desktop package01 all81 runtime bytes independently audited, identity f088d0976fb68fd923c7dfafda3d50a4d021f363cc63c5ee6e643cf6b66b15ae, native pin d274667031322e50b9c2b1ab81c2ca46835d52cc932769a5c34bd4d481fd94c3. Original desktop RED was missing native bundle, not mainline permission: original evidence and correction remain separate. Modes3 owns08:15–08:35 UTC under desktop-reservation-modes3-04.json; no GUI headed/native input until explicit release.

c05 source1542 size/SHA matched; EXE adda98a9753dc0ab78319425d18b1f43be929de0be7fc7b7f5a39ebb56571f0a. Runtime80 audit and GUI/TUI on c05 remain pending. MCP callback actual c04 producer/typed-question flow inspected; new GUI fixture not implemented. Module fixed86-source graph and contract/session freezes inspected only; no third-party code executed, graphics/theme/sound bindings still unavailable. Memory/media SDK final envelopes, Computer Use producer→IPC image, real OS DPI/IME/picker/terminal/platforms, final union/package/install and 7200s gates remain open. GUI/TUI acceptance=false; no percent or release claim.


## GUI2 checkpoint 2026-12-06T08:46:43.591Z

Header c04 actual Electron11/cold storage+SDK HTTP GREEN in headers-electron-c04-07/case-riks6I/report.json; UI b1a7c3f828189b68. Native startup GUI3 GREEN in startup-gui-c04-01/report.json: actual early started/final before renderer, Stop waits original cancellation, exact activation preservation, cold result and explicit unchanged. Both runners exit0/source unchanged. Header06's unsupported getModels driver action is classified/preserved; product DTO crash RED remains separate from fixed driver observations.

MCP callback real GUI matrix mcp-callback-electron-c04-05 passed17 (fourteen flows plus owner/cold checks); extra03 passed8 (two configured native timeouts, output-stage Stop, cancellation buttons and cold checks). All original Rust/loopback producer wire retained, wrong owner rejected, exact sampled/form contents and no side effects before explicit ID approval. New visual01 re-captured only two success flows after actual approval-rise opacity1 and schema expansion, passed5. Earlier animation frames remain, not settled visual acceptance. Initial session/SQLite prototype/aborted SSE/restored draft and missing Electron content-focus driver errors all retained/classified; product sources unchanged. Real ConPTY callback matrix is next, not already certified.

Modes desktop window04 released at08:25:33Z: focus denied/not_delivered before target capture/input, raw events SHA9599962f72eae514b8c796520a91972603788bff6902e7c3893bbbe993754112 independently matched. Original report reserialization lost raw bytes; integrity note preserved. No permission to operate ToDesk or bypass focus, no new native slot. GUI-owned Electron phases now all exited0. c05 runtime80 size/SHA verified in c05-intake/runtime-audit.json; not c05 GUI or package acceptance. Root main Rust total verification stays frozen; no authored Rust/lock/resources touched.

Provider3 route01a24a71-64fe-7083-9fff-58457744d1ad replaces Provider2 in collaboration.json. Module GUI proposal MAPPING.md and original86 bytes/SHA/Git blobs are recorded; native AST319 records include9 truncated arguments and are not a complete prop API. Callback observed tuples are Button.onPress[], Input.onInput[string], Input.onSubmit[string]. Select schema and Shader TS DSL/audio binding remain explicit gaps. Unsupported guard remains; no third-party code/dependency installed. c06 Memory/media envelope/startup union, real OS target/DPI/IME/picker/Terminal hosts, non-Windows union, new package/install and AiO7200s remain OPEN. overall_acceptance=false.


## GUI2 checkpoint 2026-12-06T09:15:08.882Z

Actual ConPTY MCP callback matrix is complete for c04: mcp-callback-tui-c04-01 report3 and c04-02 report15, four owned terminals naturally exit0, source-bound receipts. GUI callback17+extra8+settled visual5 remain their prior UI b1a7c3f828189b68 evidence, not automatically re-certified for later builds.

MCP Apps original actual GUI RED01 is preserved: Rust persisted successful JSON data.view, while the transcript grouper recognized only legacy text, losing the iframe at live-to-history. Minimal session-utils parsing reuses existing view validator and same-session check; actual native fixture plus failure/malformed/cross-session/non-MCP negatives. Focused58/0 and typecheck0; build0 with authored inputs unchanged, UI1f6ea0fbb7736430. New Apps c04-05 actual4 GREEN and c04-06 actual4 GREEN add settled cold iframe evidence; both two-process natural exits0, actual resource bytes, standard initialization/hydration, scripts-only opaque sandbox, trusted Chromium pointer, deny0RPC, once42, app-only model invisibility, model count2, independent owner-bound raw receipt SHA and exact cold transcript/receipt persistence without replay. This is an actual c04 product slice, not final union/package.

Driver RED02/03 pointer observations show main WebContents sendInputEvent never reached the child frame despite valid coordinates; CDP pointer dispatch records trusted events and real callback. RED04 incorrectly expected raw output in public summary-only toolCalls; full42/owner/delivery assertion now independently reads native calls/1 receipts without exposing private paths or outputs in public DTO. Earlier blank cold screenshot05 was transient lazy view plus an extra observer getView registration;06 uses the actual automatic resolution and scrolls/awaits painted initialized frame before final capture. Original failures and screenshots remain.

Module mapping02 supersedes v1 callback observation with primary source-bound full event signatures, Select/Raster/SVG facts. Session state/transcript atoms and persistent store are separate; no atom disk layout or unsupported guard removed. Commercial Terms SDK evidence stays runtime-only and is not copied to product/CI.

Root now formally delivered c06 media API (deliveries/continuation06-media-sdk-01, manifest f5c0a6bf4a57901cfb763a647d0d29b7e21c3631b981802d4a4c9592cd225c91). Next active slice is exact c06-package02 intake/types and actual media configuration/directory/migration consumers. Original c06 runtime667 contains stale shared-target expanded Skills; source-correct package02 has same EXE7c9d4f5966c80d40b441172207e8113bee1d20e3085396ec1d7f3e07c5f9f6ae with80 runtime records. Do not activate the original667 bundle or inherit c04 tests. Main/w Rust remain frozen; Memory has no public management envelope, Recovery is separate staging. Final UI full regression after current product changes remains pending, as do real OS DPI/IME/picker/Windows Terminal, producer Computer Use/background control, native non-Windows union, latest final package/install and AiO7200s. overall_acceptance=false.


## GUI2 checkpoint 2026-12-06T10:05:16.318Z

Formal c06 package02/EXE7c9d4f5966c80d40b441172207e8113bee1d20e3085396ec1d7f3e07c5f9f6ae is the source-consistent 81-product/80-runtime package, identity5ddc04a258f6f3f2f89d8fd3923b7f8a5eea14500848dc23845688eaf0f61f88; original runtime667 remains preserved and ineligible. Official type generate/check exit0 from exact staged release EXE; declaration bytes unchanged. Root c06 complete tests1029/0/6 are their own receipt, not UI/package certification. Root main06 Rust/lock/resources/w remain frozen; no writes there.

Media GUI consumes actual c06 eight actions/settings.media: independent image/video connections, OpenAI/Agnes formats, six patch fields, digest CAS, secret keep/replace/explicit clear, environment-name-only save, cached models/explicit GET/select, actual error/draft preservation, reload, keyboard tabs, and complete migration diagnostics. New scoped portal fixes whole-window modal coverage. Actual required=false explicit compatibility retry calls migrateMediaConfig with confirmed+digest, keeps unresolved diagnostics and makes no duplicate write/backup/HTTP. Original component/type/observer/modal failures remain. media-explicit-retry-green01:20 focused/typecheck/build exit0, authored unchanged; build output changes are expected. UI90e3f2dafdf01747 has116 compiled files frozen and SHA-verified in ui-builds/90e3f2dafdf01747 (manifest e30fd7fd94806d528c4dc4bfbefcf88b45fc8372d341abcb276ec070499d13f5). Older443cee receipt has a compiled manifest but its old full bytes were not frozen in an available immutable directory; new bytes do not replace that old closure.

media-electron-c06-06:12 actual checks, Electron56724/56600 naturally exit0; scope includes exact original-byte migration backup, native URL rejection, four catalogue GET/auth requests,503 explicit retry/no loop, independent SDK CAS failure, separate Agnes selection,960x640, cold defaults/no secret disclosure/no HTTP replay, unchanged old conversation snapshot and independent readonly SQLite. Provider independently audited original IPC,116 compiled bytes and added a third cold native reader with0HTTP; report continuation-provider3-20261206/gui-media-candidate06-independent-audit03/report.json SHA08dbaad1cbb8bc7d3a912422e7658a246b63b49a9faa9b6b1f346048fd04e3cc. Viewed media migration/video/small and Apps cold screenshots show readable complete content and whole-viewport modal; these are Electron visuals, not OS DPI/IME evidence.

MCP Apps c06-01:4 actual checks, Electron42920/71368 naturally exit0; real resource bytes/standard initialized opaque scripts-only iframe, denial0RPC, explicit separate once approval→42 without model round, cold persisted frame/raw receipt/transcript/no replay. source unchanged. Full UI current source:91 passed files/1 skipped;924 passed tests/1 skipped,287.19s,exit0/source unchanged (full-ui-suite-media-apps-01). Skip remains explicit and is not an automatic pass.

TUI media original c06 RED is Unknown command for /tti status (media-tui-c06-red01). New c06 exact1554-record private projection gt5/w changes only terminal/context.rs,mod.rs,screen.rs plus new media.rs: native defaults/config/catalogue/select/retry and masked secrets; background GET keeps input responsive. No media single-operation cancellation API exists: report unavailable and retain pending, never send fake Context/stopPrompt cancellation; /quit shuts down Host then awaits settlement. First private CLI test compilation exit101 is preserved (io::Result conversion in new presentation helper), minimum conversion fixed; release-tests02 pending, not GREEN. No private projection copied to main.

Still OPEN: TUI new runtime verification; real media per-operation Stop; Memory public management envelope; Recovery next freeze; managed VM→Host→GUI/TUI/store/VNode/callback/theme/sound/Shader; producer Computer Use/background control; reliable native foreground target, true100/125/150/200DPI/IME/picker/Windows Terminal; non-Windows same-union runners; final Windows installer/portable/asar/resources/install-uninstall and same-final-candidate AiO four-lane7200s. No final7200 reservation/run and no held native non-Windows GUI runner. Overall GUI/TUI acceptance=false; no percentage, publish or total-goal closure.


## GUI2 checkpoint09 2026-12-06T10:54:28.467Z

TUI media五叶已冻结交付tui-media-delivery-v1（manifest af2d68077c333ef528e1ed88d76fb21d7cefbb4566ddbefc19e5f88248e89fa5）：私有c06衍生EXE fdcaf9fa…ddcc1，CLI27/fmt/严格workspace alltargetClippy/build0；真实ConPTY媒体9+原通用TUI19均0/source unchanged，两个媒体终端自然0。原粘贴后Escape RED保留，最小修复保留40ms及全部原字节。未写main/w，等待内核联合接收，不当最终候选验收。

UI90e3/c06package02三媒体产物链、冷读、独立owner/SQLite与全量解码已实际完成；图片原总runner1（helper缺参）保留，补owner阶段0，不改旧收据。两视频100frames/25fps/4s，现仅MP4 unsupported/system-open fallback，不称播放。Provider独立只读审计保留。main06 intake925/1326/80核对通过，不改标旧GUI候选。

**尺寸勘误：撤销checkpoint08/media06“实际960×640”表述。** 原驱动仅请求该尺寸，截图实为1064×692 PNG；未记录最终client/CSS/DPR，不能由PNG反推DPI。保留捕获窗口无文档横向overflow断言，不重写原报告。Workbench视频冷截图含重复Git dubious ownership红色诊断，不能称整页无错误；未改safe.directory/ACL/owner。

单项目录cancel由内核排c08，目前无route/DTO/EXE，继续OPEN。Memory公开管理/Recovery/module闭包、真实Computer Use/系统输入/DPI/IME/picker/Terminal、非Win同联合、最终包/install与四lane7200s仍OPEN。完整分层、原失败、精确证据见 .runtime/gui-tui-polish-20261205T115046Z/continuation-02/checkpoint-09-notes.md 及 product-acceptance-ledger.json。overall_acceptance=false。


## GUI2 checkpoint10 2026-12-07T00:22:15.062Z

Recovery原产品RED（恢复后仍显示旧5条消息）已用最小强制owner-bound getSession修复，普通/AiO/读取失败三回归先RED后10项GREEN；当前UI33d2d35d09674396已冻结116 compiled与541 authored，typecheck/build0、authored drift[]。真实c08+UI33幂等恢复窄驱动自然exit0/source unchanged，rollback completed后重新getSession为0条并在其后显示成功；Electron19200自然0、0模型/工具重放，独立schema7/proof1/reverted2/committed1/原字节权限与prompt全通过。截图1280×820已审；预约已释放。只认证本刷新切片，旧c07模型两请求/两文件工具/冲突/Stop/cold沿原身份复用，不冒称c08新写入已验。

原fullUI03=935/1/1超时+EBUSY，full04精确安全强停及父仓库只读Git审计保留。测试夹具Git ceiling最小修复原RED→GREEN、原15秒/业务断言未放宽，focused21 GREEN。fullUI05已真实终态0/source unchanged：94files+1skip，937tests+1skip，仅刷新修复前UI7e源码；不核销UI33全量。原readback普通260字符SQLite路径RED经namespaced path/真实initialize项目DB修复后独立04通过，原02总runner1保留。

c08938/1673/80与正式API已逐SHA核对；官方generate:core-types一次exit0、2139 main/w声明输入drift[]、生成字节相同。没有另起Cargo或重复metadata/check。TUI媒体5叶现已实际CAS→privatew并包含c08，不再称prepared-only；尚无该联合TUI运行结论。c07完整1080/1/6 exit101保留，c08 root全量最后读仍未终态。

下一切片：依c08唯一冻结合同接stopMediaModelRefresh，Stop返回stopping后仍等原refresh Promise；随后getMemoryManagement raw只读，mutation/import无公开route继续OPEN。Rust-only模块mailbox78不等于publicHost/renderer接通。真实系统DPI/IME/picker/Terminal、ComputerUse、非Win同联合、最终安装/便携包及四lane7200s仍OPEN；overall_acceptance=false。精确证据见continuation-02/checkpoint-10.json与recovery-session-refresh-c08-01/，不按测试数换算百分比。


## GUI2 checkpoint11 2026-12-07T00:52:10.343Z

c08目录单项Stop消费者已接：图片/视频显式projectRoot+operationId，Stop仅请求、原Promise未settle不解除pending；旧Stop拒绝不串到新刷新（原RED→GREEN）。Media/桥接/i18n定向28通过，typecheck03/build01为0。真实UI32ac87cab2570015+c08的exercise3+restart1与补独立SQLite1组合通过；两Electron及cold native自然0、3GET（两取消无commit、一commit先赢/迟到Stop真实过期error无回滚）、冷读不重放、默认及旧session snapshot保持。原01隐藏侧栏hit拒绝/0GET和02总runner1（末reader错误取listSettings.workspace）保留；只修验证器、补reader0，不重跑已完成GUI/seed。全部4截图已审、预约释放、owned[]。Provider独立audit18-v2见其正式交付，仅此消费者切片，不认证最终包或TUI。

GUI0518d4576d1edbcc已新增Context页ProjectMemory：用户显式读取getMemoryManagement原raw snapshot，完整native items/provenance/version/linked events/legacy diagnostic JSON，正确项目与availability；跨项目迟到结果拒绝。6新+2原Context测试通过，typecheck/build0。真实空库1项（原01）+legacy/native/restart/独立SQLite/cold5项（02）通过，0HTTP、Memory/config与原synthetic fixture app字节不变，3Electron+1cold native自然0；native source model/写入seed直接复制，不重放。01总runner1为验证器假定legacy有models，absent已通过阶段不重跑，仅运行剩余case。真实Stop是读完后过期error，不能称positive pending native取消；单元pending/Stop与真实lateStop分开。mutation/修正/删除/import仍无公开route，保持OPEN，无伪管理控件。4截图已审、预约释放。

**冻结口径勘误：UI33/32ac的source-manifest记录的是输入路径+SHA身份，不含完整源字节目录；116 compiled有真实字节。不可称541 authored字节可恢复。** 新UI0518现同时复制实际544非编译输入字节（248项目/配置、295固定依赖、1harness）与116compiled，各copy均逐SHA核对。原旧收据不重写、不借此重跑。

c08完整release原gate已实际SHA读回：exit0、25targets1100/0/6，receipt7882b1…/summarybe404a…；c07原1080/1/6 exit101不改，6ignored未核销。内核main39已按owner receipt应用，main08原fulltest尚未终态，不消费可变t、不改标旧候选。当前源唯一新fullUI单worker正在运行(full-ui-suite-consumers-c08-01)，其终态须另读，不继承旧937/1。

TUI已把c08完整1673输入逐SHA复制到GUI私有.runtime/gt6/w；未修改Rust、未启动新Cargo，按内核安排等main-tests01真实终态后才用本方gt2/t窗口。下一项：TUI目录Stop、Memory raw读、磁盘恢复管理；再做对应ConPTY与同联合候选验证。模块theme84/mailbox78仅owner native交付，不是public Host/renderer或真实官方模块执行。真实系统输入/DPI/IME/picker/Terminal、ComputerUse/背景桌面、非Win同联合、最终installer/portable/install及同最终四lane7200仍OPEN。overall_acceptance=false。


### checkpoint11 current-source UI full gate 2026-12-07T00:53:34.218Z

UI0518 full-ui-suite-consumers-c08-01 actual exit0/source_unchanged=true：95 passed files+1skipped，950 passed tests+1skipped，299.23秒，660完整输入身份前后drift[]。收据SHA0f0bb44834568016d92c19f0e47e2c6ba7182672393de0f45e35ac9ae20147f6。这是当前Recovery刷新/MediaStop/Memory raw代码的新完整UI gate，非新Windows包、原生输入或其他专项最终验收；未通过计数换百分比，既有1skip保持未核销。TUI仅验证器syntax check和c08私有源码1673输入接入，仍未新Cargo/Host/ConPTY执行，等main-tests01实际终态窗口。


## GUI2 checkpoint12 2026-12-07T01:38:35.682Z

当前UI0518完整原回归已终态950passed/1skipped、exit0/source unchanged（full-ui-suite-consumers-c08-01，95files+1skip）；不重跑、不继承成新Rust或最终包。main08正式EXE867fef90…/identity65271a1a…/workspacec54ef714…均已实际核SHA，原主线fullgate22d8beaa…于2026-12-07T01:03:31.534Z真实exit0、25targets1100/0/6；原c07RED及6ignored不改。

新私有c08四terminal叶(context/media/mod/new recovery.rs)已完成目录单项Stop、Memory raw读、原生检查点检查与明确确认。候选candidate-tui-consumers-01 EXE71b25a7f4047ed224c515619fe3baac88791502e850b81e7598a01e7dbe3e42b，identity46d38508…17a20，1674份source原字节与81product均逐SHA封存。CLI29/0/0、fmt/严格releaseworkspacealltargetsClippy/build全0/source unchanged；原漏import101和nonminimal_bool101保留、最小修复，无lint抑制。实际ConPTY目录Stop4、Memory absent/legacy/native各3、Recovery3与通用19均自然exit0，MessagePort/PipeWrap0→0。目录错Stop不误伤、原Promise终态后解除pending、两取消无commit、正常commit后Stop不回滚；Memory完整raw/availability/provenance/links与冷SDK/独立文件一致，0HTTP、不初始化缺失native库；恢复默认Enter/Esc取消、明确Down+Enter幂等完成，独立files/permissions/SQLite保留原文、proof1/reverted2/committed1，无重放旧模型/两工具seed。新恢复说明进入scrollback，短确认框默认Cancel；pending阻止新命令/提示词，只有native success=true且status=completed才显示完成。

通用TUI旧driver的Windows强制process.exit(0)已保留原字节，改为bundled ConPTY+资源基线等待和自然退出，原19项断言/10秒未放宽；本轮确实自然0。媒体漏synthetic env key及迁移Recovery app被原生owner过滤的两项fixture RED与原入口RED分列。原private候选不代替最新main08/c09联合产品。正式四叶before/after交付：tui-consumers-delivery-v1/manifest.json SHA14c1ed94d6863589394cf20067b36908351d9133a8e326d2cdc3ab371106bb65。私有Cargo/ConPTY窗口已在01:33:53Z释放、无自有候选进程残留；内核已接续c09 native，不启动新的Rust/Host/ConPTY作业争用。

官方c08 check:core-types实际exit0，九个Rust元数据/锁/脚本/声明输入不变；隔离HOME误触Rustup在项目内生成同版本工具链副本，原副作用说明与字节现场在check-core-types-c08-01/environment-side-effect-note.json，不称无filesystem/network副作用、不升级产品依赖/锁、不删除现场。未来必须固定现有RUSTUP_HOME/CARGO_HOME。

五层：本切片已实现/实际接线/私有本地验证；最新联合候选应用与正式包验证仍待完成。Memory mutation/deletion/import/feedback更广范围、positive pending原生Memory/Recovery取消、恢复全崩溃边界/AiO TUI归属、模块public Host→renderer、真实ComputerUse producer、系统DPI/IME/picker/终端宿主、非Win、最终installer/portable/install及同最终四lane7200s仍OPEN。75行分母、既有joint/package flags、overall_acceptance=false/final_candidate=null保持。详见checkpoint-12.json与四叶DELIVERY.md；不得按测试数换工程百分比。


## GUI2 checkpoint13 2026-12-07T02:06:37.741Z

RTP取消消费者原RED已明确复现：native result.cancelled=false且任务正常完成，原UI因无条件本地标记在列表/详情两处显示已取消。仅App.tsx两行改为只在cancelled===true记录，新增聚焦回归；原RED02 exit1、定向RATS/RTP11和完整App交互205全exit0/source unchanged，官方typecheck/build exit0。新UI aa2cbded0f92e77c已逐SHA冻结116compiled+544非编译输入原字节（ui-builds/aa2cbded0f92e77c）；build原source_unchanged=false仅因正常compiled输出，authored/dependency/harness漂移[]。red01为shell测试名选择错误造成全skip，green01准备脚本为CRLF锚点失败且未写产品，均保留且不计GREEN。未新跑Host/Electron/ConPTY/Cargo，未将旧UI0518 full950/1改标新UI。新完整全套/实际Rust producer/Engine/联合/包仍待。

RATS实物/源码新增缺口已由kernel3确认：main08 frozen core模块表无rats注册，ACTIONS无15个现有UI RATS action，客户端叶仅在rats-dev有隔离验证，尚未接公共Host/SDK。旧Engine目录在已查G:/Reverie范围不存在、env未设，owner无真实Engine候选；旧skip e2e实际启动Python，不能冒充Rust。只读source-bound证据rtp-cancel-result-01/rats-source-intake.json；features-02/03保留必需且改记后端接线/真实Engine阻塞，不缩范围、不新建Engine。

c09仍无正式候选/API，kernel报告原native6/1并保原RED，Context正在补managed correction事件redact实际缺口；当前编译窗归Context。四terminal14c1ed94仍已核收/applied0，本方仅JS/freeze/只读，Goal保持active。Memory mutation/import、模块publicHost/renderer、ComputerUse及真实系统DPI/IME/picker/终端/非Win、最终安装便携包和同最终四lane7200s均不核销。75行、既有joint/package flags、overall_acceptance=false/final_candidate=null不变。


## GUI2 checkpoint14 2026-12-07T02:17:20.113Z

已独立逐项读回内核main08原SDK八入口：getTokenStatistics/exportTokenStatistics/setTokenPrice/getFileChanges/getSubagents/getSubagentRunLog/probeProviders/steerPrompt全部真实Unknown action，Rust自然exit0、EXE867fef90…原字节相同。原报告shared-sdk-audit09/main08-route-red01/report.json SHA3634b78f…c90d29；audit_passed=true仅表示缺口核实，public_adapters_available=false/产品RED不核销。GUI未重复运行Host。对应8份070fa25原Gitblob源码/测试已只读冻结missing-consumer-contract-sources-01（manifest5c84bba9…f70b）交唯一内核owner，不造stub/不改Python/不扩子代理延期。声明/动态调用补扫160个core response声明未增加实际使用的新缺口，不能因此推论其余动作业务均可用。

RTP取消两行修复现App205+相关importer35+RATS11、typecheck/build0，UIaa2cbded0f92e77c的116compiled/544input原字节仍冻结；新完整UI全套/真实RATS producer/Engine/联合/包仍未认证，旧UI0518 full950/1不改标。扩展picture73文件/9自建图只读核收仍非Host/官方模块/产品renderer。c09无正式API/EXE，Context focused安全修复占用编译窗，TUI4叶已核收仍applied0；本方无新增Cargo/Host/Electron/ConPTY/账户/系统设置动作。Goal active，75行分母、overall_acceptance=false/final_candidate=null及全部系统/平台/最终包/7200门保持。


## GUI2 checkpoint15 2026-12-07T02:36:51.145Z

偏好失败恢复已完成最小修复：保存失败后的旧fallback读取晚到不能覆盖后续成功字号；fallback读取失败有显式错误处理且不产生unhandled rejection。原两项RED/1unhandled保留；仅App.tsx序号检查与catch、新增两项App测试。新增测试不支持的ByRoleOptions.exact导致typecheck01失败已单列，随后只移除该无效选项，断言/超时不放宽。定向3、五文件257及typecheck02/build01均0。当前新UI完整原suite终态：Test Files  95 passed | 1 skipped (96); Tests  953 passed | 1 skipped (954); Duration  253.15s (transform 2.35s, setup 0ms, import 13.62s, tests 192.77s, environment 31.79s)，exit0/source unchanged，收据a8a81293b9ab3a85dcb8a6650ce07bdeadfd7d3a5ff2da35bd3a3c714ac4b3ff。旧UI0518 full950/1和aa2切片不改标。

UI c2bb74dacc7b14ff已实际冻结116compiled+544非编译输入原字节；manifest f2be5efaffc6bb4a603927a37305606b7009baad952211894a76cf5fc13f8fae，source-manifest 8b8f1135e713c2259a126b04572ad797908e37be828a5469f7b91b5270267a46，build前后非编译输入drift[]；compiled正常变化不称全source不变。仍无本切片真实Electron失败注入/冷读/联合/包认证，不改变偏好布局或用户真实存储。

TUI四叶14c1ed94已由Root在2026-12-07T02:32:31.133Z实际CAS至私有w，application02收据3c3042e6817360e8517ebb87ef29134935acbac3c1feadf7fef24a1a9e0a19a7，passed=true/main_written=false；先前applied0是历史，当前private-w applied4，不冒称主线/最终候选。Root native02的8+4+42原门实际GREEN仅opt0；正式c09状态按checkpoint对象与owner交付为准，禁止消费DRAFT。八公共adapter Unknown action与RATS通用Host缺接仍OPEN；真实Engine包缺失仅阻塞Engine配对，不延期通用RATS。

扩展common-math82记录/2delta及原native102/browser15已独立逐SHA读回并实际看图（module-ui-binding-02/common-math-intake-01.json）；没有执行模块/实验、未选择正式renderer、未去guard。当前仅纯UI/freeze/只读，无新Cargo/Host/Electron/ConPTY/账户/系统输入动作。75行必需分母及五层最终门不降，overall_acceptance=false/final_candidate=null；真实DPI/IME/picker/Terminal、ComputerUse、非Windows、最终installer/portable/install及同最终四lane7200仍OPEN。


### checkpoint15 addendum01 2026-12-07T02:50:12.032Z

偏好实际消费补验已完成有界证据组合：同UIc2bb/main08 EXE867fef90…、同隔离settings，真实Windows Read-sharing锁两次EBUSY拒写；真实旧fallback读仅在验证器IPC交付边界延迟，不能覆盖后续已实际落盘的大字体；一次明确synthetic read传输失败正确显示且无unhandled。原02两故障检查已完成，但原总runner因三个可关闭错误toast遮住最后字体按钮被真实hit断言拒绝，仍RED。没有使用DOM click或放宽15秒；03仅复用原fixture完成两次明确新选择/文件读回，不重置或重复故障。03旧cold图仍为启动画面，已保留并勘误；04仅补cold：actual initialize state完成、loading-screen消失、外观页大字体active及新截图，不重放保存。

组合报告preference-recovery-01/electron-combined05.json SHA1036526eb3b205096b0ded3402c18852e6fa6c5eeece5dab280aed2d6ecc6bae。02/03/04四个自有Electron全部自然0，两文件锁自然0、owned[]，compiled116/native81原字节核验；03/04原runner source unchanged。四张适用图已实际审阅，实际PNG/CSS1280x820、DPR1，不据此推系统DPI或物理输入。在原toast堆叠后的同进程最后重试未完成，不能以跨进程明确新选择偷换；原三类observer失败、原图与raw不改写。产品本次无新修改，因此不重复953/1全UI或typecheck/build。全部更广五层/平台/实包/7200门继续OPEN，Goal active。


## GUI2 checkpoint16 2026-12-07T04:25:59.994Z

c09正式API/EXE已逐delivery79、compiler940、workspace1770、runtime80核收（c09-intake01/audit.json）；原full1112/0/6与main09新正式交付分别保各自身份。官方generate/check types实际用Cargo metadata --no-deps --locked和精确SDK02 --protocol-types，声明未变，8个Cargo/lock/script输入本次又核same。

Memory GUI新增真实preview/correct/delete/import消费与完整project/revision/tags/hard/soft/digest提案、本地明确确认、默认Cancel、原Promise/Stop、错误后清旧快照并重新读取、不自动重试；无actor/force/任意backupPath。confirmed是可信本地客户端边界，不声称Host证明用户确已看过。bootstrap导入取消可留下初始化DB/lock/备份，错误不等于零副作用；不清理或自动重试。原harddelete过度禁用与deleted=true但revision未变误报，3项RED→四文件33 GREEN。CRLF/BOM/Unicode原字节经粘贴/编辑保留，derived item的Python/Rust trim保BOM、标签沿native合并；不要用JS trim/覆盖标签规则替代。

实际GUI e9+SDK02：04导入/修正各一次已commit但wrapper因观察器JS trim误期待剥BOM RED；05逐字节copy该完成fixture与原IPC/owner继续，未重放两mutation，真实OS lock的pending Stop/原Promise、soft/repeat无revision变化、deleted及superseded harddelete、两Electron+两native冷读/SQLite/backup/0HTTP 6检查GREEN且自然0。IPC末端受控暂存只用于看pending，不冒充延迟native；原始源app不变。所有01–04失败保留。

亲看图发现无样式.modal审阅面板，原视觉/测试RED保留；仅改现有form-modal+16px内边距。私有UI01939ed6d6bae77d build03 exit0，115compiled+556输入原字节（261 authored/config/public+295 pinned deps）已冻结，shared dist未改。06真实review/cancel/viewport/滚动1项GREEN，外wrapper因read-only SQLite生成WAL/SHM RED；独立原DB精确副本readOnly重现同size/SHA extras，源DB/legacy/backup/lock4原文件全byte相同，review-completion07审计GREEN，不重写06。06 PNG采于既有入场动画阶段，computed panel/布局已核，最终静态视觉矩阵仍需在最终候选稳定帧单列，不把此图说成全系统外观通过。

新源码完整UI原suite  Test Files  96 passed | 1 skipped (97);       Tests  967 passed | 1 skipped (968);    Duration  257.42s (transform 1.93s, setup 0ms, import 13.36s, tests 194.32s, environment 34.55s)，自然0/source unchanged；check:core-types0。旧953/1与e9功能证据不改标新bundle。967测试数不换工程百分比。main09精确1592源码已私有复制gt7/w并核size/SHA，只准备下一TUI tests，无Cargo/Host/ConPTY；当前Memory mutation/import TUI仍OPEN。

扩展新owner=01a24e81-cddd-7d12-9514-4ba2d36f7fe7，旧owner历史保留。module MAPPING末尾primary更正覆盖v1：Button(event)、Input(value,event)、Select(value,event)，不能按省略参数的调用点删event；Root sealed authority/public DTO、GUI真实ack/retire和完整Shader/audio等继续OPEN，不重复纯叶实验/去guard。

75行分母、所有最终五层flag、overall_acceptance=false/final_candidate=null保持；无新installer/portable、安装/卸载、真实DPI/IME/picker、Windows Terminal/非Windows、ComputerUse producer/native desktop与同最终4lane7200证明。Goal实际get_goal=active且无budget；没有新建/完成Goal或扩Git发布授权。


## GUI2 checkpoint17 2026-12-07T05:05:27.466371+00:00

Memory TUI gt7 has progressed to private implemented/uncompiled, based on exact main09 immutable1592 inputs, only terminal mod.rs/context.rs changes plus new memory.rs. source-precompile03.json SHA024ff88f467d847a580714f7a015c9462e2952688e1e35cb5f194ed1289a1e2c and precompile-byte-closure03 preserve the exact three leaves; outside drift[]. Complete native proposal/revision/content/tags/hard-soft/digest, default Cancel/Enter/Escape, explicit local confirmation, no actor/force/arbitrary backup path, pending original-request/Stop, and stale-review invalidation are implemented in source only. Exact /context stop|cancel and memory help are allowed during Memory mutation; Recovery restrictions stay unchanged.

Eight Rust contract tests are registered but NOT RUN. Only scoped rustfmt parsing/format checking has run: original static01 exit1 on three added long arms, fixed static02 exit0. No Cargo, Host, Electron or ConPTY started in this stage. The new native TUI driver syntax is valid and now includes real OS-lock-held pending correction with both Stop aliases, original cancellation terminal before lock release, unchanged stored revision/data, old review invalidation and no retry, in addition to original import/correct/soft-hard/cold/zeroHTTP/resource assertions. Those are prepared assertions, not passing results.

Kernel currently owns Custom native opt0 compile after Context focused02 exit101; prearranged Writer focused follows, then GUI gt7 jobs1 CLI window. GUI keeps waiting for explicit natural release; does not borrow kst/t or run a second Cargo. Three leaf/native entry RED→focused/full affected CLI/fmt/strict/build→ConPTY chain remains required. Existing GUI967/1 and actual e9/SDK02 mutation evidence, UI01939 review completion07, and all earlier observer RED remain on their original identities. UI01939 stable post-animation frame is separately prepared; no mutation replay or fullUI rerun is required for that thin read/review/cancel slice.

75 required rows and all final gates stay unchanged: overall_acceptance=false, final_candidate=null, Goal active. Main/w/locks/resources are untouched. Final package/system DPI/IME/picker/physical terminal/nonWindows/ComputerUse/fourlane7200 and shared adapter/module/RATS contracts remain open. Checkpoint16 and its addendum are historical and are not rewritten.


### checkpoint17 addendum01 2026-12-07T05:20:03.754516+00:00

The approved stable-frame-only slice actually completed on UI01939 + SDK02: memory-stable-frame07 wrapper natural0/source unchanged/inside five-minute reservation; memory-mutation-electron-c09-07/report.json SHAe111aabfd9d93b9a937a3da86876fac4cb3bf2c12dbd2874a942967d04d5654b. One actual native read, complete review, opacity1 stable PNG, Escape cancel; zero correction/deletion/import/HTTP. Native7128 and Electron24516 both natural0, release-receipt owned[] at05:18:50Z. PNG b45b4e12fe331b05240ad57a69dfa7de8289026b2cfede02cc882291b6c205b5 was actually inspected: real1100x760/CSS1100x760/DPR1, opaque panel, padding16/border1, full review scrolls within the window; not system DPI proof. Earlier04/05 functional and06 observer/transition-frame records remain unchanged. Overlap with Writer private focused compile and permitted independent extension loopback is recorded, not called a cause.

Root independently closed its UI input finding as auditor schema assumption:295 dependency records omitted size but all declared SHA matched; original error01 preserved, corrected gui-c09-full-intake02 receipt ff2ea8d091c4738cb22fa9d91a12b366e231c411ff1416d591651396bb1b3c14 reported115compiled/556inputs and original967/1 binding GREEN. GUI read-only copy follow-up04868732 also matched556, with no copy/source/manifest repair or replay. Do not retain this auditor error as a product defect or rewrite old records.

gt7 product remains private implemented/uncompiled, source-precompile03 unchanged; new native driver adds actual competing SDK revision-conflict assertions and now SHA05a2607258562f584422b157efb61b5b0cf3d285be66f6d7e01e7c0cda56320a, syntax0 only. execution-preflight02 freezes7 verifier files/9 exact commands; it is preparation, not RED/GREEN. No Cargo/ConPTY has started, still awaiting Writer natural terminal and kernel explicit window. All75 required rows/final flags remain unchanged and Goal active.


## GUI2 checkpoint18 2026-12-07T05:51:48.279927+00:00

gt7 Memory TUI consumer now has real source-bound private runtime evidence, not merely precompile code. Exact main09 baseline1592 +3terminal delta gives1593 immutable source records and81 products. EXE0f81e296b7a274a8c00589bc21d38fa935eec63517d412986dbedef61dd2da5f, identity92f48bda126d9fa5d964ce43e31528500c354c8d3ea659915a0f546ca2571b2b. Only a newly unused display_text import was removed after static printer migration review; no unrelated source edits.

Original main09 /context memory preview entry actually RED1 after original15s/raw-read-only output; no mutation. New focused8/0/0, CLI all37/0/0, fmt0, strict locked/offline release workspace/alltargets Clippy0 and release workspace build0, all source before=after. No workspace fulltests were run or borrowed as new proof. Controller01 completed every quality gate then failed on its own args-label indexing before freeze; original TypeError/receipt retained. Controller02 verified all completed receipts+1593source and resumed freeze/ConPTY only, with no quality rerun. Preparation cp1252 error is likewise separate, preserved, not a product failure.

Actual Memory ConPTY8 GREEN: full owner/revision/content/tags/hard-soft/digest review, default Enter/Escape cancellation, explicit import, cross-write bracketed paste preserving raw CRLF/BOM/CJK/Emoji/valid0~, competing native revision rejection/no auto rebase/retry, two genuine OS-lock pending Stop aliases/original native terminal, soft/repeat/hard delete, cold native/SQLite/zeroHTTP. Original general TUI19 GREEN. Both real driver chains natural0, two lock holders0, native cold/competing processes0, MessagePort/PipeWrap0→0. New readonly copies verify integrity ok/revision7/items0/events6/tombstones3/messages0 while originalDB bytes stay same.295harness pinned dependency SHA identities explicitly reuse the prior frozenUI01939 reference and match post-run; not fabricated new per-run before snapshots.

Formal3leaf before/after delivery=tui-memory-management-delivery-v1/manifest.json SHA5c9e74077935c630f4f8a678a29b6bfe49d47e3cc516e40cfd58b9d9258bb28c, includes4verification files/22original receipts. Current main old2leaves remain exact-before and newmemory.rs absent; main0writes. Kernel received the immutable delivery, application still pending. Unique release=tui-memory-window-release01.json SHA62288b4017e3f122663ec0c090f9552003dece82281a3a51a8aaf320a6c9d01a at05:43:44Z/owned[]. Root reclaimed next native slot; GUI starts no new Cargo/Host/ConPTY.

Context routing actually verified: Contect Engine4=01a24f0a-e3c7-77b1-a5fc-7f7e4f8237a3/local, active/read-only takeover. OldContext3 100turn systemError and older routes retained; do not dispatch execution to oldchat or infer a product failure. NewContext also respects Root native-union89796 window.

This is implemented/wired/local/private-development-joint, not current main/finaljoint/package. Broader owner/late-result matrix and bootstrap cancellation phase, model projection/query/feedback, shared adapters/RATS/module/ComputerUse, realDPI/IME/picker/terminal/nonWindows, installer/portable/install and same-final4lane7200 remain open.75required rows/overall_acceptance=false/final_candidate=null/Goalactive unchanged. GUI967/1 and prior UI01939 stable frame07 retain their own identities without rerun or relabel.


## GUI2 checkpoint19 2026-12-07T06:45:01.675540+00:00

原75行选择extensions-01。13个C07第一方冻结输入逐size/SHA相符，手动manifest URL→prepare→inspect/activate/trust/enable真实现有链已查；正文缺口位于SkillsView，bridge/generated SkillLookupRequest/native inspect已存在，不虚报缺协议。只在私有ui-stage-c07-01补六叶：原字面正文、完整path/name/hash、Rust Unicode scalar分页、显式继续/重新读取、拒绝清旧文、pending关闭/晚owner隔离、shadowed/unsupported禁用；pin/rescan和权限规则未改。

原缺按钮RED1保留。首次reader运行暴露末页按钮移除后焦点掉出对话框/Escape失效，补精确contains断言RED1后最小焦点安置GREEN；typecheck01仅测试helper旧推导缺lookup返回union，补一个单位fixture类型后02 exit0。定向10/0（207原无关项过滤，不是full）、typecheck02/build01自然0且source unchanged。UI a33d3d9173298f31已冻结115compiled+264authored+295既有依赖原字节；node-pty288文件前后相同，shared dist/.kernel和main UI未改。freeze helper曾假设所有记录有stage_path而KeyError，保error01/partial379字节，逐SHA读回后仅续freeze02，不重build。旧967/1/UI01939成绩不改标。

C10正式100delivery/941compiled/1815workspace/80runtime独立逐声明size/SHA核收通过（audit cdfe86a2218ef9811d34115bab75743342bce9a313db91ec3f47cbb9eced3b73）。TUI3已exact private-w应用且编入C10；当前不是main/C10 ConPTY/full/最终包通过，旧gt7收据仍原EXE。真实C07 Electron driver仅syntax0/NOT_RUN，保原相对ZIP/本地decoy/完整文件与Skill/两GET/冷启强断言；拒绝无Ext原public GREEN或无Root新限定窗口时启动。当前无新Host/Electron/ConPTY/Cargo/物理输入。

Goal active，75行、overall_acceptance=false/final_candidate=null不变。共享adapter/RATS/module public renderer、ComputerUse、真实DPI/IME/picker/终端/非Windows、最终安装/便携及同最终4lane7200等仍独立OPEN，不将任何本切片测试数量换百分比。


### checkpoint19 addendum01 2026-12-07T06:54:59.783054+00:00

C07公开原驱动在同C10真实终态为5PASS/2RED，外层exit1；report080e3cd0…a71a9、outer4f2a2b2d…43887、release904b1e4e…ebcae均直接读回。两cold native自然0/input[]，active SHA/完整body/fileSHA实际一致，auto_update两次均true、无显式更改；原冷启动0GET和总2GET断言因实际共4GET失败，保全部原断言和结果。D03原决定/冻结source graph支持default-true＋startup-once，原run未记startup事件关联，不能把source归因说成已观测once，也不能据此泛称缓存产品故障。

Root要求分开保留default-auto事件/身份与另名明确opt-out冷缓存0GET/身份/body两案；GUI尚未核收它们新终态，实际Electron仍NOT_RUN/无窗口。原准备V1七GREEN门禁维持拒启、源字节已另存；后续按正式两案收据修订V2，不关产品默认去换原GREEN，不删改5/2，也不拿纯UI10/typecheck/build补替真实接线。新审计c07-default-auto-contract-intake01.json SHAb7a713034a6ee171f11e8f6be23aeea6e9618d3497b26e75ff4d19269845a093。75行及所有最终flag不变，Goal active。


## GUI2 checkpoint20 2026-12-07T07:17:52.733Z

extensions-01接续：C07原SDK七项5PASS/2RED保留。新default-auto11与explicit-disabled10两明确前置分案及四SDK自然0已逐原报告/输入核收；它们不代GUI。固定C10 EXE43a14031…bad00d8/UIa33真实run02只到来源类型选择前，旧label.textContent包含option导致15秒定位失败；0GET/0市场或插件变更。Electron自然0、probe/outer1；Native PID已不存在但退出码未落盘，明确exit unknown，不推自然0。release-receipt02 SHA c4c920acc6e1826801d62974011c1bcc8c0fc113a2a56df82774f1828c156a7e已释放owned[]/端口空，115compiled+559source后SHA相同。

只改另名prep03验证器：从真实label直接文字定位关联select；spawn后立即监听exit并同步保存code/signal，close另记stdio关闭时间。实际compiled requestCoreShutdown用于纯JS原失败复现/修复对照，4/4及两node--check均0/source不变；manifest0a0b40987bb15e02c98bb6f8bf9c5f09c37edf83b716e0354e687060e05d08c5，新probe df42edf9720776c4f43ede3613eeac716940a407ffe69f41363011047302365e，smoke强断言仍e8358c80…a46a。未重build、未新Host/Electron/Cargo/ConPTY，原prep01/02与失败原件保留，旧reservation02失效。已向Root交精确SHA，等其step2独占native自然释放后的新明确slot；真实GUI/reader/cold接线仍未验收。

Extensions2已由协调者实际核100轮systemError，只保历史route，不向其投执行；尚无Extensions3真实ID。Goal实读active，75行/各层最终flag不变，overall_acceptance=false/final_candidate=null。TUI三叶仍C10私有w编入事实，不改标main/final；不重跑已绿GUI967、原SDK21或gt7链。所有剩余公共adapter/RATS/module/ComputerUse/真实DPI-IME-picker/非Windows/最终包/四lane7200保持独立OPEN。


## GUI2 checkpoint21 2026-12-07T07:40:42.089Z

C07 window03因原>210s完整链预算不足，在permit/fixture/server/产品进程创建前拒绝；NOT_RUN/0GET/0业务变更/owned[]，不归产品。随后新Root窗口按固定C10/UIa33/prep03实际run04：Electron12264自然0，外Node16708自然1；真正更多页面hit guard拒绝，checks[]、0GET、0市场或插件变更。原截图已亲看左栏裁切，具体几何根因尚未知，不把getClientRects非空当充分可见/命中证据。Native29552虽已不存在仍无code，exit unknown。原release SHA3dc33846095f0c591e1e1e748f18a1d1d44317a0c85fd8165a42d869b787cf7b/端口53035空/owned[]已即时交Root，未延窗重跑；后115compiled+559source逐SHA与声明size相同，postreadback0a4bad391424d5df4622a580014d30bec3cf198fe60c9f8379e85cf5399a6b67。

Native缺码的driver边界已由UIa33真实before-quit源码纯JS复现：win.destroy触发window-all-closed→quit后，driver再次显式quit重入，第二条null bridge更快finally可先退出；单一正常app.quit保原stop等待到Native exit。本轮仅另名prep04验证器改成单quit，不改产品shutdown或5s；点击在一个原15s总deadline内等待真实可见/非inert/边界内且连续稳定hit，原hit断言仍在，追加完整target/祖先scroll取证，需要时只点真实展开侧栏控件。纯JS8/8及syntax0只证明验证器边界，不代表Native自然0或裁切产品已修。prep04 manifest5d22ef1513af66babdfdc26c5d3fb45b49f5ad9fc91aa39d6d392237ee8737f3，launcher04 SHA8611857ac2d0630d0c2b4e27e63ecd9492aa8e1fa2ee89e6782ea64c97bd9e53，READY86028a6981d6c39c110406c23996a828899b4514bff19f2f8a4d4f53cbd0dc85已交Root。原prep01/02/03、全部失败和未知退出不改写；无新build/Host/Electron/Cargo，等Root retained02自然终态后新明确GO。

原75行与五层最终flag保持，Goal active/overall_acceptance=false/final_candidate=null。SDK正确两分案21项仍为backend证据，不代GUI；C10不是main/final包，原967/UI01939/gt7不重跑或改标。Extensions2轮数上限仍历史路由，尚无新ID。其他adapter/RATS/module/ComputerUse/真实系统和终端平台/最终实包/同最终四lane7200门均独立OPEN。


## GUI2 checkpoint22 2026-12-07T08:09:55.615Z

C07仍未整链验收。run05已真实解决旧边界：原展开侧栏后控件中心x=-124→116，9样本稳定hit后通过原15s；单正常quit下Native18024自然0/exit+close齐。原source-kind仍git导致RED；按Electron官方Accelerator方向Down而非DOM ArrowDown改验证器，并从真实文本框Tab进入closed select，不做DOM赋值或系统focus。run06固定C10/UIa33/prep05真实URL→manifest→相对ZIP正好2GET，原provenance/SHA/unknown字段与Escape不激活已通过，随后用户式明确激活已实际成功；Native3308自然0/owned[]/port57175空。整体仍false，是oracle无条件要求approved_sha256，但冻结candidate.approval_required=false且真实plugin-state只在需要时发。原release be87505519f11c4d40a357d5fc39a1c18aaa3fc344b37f5e573d44efef682a8a与失败永久保留。只读3包文件逐SHA等于remote-original，active SHA正确，trusted=false/enabled=false；不能推trust/enable/auto-off/Skill正文或冷启已通过。

另名prep06按真实pluginReviewRequirements/confirmReview严格核可选审批字段正确存在或缺省、精确plugin/candidate/revision/profile；required时缺/错拒绝。纯JS11/11/syntax0，非fullUI、非Host产品修改。READY06 SHA335590f07c18d2293619cc476283862e9f1d951023cc183c0160ae2288e56398，manifest01b479479b052a11b45ee7acf21de97e7b338d02f97f4a7eb19eeeaadfde8ea8，launcher4119b2329a97f3b41571cb9dd01b778c36546566942cf8244d918f81cf0dd3c9已交Root。Root c11唯一full workspace gate中，本方不新Host/Electron/Cargo/ConPTY，不重build；等真实自然终态及新5分钟GO，旧窗均释放不得复用。run06后115compiled+559source再次逐原SHA/声明size不变。postreadback原verbatim前缀断言假阴性与普通realpath EISDIR已保存；native realpath两边+相对containment严格核后才读本fixture，未放宽路径安全。

用户新批准R品牌作为独立必需addendum追踪，不改75原行/不与C07混候选。原PNG518623B/1254²/SHA05e60c59…7bb0已完整解码；原图查看器彩点后经独立alpha ROI最大1/255、正常浅深RGB合成确认不应直接当产品噪点，原bytes无编辑/重编码。静态16/20/25/27/40/64/128预览已亲看，只有CPU素材证据；原脚本最终tuple与JSON list比较的auditor断言保留，readback02逐源/预览SHA验证。私有一文件before/after delta SHAff00bf6b5d5503f4ec0f5fe475975f61e8ff2785a2ef056ab0880308bd4cabaf，public/产品/C07未改，实际build/两变体深浅/欢迎/侧栏/托盘及包均OPEN；独立avatar和冻结ico不扩大。

Extensions2同ID已实际read_thread恢复active、新turn及可见只读命令真实0，原100轮失败快照保留为历史；已通知协调者，不猜Ext3新ID、不派runtime。Goal active；75原行加明确用户批准品牌addendum均须最终候选闭环，overall_acceptance=false/final_candidate=null。所有未闭合公共adapter/RATS/module/ComputerUse/真实系统及平台/最终实包/同最终四lane7200仍独立OPEN；不换算百分比、不以私有/历史包冒联合完成。


## GUI2 checkpoint23 2026-12-07T08:35:02.827Z

C07 run07 was NOT_RUN: actual preflight08:22:32.645Z preceded Root start08:22:39.308Z by6.663s, remaining306662ms; guard rejected before permit/runtime/HTTP. Original combined message said insufficient active reservation, but this was not depleted budget. run07 release SHA8d35fb43d5364894a0e81316f9489806b79cd03a9fd7b5913db88f9426dee351/owned[] preserved. Root next window08 initial301000ms contradiction was caught without calling launcher; exact correction300000ms separately authorized and kept. No guard lowered and no unauthorized retry.

One fresh run08 then actually completed four GUI checkpoints: manual URL/relative remote ZIP/provenance/SHA; explicit activation with Escape first cancelling; independent trust/project enable; observe default auto=true then actual existing UI checkbox persistsfalse. Exactly two GETs; Electron27224/Native10104 natural0, outer28604 business1, owned[]/62562 released. Original release bc799a96d3848e73b94ded034cdf3eb0653df7ade81eac406e403222a027f9e7 and exercise/IPC/screenshot remain unchanged. Screenshot was inspected: real Skills card exists and displays canonical plugin name. Whole C07 still false: verifier searched bare member while actual refreshSkills supplied relative-archive-fixture-44de2287b06f:relative-archive-fixture. No body/cold completion is inferred.

New prep07 only fixes verifier: select unique actual installed plugin ID + exact package SKILL.md path + frozen Rust canonical naming/nonshadowed record; real aria/lookup/Escape use this native name. Original actual-data regression3RED -> all14pureJS GREEN, final3syntax0; full remaining chain source-bound audit also checks Unicode paging/complete, literal body/rawfileSHA, real Escape/focus, cold selectors/false policy, native alias semantics plus stronger canonical owner/path/hash/complete assertions, original single quit/natural exits/2GET/cold0/SQLite. No product/fixture/build changes;115compiled+559inputs still match. READY07 SHA42d0157036b3069c28582f2cff40a5f9ff5bc23c2e7289ff2d4db8d80fde6761, manifest6b00a8ac79d84449f0b2ecd53d4d4c4a759d3d79813473f66a8705e3967e2bbe, launcher6047af75078ff4a7ef18e391155e64412bbd6e69d6d0b9db6dc103382e3b7d80. Await Root current native natural point/new exact window; no auto-run.

Branding original R PNG has actually been applied to independent ui-stage-brand-mark01 source, one delta among264 authored; application f9ac5502031688b5e84fd78301da045e8dcf3b332cfd3a01fe5512c5c2345123 and checkpoint22-brand-source addendum preserved. Still not built or runtime/tray accepted; C07 frozen UI/main/avatar/ICO unchanged.

Root c11 fullgate is now observed terminal exit0 and source summary25/1144/0/6, same-candidate testEXE frozen by Root; this does not certify GUI or remove getSubagents/command-resume/ignored gates. Root reclaimed a separate native chain after run08 release.75 required original rows plus approved branding addendum remain; overall_acceptance=false/final_candidate=null/Goal active. Main/final/package/system DPI-IME-picker/other platforms/ComputerUse/module/RATS/fourlane7200 remain independent.


## GUI2 checkpoint24 2026-12-07T08:47:42.408Z

C07 same C10 EXE43a14031d046db12b415de9e4905a087de4e6b0e17953202a783a3cccbad00d8 + UIa33d3d9173298f31 full actual GUI chain is GREEN on run09. Actual manual URL -> remote relative ZIP versus different cwd decoy -> prepare -> Escape/no activation -> explicit activation -> independent trust/project enable -> observe default-auto true then existing UI opt-out false -> exact canonical Skill body/source/raw-file SHA -> Escape/focus -> cold GUI -> independent cold native -> all package bytes/readonlySQLite.8original business checks, exact2GET, cold0GET, two Electron and three Rust producers natural0, outer0, owned[]/60978 empty. report acc0916a1f70b53c83a680a6cefe787c1d3da4562ead786d9433b3f04e39d921; exact release c07-relative-market-electron-run09-release.json SHA07d05f85f433d9375c0ba671c8ff6c17f412740340e870221021c0e26a990b75. SQLite integrityok/messages0. Both1100x760 stable reader PNGs were inspected: full36/36 body/Chinese/Emoji, wrapped source, SHA, close/reload visible, no clipping. Not physical DPI or broad-theme evidence.

Formal c07-ui-consumer-delivery01 manifest ff9be1ab87344a0d118c8bcf444aaac2c6b746d08071bc1c717a332e44a3c45f binds six exact UI leaves, frozen115compiled+264authored+295dependency bytes, prior same-source focused10/typecheck/build reuse and new runtime/visual. Six current main leaves remain exact-before; no main UI application here. Ext separately read original report/release/two PNGs, narrow intake9cbfb8c40b02a4fce220e9b7b6857cd58579676bc21c14b70c6a35f128cec4a4. Original SDK5/2 and all GUI/oracle/NOT_RUN/unknown-exit history stay immutable; no new GUI success is written into old candidates. Entire extensions-01/final product are not promoted.

Brand PNG source application is complete in independent ui-stage-brand-mark01 only. One finite actual build entry is now READY: branding-asset-intake01/build-ready01.json SHA147d0298ca0683d63b195b97ae2c8267a5d8d57befa60d0c1aa6e007c07fa99a; build-private-once01.cjs bf0110d8880dd0744cf9d05aaa7b2c7686290911050e8aa3b807e1fb6dacf510, syntax0. It binds264source/295pinned bytes/lock/actual Node+npm+TS+Vite+Electron+pty; one npm run build, exact original PNG in dist, source and fullpty unchanged, independent compiled/source freeze. No fullUI967, type generation, kernel/Cargo, install or Rustup. Root explicitly holds c12 release/SDK8–12min; brand build not yet allowed, no new runtime. Next natural point will schedule the actual single build then a separate visual/tray window; do not stop at source-only.

Modes4 route actual GUI read_thread confirmed Atlas、Writer、WStyle、AiO4=01a24fa2-e2ba-7db2-9e87-1b5a4036454d/local, collaboration mapping updated with oldModes3 history and no execution permit.75 original required rows + approvedbrand1 remain, Goal active/overall_acceptance=false/final_candidate=null. C12/other adapters/RATS/module/ComputerUse/real system and terminal/platform/final installer-portable/4lane7200 remain separate gates.


## GUI2 checkpoint26 2026-12-07T09:42:41.232Z

C07六叶已实际main源码CAS/readback，receipt09c3fab4a798b1237b7a2f56337ec40a3f411df8322ee5f987979c5d549bed9a；品牌原PNG已actualmain精确db8f→05e6，receipt05dd4e037290e7e58f3bd61f736bf74223ad9779c3ba296e49d041e091896e27，all264main authored独核匹配冻结UI44。主shared compiled未写，不改标旧C07/mainruntime/final。品牌C12/UI44 display03四组合1500x960实际原断言全GREEN，4Electron+4Rust自然0/0HTTP/owned[]/51503释放；report6f266f4ee9b1fbe3a1bc6c8e71a4454c47a6b432b46d452e50fd93be86f17c61/release47bba1f8d09542c71abf8190e67275b51d23db1c6282bd994e476914fd2f9cb4。8loading/ready+realnativeTray16px原图已亲看，mark清晰，不充OS托盘视觉。正式brand-mark-main-delivery01/manifest.json SHA6fb736ad31ac807d94a54a7315b425bacba39c4962b6bf424953af8d944eca2e。

原01/02RED和760glass设计hidden不改；03三条shutdown getContextStatus IPC rejected原action/error/time/C12归属已独包，未隐藏/不因自然0抹掉。另真正原CSS缺陷：glass欢迎容器66x210对variant意图66x66，density覆盖column主轴；已在navigation-04留原before截图/源码/实际几何，whole-page visual仍false，待独立最小scope修复与新after，不为PNG擅改CSS。原75+brand1/Goalactive/overallfalse/finalcandidate null，最终包/系统/平台/7200等不核销。


## GUI2 checkpoint33：用户纠正后的欢迎页局部插画闭环 2026-12-07T11:44:45.809Z

明确覆盖历史checkpoint26全局mark方案的当前状态：原软件紫色星环R已恢复db8fd5a0，恢复版603实际显示已过；glass欢迎密度66x210→66x66已独立最小修复并main接收。用户真正要求的classic右侧横卡现在以独立透明开页/银紫光带插画替换，旧底板/R/字样只在classic隐藏，原位置210x130/响应式/文案/Composer不变；globalmark/glass66badge/ICO/avatar/tray不扩。历史误改、失败和冻结UI原件均保留，不倒改旧成绩。

新UIfe019c5149f00cee，116compiled/265authored/295pinned；既有StartPage2 tests/typecheck/一次actualbuild均自然0。正式main13 EXE18663eb1c74009ad2cb34ff7d61997a749074d6a5948e7a6f2d6f3f7af507ae0+UIfe019在1500x960三actualcase（classic暗浅+glass暗）全GREEN；report e67c0cb7b58b43099e253a3ccb37716a15e48ab8c1890b18ca8f970a6488dd60/release2826b5aa49231004a689dcc8cd52196ace6749d68bf59e943607b8ccedfd81b3/visualc4d2b52a5e79340077575774ab7bb456fdda0392d4d4d18994ddda4b4febb062。3Electron+3Rust自然0/close、owned[]/64546empty/0HTTP。原预算不足window01为NOT_RUN，新Root即时许可运行原entry至02，无assert/timeout削弱。

唯一三主源实际CAS与raw读回完成：StartPage e8dd876d730279ac6a7c61d938ecfeb232fe37bb630bf679520f6fc3ffe1f16e；density d155b6ce94952ea44843c5e20a5a3a0b412ea9b673da7294203c741628b5ec5c；独立asset366835e7269dd79682e28c13838fb4e8648cf8ce9fdede0b6e97452ed355088c。receipt455d9ff4cc01e8ab4dc3b12f7d63b148687f392f85188c19cf8baa20d06cddf1/readbackfe78841c。全265source与freeze一致，原其它262/globaldb8f/ICO2d6b/index/refs/1txt2txt/compiled/.kernel保全，scoped diffcheck0，无额外build/runtime。正式交付classic-welcome-art-main-delivery01/manifest.json SHA658e61b42f95904b404fe975568d05ac73f850cb942d96f9b2cb68b337e57e71。

实现/接线/本地/本次Windows开发联合显示已验证，实包未核销。3关闭期getContextStatus错误原样保留为GUI生命周期OPEN；NOT_RUN/旧全局误改/旧私有候选绝不升级为final。75原必需行+一个用户纠正的局部装饰addendum保持，Goalactive/overall_acceptance=false/final_candidate=null，真实DPI/IME/文件框/平台/最终包/7200等仍按原门槛继续。


## GUI2 checkpoint34：main13 TUI同源联合及原失败 2026-12-07T12:15:43.074Z

Kernel单一executor的新Memory02+general01现已完成原驱动8/19，正式main13 EXE18663eb1/identity86acb280/workspacefc866de2/runtime2b98dede，三terminal叶不变，无新产品源码/driver/Cargo/build。原父Node均自然0/null，合计71.023s/180s窗内，MessagePort/PipeWrap0→0；Memorycold/concurrent SDK及两个OS锁子进程自然0，killed_on_failure=false、0HTTP；general仅原loopback模型HTTP，原headless提问code1/cancelled拒绝隐式授权保持。

首轮pipe捕获仍为RED：7项后等待资源基线超时，cleanup PipeWrap2，general未启动。纯Node ambientstdio测量ab29098a复现pipe0→2/file0；Root最小修复只恢复旧wx文件fd捕获，再以同EXE/同脚本/原资源断言新运行。失败时baseline/fd身份未记录，不回填未知数据，也不把首轮或所有pipe环境改写成通过。

独立复制两个小SQLite再readOnly读回：Memoryrev7/items0/events6/tombstones3/integrityok，原空白/BOM/CRLF/中文/Emoji/合法0~事件与完整driver final snapshot一致、cold revision一致，legacy/config原字节未动；general6会话/50消息、19completed+2cancelled/integrityok、CLI_JSON原文回复在盘、固定fixturekey不入对话。新reader一次误期望中间phase的观察器失败287b40ce保留，源核wait会更新label后，仅复读已存两份copy得readback b9efc95678106ca9a215c05df08bb35628980c6bab07aad9d1950f230c041b42，无业务重跑。

正式main13-tui-joint-delivery01/manifest.json SHA124b2f1b062f2cacdca6c5f52291d701b4a0423720840e0143bfef0c7dcbf03a，原failed/成功/lock/HTTP/native/自然退出/依赖/SQL各自身份绑定；context-02及terminal各行只追加scoped联合证据，不据计数核销整个行。75行+localart1/Goalactive/overallfalse/finalcandidate null不变；真实键盘/WindowsTerminal/IME/DPI/极限host/其它平台/最终包/7200及剩余后端门仍OPEN。


## GUI2 checkpoint36：SubAgents私有状态回归与最小修复 2026-12-07T13:01:15.756Z

原red01仅cmd引号启动失败/0tests NOT_RUN；red02原2fail/1pass保留。首项pending显示“暂无运行记录”是产品RED；第二项先是Planner名称oracle，selector-only red03修正为实际Plannertask-2后，原2692委派正文残留断言真实RED。

仅私有SubagentsView两叶：unknown/unavailable计数为—，取得真实snapshot才展示dashboard；日志内容按所选run_id归属，空选择清busy。单次原-t SubAgent现3passed/209按名未选，随后typecheck0，12:57:56.538–12:58:05.256Z；允许与Root release03重叠，不因果归因。source265仅2变化/263相同，main与锁依赖未写；未build/Host/Electron/ConPTY/Cargo/fullUI。

正式私有交付subagents-state-consumer-delivery01/manifest.json SHAeeaa5c1524156ae0da9426c1fdef370ae5c3ded9c74aa8ba4a9b3dc839df7ab9，24原字节记录含before/after、三次原失败及GREEN日志；原jsdom canvas诊断保留。只记录private implemented/local checked；真实新后端生成类型/联合Electron/冷读与实包仍待正式候选和窗口。75原必需行+art1、Goal active/overallfalse/finalcandidate null均不变；不以此核销features-01。


## GUI2 checkpoint38：实际空模型名回退RED→GREEN 2026-12-07T13:47:02.427Z

Root新有限JS许可已实际消费：model-name单test原3a7fApp真实RED（实际空small/找不到worker-runtime-controller）→仅既有subagentModelName的??改||→同4SubAgent定向通过/209按名未选+typecheck0。13:36:35.235–13:37:38.164Z/62.929s，13:44:07Z进程读回[]；无build/Host/Electron/ConPTY/Cargo/main写。current App c5a74aa6/test08d95816；265authored仅2叶变/263不变。原3focused与24record交付不改标，旧observer/工具错误和原RED全保。复制runner错误沿用旧overlap文字，原receipt保留并由release更正为本GO期间Root声明仅formal/ledger，不能据旧字段归因。

正式私有交付subagents-state-consumer-delivery02/manifest.json SHA7de738d598f2d7f08b2470cee771d49fc6be91f6372abdfedfface28929ce5cc/28records；只实现/local通过，生成声明/必要build与实际joint仍待窗口。已实际收repaired-c14正式manifest012d6d63/API05c9bc0f；后端full1170/0/6（25targets、31rawLSP/authored[]）只作owner终态，不外推main/GUI/package。75+art1/Goalactive/overallfalse/finalnull不变。


## GUI2 checkpoint55：main16真实SubAgents五项联合通过，两个独立OPEN保留

原Kernel唯一executor于17:31:02.202–17:31:26.192Z消费固定main16 EXEd0fd835a2c5ad6d54d39e005e22502c516c27b0add47779f258199ffde818e94与UI2d528d15d248048d，exercise3/cold2原五检查通过、12loopbackPOST。两次真实Composer→configured ChildRuntime→只读拒绝/原文件证据→日志和输出→故障恢复/冷读完整执行；原SQLite exercise/cold同SHA1acebceb1f33dfd686953aeb7c497fe0ed1a93e71bf4aaaab5592a5801d57f36，故意损坏的唯一自有log已原bytes恢复。两Electron/两Native均自然0/null、stdio关闭、无watchdog、owned[]/52693无listener。原main14 TypeError和execution-root拒绝等失败保原身份，不回写成已通过。

正式68records闭包subagents-main16-joint-delivery01/manifest.json SHAd12885d429157055654e3e63119dbf6f0ce4886cd22857f9272406c7eb951f3b，原report3d7cdb72/release389b22e1、IPC/SQL/HTTPfixture/故障/七图/selected原source与build/type收据均绑定。官方generate/check0、shutdown持续3/0、一次privatebuild0及原123/SubAgent/ModelSources局部成绩按各自身份复用，本轮不重测试/重扫267或295。单newleaf main-shutdown.test已另源收据068fe499接收，不改历史239006主源manifest。七原PNG已亲看，visual-readback01据实列限制。

两新产品问题独立OPEN：一，实际ui.event envelope的event为object，SubagentsView直接交ActivityItem，eventLabel String(event.event)使工具行显示[object Object]且内层args/output/error没有进入展开区；原timeline-envelope-finding01绑定真实四事件。另名ui-stage-subagent-timeline01已仅准备真实JSON回归，prepared34a90f85/test870347c6，产品App仍冻结原bytes，未运行tests/未修main。二，cold initialize.current_session_id=bf20715888714c82b6d65919582a76bc是internal child，parent744bca3132f74ba8bd9801c31e523ddd仍items首项，两个prompt均属parent，冷无runPrompt。原SQLite child metadata与host child→SessionStore.create→navigation selected写入源码相符，Kernel已确认并独占cont17后继修复；GUI不强行选回parent掩盖原native选择，不覆盖用户期间另选。

以上五项只认证本Windows开发联合slice，timeline/普通会话恢复/插件AgentPlan/真实物理输入、DPI、其它平台、最终包与7200等仍各自必需门。Kernel main16完整workspace原94102仍在途；本轮不继承main15全套，不改原五项report或以自然0抹除其它shutdown轮询问题。75原行+局部welcome addendum/Goalactive/overallfalse/finalcandidate null保持。


## GUI2 checkpoints56–57 local follow-up

Timeline actual-envelope RED→SubAgents6 focused/typecheck0 is frozen at subagent-timeline-consumer-delivery01/manifest.json (8734be6d). Shutdown poll four original source cases RED→same4 GREEN is frozen at shutdown-poll-lifecycle-ui-delivery01/manifest.json (ea47df83); original IPC failures stay under their identities. Both remain private/local, without new compiled/main/actualGUI/package acceptance; main16 original five-check joint scope and two separate findings remain recorded. See continuation-02/checkpoint-56.json and checkpoint-57.json; 75 rows/final candidate/overall acceptance unchanged.


## GUI3 checkpoint58：main17 正式绑定 inputs/READY，未运行

2026-12-08T00:10:55.619Z：实际 list_threads/CODEX_THREAD_ID 核本 owner 为 Electron GUI / Rust TUI3 / 01a252f9-3ef3-7ae1-bf67-fdfa4741f471 / local / G:\Reverie\Reverie-Cli；旧 GUI2 idle/latest interrupted，协调者明确旧 owner 不再写。沿原75必需行与批准的局部welcome附项继续，未新建范围。根与适用子路径未发现 AGENTS.md，执行用户本聊天 guardrails；现有 main/dirty/index/refs/1.txt2.txt保留。

现有 composition01 原 entry d586e770/source9e1b819b/observer87943632/fragment291da364均原SHA。已实际写出 inputs.json SHA82475ad4c981ce7c9be29f4c7d5e11e3b81460662f6112e6cf32a5097821df30 和 READY.json SHA347284f1eb89c1bb5a6d961d792a42de71461dfc8bb6ed9f77e3fb95fdc370d5，绑定正式 successor continuation17-main-validation01 manifest a4c093ff/APIb564/status172c/DELIVERYb51e 与原 dev e409。候选仍main17 EXE263b/identity88e7/workspacea618/runtime69b6，947/1834/80；原full1210/0/6自然0仅生产者既有成绩，无重跑、无新GUI认证、原dev flags不改。旧 PREPARATION-STATUS/NEXT 的await formal为历史，本次BINDING-STATUS01独立纠正，保原件。

268authored清单直接复用现有source02、六变更叶实际hash/size核回；295dependency原记录沿用未重扫/安装；7个frozen Cargo metadata种子与既有cargo工具链SHA窄核。main guard原290+已main接收的shutdown test=291，814protected沿原，index/ref/user-input前8原SHA。仅 node --check 原run/observer/actual三入口自然0/null：这是离线语法检查，tests/build/Host/Electron/ConPTY/Cargo编译均未启动，未提升COMPILED/RUNTIME/MAIN/FINAL。

已把准确命令/inputs/READY交Kernel3唯一核收消费。下一固定scope one_private_main17_types_shutdown_ui_build_only：官方generate/check仅冻结EXE --protocol-types与Cargo metadata→原persistent main-shutdown3→mandatory typecheck→一次private build；保持原>90000ms启动余量、每步有限permit、原自然终态/pty/main/source guards与不得自动重试。无新GO不启动；实际GUI另窗，保原12POST/15s/hit/bytes/owner/cold0/natural断言，以及四工具完整envelope/raw、parent原runPrompt/current_session/冷initialize/getSession/模型逐项一致、closing后新request不跨IPC。

执行计划与验证：①绑定已完成（正式10记录/6叶/7metadata/3syntax）；②Kernel唯一消费后核五步exit/原3case/生成类型/UI冻结/release；③同新候选实际GUI按原断言与原截图亲看/关库copySQLite/冷读验收；④仅据通过证据接收最小MAIN增量；⑤继续原75其余minimum、最终installer/portable/安装升级卸载/物理输入/DPI/平台/同最终候选四路7200。timeline6、shutdown4、queued123、ModelSources等原身份复用不重刷。整体Goalactive/overallfalse/finalcandidate null。
