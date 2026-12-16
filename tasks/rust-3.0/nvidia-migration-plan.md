# NVIDIA 来源迁移与验收计划

日期：2026-11-29（America/Denver）。继续 tasks/rust-3.0/plan.md 与 UNVERIFIED.md 的完整 Rust 3.0 Goal。本计划不缩减原范围；保持 main 当前未提交工作、用户输入和历史证据，不提交/推送/发布，不删除未批准路径。

## 已核实接口与范围

Python 权威是 ReverieCli-py/reverie/nvidia.py 与 nvidia_profiles/，含 12 个模型的目录、逐模型思考选项/采样/输出上限、图片/视频能力和推理历史策略。初始调查时 Rust models/host/config 仅接入 standard 和 modelscope；本批已增加 NVIDIA 命名来源，不能把初始缺口继续写成当前状态。NVIDIA 与 ModelScope 共用配置锁/拆分 Provider 文件/备份/启用前旧会话固化合同，避免启用新来源改变旧会话。GUI/TUI 已接入来源和思考控件；通过的检查与未通过的 Electron 整体验收分别记录如下。

公开协议依据为 NVIDIA NIM 官方 Image, Audio, and Video Input 与 API Reference（2026-11-29 查询）：Chat Completions 混合 content 支持 image_url；video_url 为扩展，须模型及后端支持。此依据不认证 Python 内置目录中的托管模型仍公开可用。保存第一方目录和 profile 行为并分别报告本机协议、真实服务和模型质量。

## 实施与检查

1. **RED：来源与快照。** 为 NVIDIA public source、明确模型选择、无凭据/禁用、独立会话参数与密钥脱敏写行为测试，观察现有源码失败。旧会话不得跟随新默认，无效保存引用不得静默换模型。
2. **GREEN：命名来源。** 添加 Rust 第一方 NVIDIA 模块/固定目录；迁移 12 个 profile、思考选项、输出/上下文限制及凭据优先级。快照只保存模型和执行参数，连接与密钥从当前 Provider 配置解析。保留原 transport 合同对应的 endpoint 语义。
3. **配置和目录。** 对两个命名来源共用现有配置锁、拆分文件、备份和启用前固化实现，保持 ModelScope 既有回归。NVIDIA 实时模型目录绑定 URL/密钥摘要；刷新不跨来源、不覆盖并发修改、不把非文本模型当聊天模型。
4. **请求与媒体。** 逐 profile 生成实际请求；按消息视觉输入选择 Super VL 采样，保留要求的工具推理历史；图片和视频遵循模型显式能力、原有来源 ID/根/摘要和限额。ModelScope 视觉继续显式拒绝。先写聚焦失败用例再修改。
5. **管理入口。** selectModel/setProviderConfig/revealProviderSecret、自动审批的独立 reviewer、GUI/TUI 来源及思考控件接通；新旧会话不串配置，不返回凭据。聚焦测试覆盖 inline/split 配置、旧默认固化、workspace/global 及重新选择。
6. **真实构建和进程。** 锁定 Cargo 测试、fmt/Clippy、release；运行真实 Rust JSONL/HTTP/SQLite/重启的来源/工具/媒体检查，记录准确内核 SHA。执行受影响 UI/TUI 原生交互和构建；最终包身份单独认证。复用此前导出证据，不重复旧批次。
7. **证据与边界。** 更新 progress/plan/UNVERIFIED/云端提示。没有真实供应商、平台或模型质量证据的项目保持未验；不以夹具代替。完整产品 Goal 保持 active。

执行台账：.runtime/rust-3.0/full-continuation-20261129/progress.md。三个精确缓存路径已获批准；此前自动审批阻止助手删除，2026-11-30 只读检查确认 debug 已不在、两个 Python 构建目录仍在，空间已允许本机复验。checkpoint R0–R6 的提交前置仍未获得提交授权，先推进独立任务。

## 本批验收状态与下一步

以下为已保存日志／收据的读回，不是再次运行测试。release 为 `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`，SHA-256 `1f2402e212b0f65199e36c22b7b1e0a7c1b99a48b7a0ec4f1d8ec77844fd093e`；本次重新计算一致。UI dist build 为 `50f7524d703858d3`，由 `ReverieCli-ui/dist-electron/reverie-build.json` 核对；没有新实包，该身份不能由旧 ce7c 候选认证。

| 范围 | 已保存结果 | 证据（相对 `.runtime/rust-3.0/`） |
|---|---|---|
| Cargo workspace | 333 passed／3 ignored；fmt／Clippy／release 构建日志存在 | `full-continuation-20261129/nvidia-workspace-tests.log`、`nvidia-fmt-green.log`、`nvidia-clippy.log`、`nvidia-release-build.log` |
| Electron/UI 测试 | 660 passed／1 skipped；typecheck／core types／build 已保存 | `full-continuation-20261129/nvidia-ui-tests.log`、`nvidia-ui-typecheck.log`、`nvidia-ui-build.log` |
| NVIDIA release HTTP | 16 组／24 HTTP；12 profiles、工具／推理历史、图片／视频序列化、拒绝、密钥轮换及重启 | `full-continuation-20261129/nvidia-http/case-kBGiRp/report.json` |
| NVIDIA release ConPTY | 5 组；配置／凭据屏蔽、来源刷新、MiniMax xhigh／high、新旧会话隔离 | `full-continuation-20261129/nvidia-terminal-release/case-6GXHxZ/report.json` |
| ModelScope release 回归 | 12 组／40 HTTP；inline／split、固化／重启及失败路径 | `ms-release-retest/case-Pyys21/report.json` |
| release 全终端回归 | 19 组 | `nv-tui-release/case-akfCR1/report.json` |

2026-11-30 新的 Electron 原生复验已运行，区别于上表历史结果读回：`nv-electron-release/case-AKWCT7/report.json` 为 `passed:true`，6 组检查、3 次 HTTP（目录 GET 与 MiniMax xhigh／high 两次 POST），内核 SHA 与 UI build 均与本节身份相同。原生鼠标、文本、配置范围下拉与模型／思考控件覆盖了 12 卡片、环境变量名保存／密钥不落盘、来源限定刷新且不激活、当前会话选择不改变默认、显式工作区默认激活后的新会话继承与旧会话隔离；SQLite 两条用户消息各一次。`nvidia-settings.png`、`nvidia-defaults.png`、`nvidia-result.png` 已打开检查。功能通过不代表完整产品视觉通过：Settings 顶部未样式化的 AiOPanel 仍在，不在本次脚本修正中擅自重设计。

本轮失败仍保留：`case-TKAmy3` 已收到第一次 xhigh 回复，但脚本把“当前对话配置”误当“工作区默认配置”，在新会话断言失败；源码 `App.tsx` 的 `configurationSessionId` 和现有配置范围标签证实两者隔离。脚本现显式用原生下拉选择工作区默认，并保留相反方向的隔离断言，没有修改产品作用域。`case-4Fw962` 在重开设置后的默认通用页寻找模型标签失败，补上原生进入“模型与提供商”的导航后取得上述通过结果。

HTTP／终端的本机回环服务不认证厂商账户、线上可用性或模型质量；synthetic video 仅证明不透明序列化，不证明视频解码。ModelScope 视觉仍显式拒绝。

Electron run5／run6 的 `0xC0000005` 通过最小 datalist 实验定位：可见窗口正常、隐藏窗口崩溃；驱动改为 `windowsHide:false` 并等待生产窗口可见和焦点，保留原生鼠标／文本输入，不用 DOM 点击替代。run8 的输入、保存、刷新和选择已前进，但首次推理前 `git worktree add` 向上发现父仓库，实际报 `No space left on device`，HTTP 只有目录 GET，没有推理 POST，因此整体仍失败。保留 `nv-electron-release/case-luBhhE/` 和 `full-continuation-20261129/nvidia-electron-native-run5.log` 至 `run8.log`，不得改写为成功。

历史空间阻塞时，夹具增加独立 `git init`、仓库根断言及 64 MiB 空间预检后曾在预检退出 1；该失败保留。空间恢复后已按上述新收据完整实跑通过。后续产品源码或内核变化后，用以下入口复验：

```powershell
node scripts/verification/rust-electron-nvidia-smoke.mjs D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe .runtime/rust-3.0/nv-electron-release
```

每个新候选仍须取得完整 `report.passed`、两次推理 POST、SQLite 用户消息各一次、12 卡片／凭据脱敏／来源刷新／不隐式激活／新旧会话隔离，并打开截图检查后再核销。本轮未重建实包，未连接真实 NVIDIA 服务，未完成模型质量和完整 GUI 产品质量验收。长项目路径清洗／截断碰撞现已按维护者批准方案实现并通过长路径原生进程检查，详见 storage-collision-plan.md；下节补充新内核的 Electron 功能证据。完整 3.0 Goal 保持 active。

## 存储修复后的新内核复验（2026-11-30）

上节 1f2402e2 内核及其 333 项 workspace 结果保留为历史身份。存储／Windows 长路径修复后的 release SHA-256 为 `78d9e9bc412ae3bdb2b552bd7136005583b52c448fdb74567390eafeb381e2b5`；构建与默认 workspace 347 passed／3 ignored 及各来源／附件／终端原生复验见 storage-collision-plan.md，未把上节旧结果改写为新结果。

本节实际执行 `node scripts/verification/rust-electron-nvidia-smoke.mjs D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe .runtime/rust-3.0/storage-collision-20261130/long-path-final/electron-nvidia`，exit 0。证据根 `.runtime/rust-3.0/storage-collision-20261130` 下 `long-path-final/electron-nvidia/case-t63RfR/report.json` 通过 6 组／3 HTTP，配套 UI build 仍为 50f7524d703858d3；真实原生交互、两次推理参数、作用域隔离、旧会话与 SQLite 去重均通过。三张设置／默认范围／结果截图已打开检查，AiOPanel／配置范围仍未样式化，视觉问题没有核销。新读回收据为 `electron-new-kernel-readback-20261130.json`。

没有新实包、真实 NVIDIA 账户／服务质量或完整 GUI 产品质量验收，也未重跑已经记录的 UI 全套。全部历史失败与原始依赖保留；完整 Goal 继续 active，未删除、提交、推送或发布。


## Settings 布局修复后的本机复验（2026-11-30）

保持上节 release 内核，UI 更新为 `6503e6050b932035`。AiO／scope 移入现有设置滚动区并使用当前主题控件；旧布局 RED 与首次 GREEN 保留。完整 UI 660 passed／1 skipped、typecheck／build exit 0。最终强化动画结束及水平边界断言后实际执行 Electron 全流程，`settings-layout-20261130/settled/case-inEbC3/report.json` 通过 7 组／3 HTTP，默认及较小窗口截图已检查，scope 选择／两次推理／旧会话／SQLite 断言保持。详见 settings-layout-plan.md 及其读回收据。未重建实包；全部主题／AiO 长内容／真实厂商与完整质量矩阵仍待验。未删除、提交、推送、发布，完整 Goal active。

## Nemotron 3.5 Super VL 本机图片链路（2026-12-02）

同一 Windows 本机 release 与 UI build 的独立复核结果已封存于 `ReverieCli-rs/.runtime/rust-3.0/supervl-electron-20261202/`。NVIDIA 场景报告为 `passed=true`（9 检查、0 错误），标准模型附件回归为 `passed=true`（8 检查、0 错误）。被测 release `ReverieCli-rs/target/release/reverie.exe` SHA-256 `653a245d008a2bf678a86b784c3d653ce27c7b34072554c0234d5542e64af1c7`；UI dist build ID `11339a51cf70f3ee`。只读最终读回 `final-readback.json` 重新计算并匹配 release 哈希，绑定两份报告、5 个 loopback 请求、恢复收据和项目 SQLite 摘要。

5 次请求均为 `/nvidia/v1/chat/completions`、`nvidia/nemotron-3.5-super-vl-120b-a12b`、temperature 0.6、top_p 0.95。HTTP 证据中 13 个图像内容片段解码到原始输入与已有历史图片两个 SHA-256；原生文件选择导入的 PNG 与恢复任务所含原图摘要为 `f6d6acb2dcf66d4e1b6419962726cf72cb16371556bc7dbdfd4e66e2caee2b8c`。重启恢复从 4 增至 5 个 Provider 请求，任务状态 `completed`，增加 1 条用户消息；只读项目数据库 `integrity_check=ok`，包含 10 条消息与 5 条 task run。聚焦 Rust 测试 1 passed／0 failed／343 filtered；release 日志以 `Finished release profile` 结束。截图边界说明见该批 README：图片进入 composer 的截图可作导入证据；另一截图仍显示 composer 和先前内容，不单独证明最后任务完成。

这是实际 Windows Electron、Rust release、SQLite 和 loopback Provider 的协议／字节／恢复证据，不是真实 NVIDIA 服务请求，不能证明账户或额度可用、模型理解质量、物理键鼠、其他平台、DPI、最终正式包或完整 GUI 体验。未修改产品源码、冻结输入和历史失败证据；没有提交、推送、发布或删除。
