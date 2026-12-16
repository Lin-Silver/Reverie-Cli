# Reverie CLI 3.0 续接记录：技能目录预算与 ModelScope 视觉（2026-11-30）

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制保持必需。Gamer 首发要求以后续[2026-12-13 范围决定](gamer-basic-release-scope-20261213.md)为准。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

本轮目标是继续保持总 Goal active，完成已确认的 ModelScope 输入策略，并把 Rust release 的技能目录预算、Motion 技能和多协议附件行为跑在同一份新二进制上。策略固定为：只有 ModelScope 目录行 `vision=true` 的模型接收图片；视频继续拒绝；真实供应商、模型质量和其他平台不由本地回环夹具代替。

## 已实施

- `ReverieCli-rs/crates/core/src/skills.rs` 将隐式技能目录限制为 8192 字符，先压缩描述，再按相关度和 Built-in/App/User/Workspace 轮转，显式请求超预算直接拒绝；目录被截断时提示使用 `skill_lookup`。
- `scripts/verification/rust-skills-smoke.mjs` 增加 User/Workspace Motion 夹具和超限夹具，保留注册包、哈希、许可证、路径边界、审批和审计检查。
- ModelScope runtime 明确输出 `model_source=modelscope`、`supports_vision` 和 `vision_modalities=["image"]`，附件层据此拒绝非视觉模型图片并拒绝所有视频。

## 新 release 验证

共同二进制：`D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe`

- SHA-256：`5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a`
- `cargo fmt --all -- --check`：通过。
- `cargo test --locked --workspace`：通过，Rust workspace 340 个 core 测试中 337 passed/3 ignored，其他 crate 与集成测试均通过；保留既有 ts-rs `deny_unknown_fields` 解析警告。
- `cargo clippy --locked --workspace --all-targets`：退出码 0，无 Clippy lint；保留既有 ts-rs 警告。
- `cargo build --locked --workspace --release`：退出码 0。
- `rust-skills-smoke.mjs`：17 checks 通过，报告为 `.runtime/rust-3.0/skills-smoke-20261130-retry/case-KThgxI/report.json`；覆盖 8182 字符目录、37/60 路径轮转、Motion 30 个审查文件、实际 Chromium 预览 8 帧、reduced motion、导出、严格审批和审计。第一次使用系统 Chrome 路径的失败夹具保留，重试使用实际启动的 Playwright Chromium，未放宽断言。
- `rust-attachments-smoke.mjs`：14 checks、26 HTTP 通过，报告为 `.runtime/rust-3.0/attachments-smoke-20261130/case-jPDnY7/report.json`；覆盖 OpenAI Chat/Responses、Anthropic、Gemini、ModelScope 图片、fresh/resume、取消/重启、同长篡改拒绝、无视觉模型图片拒绝和视频拒绝。
- `rust-modelscope-smoke.mjs`：12 checks、40 HTTP 通过，报告为 `.runtime/rust-3.0/modelscope-20261130-release/case-WUX7sQ/report.json`；覆盖 global/workspace/AiO 隔离、旧会话固化、备份/修订/幂等、库存刷新/失败回退、四类模型 wire 参数和重启。
- 三个 Node 验证脚本 `node --check` 通过；本轮变更 `git diff --check` 通过。

## 后续有序计划

1. 继续核销第一方迁移缺口：NVIDIA 视频/图片实际入口、磁盘 checkpoint rollback、当前 UI 导出和会话完整生命周期；每项先加失败回归，再跑 release/文件/SQLite/重启闭环。
2. 在真实可用凭据和用户授权条件下，单独验证 ModelScope 真实服务的图片编解码、错误语义、计费和模型质量；不能把本轮回环 HTTP 报告改写为线上通过。
3. 接通完整 Electron AiO 主动调度与真实模型行动链，区分当前回环夹具和真实模型证据，保留取消、桌面占用、worker/Gamer 权限和重启门槛。
4. 继续 Context Engine CPU/可选 GPU、四市场/扩展、Gamer 示例、Cubism、四平台原生包、真实 DPI/多屏、7200 秒稳定性、完整资源和正式安装器；每项完成后更新 `plan.md` 与 `UNVERIFIED.md`。
5. 在所有源码和候选包证据收齐且获得明确授权前，不提交、不推送、不发布；总 Goal 继续 active。


## 晚间增量：Context Engine 与空间回收

使用同一 Windows release（SHA-256 5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a）重跑既有 Context 验收脚本：基础 CLI/SDK 22 项、linked worktree 15 项、语义资源监听/取消/暂停/重启 6 项、context_management/别名/检查点/Strict 流程 9 项均通过。完整报告在 .runtime/rust-3.0/context-rerun-20261130/ 下的 basic/case-ysiE8y/report.json、linked/case-jvsrJC/report.json、watch/case-xX4moe/report.json 和 management/case-TSXhWI/report.json。监听首轮安装资源因磁盘耗尽报 os error 112，失败收据保留；在获准空间回收后，相同二进制和语义包重跑通过。

空间盘点读回 .runtime/rust-3.0/target/debug 已不存在；经先前批准移除 ReverieCli-py/build/venv（342,733,804 bytes）和 ReverieCli-py/build/lib（19,954,168 bytes）。清理前 G 盘可用 382,550,016 bytes，清理后 787,730,432 bytes；未触及 .runtime 中任何验收数据、SQLite、语义模型、媒体或虚拟磁盘，也未改 1.txt/2.txt。后续仍需处理真实模型质量、冻结 Context 题集、网络文件系统/并发故障、GUI/TUI 与扩展完整矩阵、四平台/正式实包、DPI/多屏、7200 秒稳定性及产品发布守卫。磁盘 checkpoint rollback 因计划中的提交依赖和当前未授权提交仍先保留。完整 Goal active。

## 插件失败摘要与技术详情续接（2026-11-30）

继续上一条已验证的取消状态 UI 切片，补完拒绝／插件失败仍直接把内核英文原文播报给用户的问题；只改变错误呈现，不改插件控制器、Rust 协议或审批行为。`PluginsView` 对普通失败显示中英文本地化摘要，原始 `c.error` 放入默认折叠的 `<details>`；`role="alert"` 只加在摘要上。已知成功取消保持 status，拒绝和未知取消保持 alert。聚焦回归以旧 DOM 的 alert 边界先 RED（2 项），修复后 40 passed；随后完整 UI 为 696 passed／1 skipped（82 passed／1 skipped files）。`npm run typecheck`（1311 翻译键／86 模板）、指定 D 盘 release target 的 `npm run check:core-types` 和本切片 `git diff --check` 均 exit 0。

当前源码在 `.runtime/rust-3.0/plugin-errors-ui-20261130/ui` 编为新的 Electron main 与 renderer，build ID `5658320504049cda`；未覆盖项目原来的 `dist`、`dist-electron`，复用已安装依赖的目录联接。新构建以 Rust release `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe` 执行，SHA-256 `5b6beab8d2c13adc103580d3c2c854007f63352a2d6752e10781e2ea23cdce4a`。真实 Electron 验收 `.runtime/rust-3.0/plugin-errors-ui-20261130/runtime-short-sqlite2/case-tRX0EK/report.json` 显示 zh-CN 与 en-US 的四个 Electron 阶段全部 exit 0。实际 Rust 拒绝响应精确匹配；验证了折叠摘要、原始 IPC 错误展开、原生鼠标点击／键盘更正／重试、锁占用期间正常取消与注册字节不变、窄窗无横向溢出和冷启动候选状态。八个应用数据库 integrity 均为 ok，`messages` 与 `task_runs` 为零，控制台没有错误；中英文的折叠、展开、窄窗、取消和重启截图已经查看。

保留首轮两类验收 harness 问题：隐藏进程创建了应用但在 UIA 视角不可见，改用先前成功验证所用的 Electron 可见启动设置后未放宽窗口断言；Windows 对深层项目 SQLite 备份路径只读打开失败，通过同目录内短路径只读副本和 immutable URI 执行同一完整检查，原始数据库未改。相应失败在 `runtime-first`、`runtime-visible` 目录内保留。此增量只核销第 79 项中的插件失败摘要呈现；未声称扩展完整矩阵、Electron 安装包、其他平台或 GUI 总体质量完成。没有删除、暂存、提交、推送或发布；总 Goal 仍 active。

## TUI 分块括号粘贴标记 A/B（2026-11-30）

继续验证第 42 项。工作树最终保留 `ReadConsoleW` 产品路径；`ReadConsoleInputW` 仅用于 D 盘 debug 对照，之后已恢复 `ReadConsoleW`，没有更改粘贴解析策略。两种路径使用同一 `scripts/verification/rust-tui-smoke.mjs` 和 `REVERIE_TUI_SPLIT_HOST_MARKERS=1` 场景；注意两次二进制分别是 debug 与 release，因此不是完全隔离编译模式差异的严格 A/B。

- 恢复后 release SHA-256 为 `ECA8BDF8D18D32F468B0F529BF2EF253EC135E3CF21B448EB987AF39B5A4D7B6`。`cargo fmt --all -- --check` 通过；`cargo test --locked -p reverie-cli` 为 9 passed／0 failed；`cargo build --locked --workspace --release` 退出码 0。构建保留既有 ts-rs serde 属性警告。
- 新 release 常规 TUI 验收 19 项通过，报告 `.runtime/rust-3.0/tui-smoke-readconsolew-final-20261130/case-9Ab33Z/report.json`。同一 release 的分块标记探针在显式 Enter 前提交了第二条 prompt `0~PASTED_中文😀`，失败报告 `.runtime/rust-3.0/tui-split-marker-readconsolew-final-20261130/case-WwWbar/failure.json`。
- `ReadConsoleInputW` debug 对照 SHA-256 为 `D4B1BB5BFDB686E37ED1ABBC9E646921F674EFA903BEC7A181B580835DC7362A`，同样提前提交 `0~PASTED_中文😀`；报告 `.runtime/rust-3.0/tui-split-marker-input-record-20261130/case-uuOiR5/failure.json`。
- 之前的 ESC marker 跟踪文件 `.runtime/rust-3.0/tui-split-marker-20261130/console-sequences-v2.txt` 只含完整 bracketed-paste 标记的数值序列。Rust parser 的分块 VT 字节单测通过。综合证据缩小了排查范围，但没有完全观测到每个 Win32/ConPTY 调用边界，因此不声称已精确定位到内部组件；应用层没有安全的通用办法推测并剥除合法的 `0~` 文本。

下一步对照 Microsoft 公布的 ConPTY/Console 输入契约，并审查当前 Windows 输入调用链，寻找能够直接观察读取 API 原始返回数据的最小诊断或无损修复。如果没有可靠方案，继续保留该限制和失败收据，不降低验收断言。总 Goal 仍 active；没有提交、推送或发布。

## TUI 原始读取边界与续查（2026-12-01）

- 读回 debug 诊断构建的原始记录 `.runtime/rust-3.0/tui-readconsole-raw-trace-20261130/raw-read.txt`，SHA-256 为 `A708ACC3F828AD8896463AC659C8CAF95FCC1763591EAB3637266EE4F4FD263E`。第一行是完整粘贴，`ReadConsoleW` 返回值包含完整的 `ESC[200~` 和 `ESC[201~`；第二行是延迟分块，返回 UTF-16 从 `0030 007E`（`0~`）开始并含正文与 CRLF，但没有 ESC。原 release 的提前提交失败记录仍在 `.runtime/rust-3.0/tui-split-marker-readconsolew-final-20261130/case-WwWbar/failure.json`。
- 读取 `node-pty@1.1.0` 的实际工作树实现：`scripts/verification/rust-tui-smoke.mjs` 分开调用 `terminal.write('\x1b[20')` 与 `terminal.write('0~…')`；`src/terminal.ts` 将非流控内容交给具体实现，`src/windowsTerminal.ts` 经 `inSocket.write(data)` 写入，`src/windowsPtyAgent.ts` 把该 socket 绑定到 `term.conin`。这说明测试注入方式和包装调用链；没有在 ConPTY 内部 pipe 或 Windows Console 解析器中观测字节，故不能定位更深层责任组件。
- 当前 `ReverieCli-rs/crates/cli/src/terminal/input_events/windows.rs` 保留的是既有 `ReadConsoleW` 路径，没有 `REVERIE_TUI_RAW_INPUT_TRACE` 临时诊断钩子；本轮没有改 TUI 产品代码，也没有更改 split 断言或既有证据。
- 可安全继续的验证是用隔离探针改变两次写入的间隔，比较 `ReadFile` 与 `ReadConsoleW` 返回值，并尝试真实交互终端主机的人工粘贴。任何产品修复都须证明完整 marker 识别，同时证明字面 `0~` 输入不会被删除；若 API 返回前已丢失且无可区分的来源标记，继续记为平台/host 边界限制，不推测或篡改用户文本。Microsoft 文档：[ReadConsole](https://learn.microsoft.com/en-us/windows/console/readconsole)、[GetConsoleMode](https://learn.microsoft.com/en-us/windows/console/getconsolemode)、[CreatePseudoConsole](https://learn.microsoft.com/en-us/windows/console/createpseudoconsole)。

## 2026-12-01 当前构建复验

- `cargo fmt --all -- --check`、`cargo test --locked -p reverie-cli`（9 passed）和 `cargo build --locked --workspace --release` 均退出 0；保留既有 ts-rs `deny_unknown_fields` 解析警告。
- 当前 release `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe` SHA-256 `8E91EB64CDA5D71C131715B89964A589B4DF64D6BA527AFB5BD5E619041E3242`。同一二进制的标准 TUI 19 项通过，收据 `.runtime/rust-3.0/tui-smoke-current-20261201/case-rfVup4/report.json`；开启 `REVERIE_TUI_SPLIT_HOST_MARKERS=1` 后，第 6 项再次在显式 Enter 前提交 `0~PASTED_中文😀`，失败收据 `.runtime/rust-3.0/tui-split-current-20261201/case-j4iYqa/failure.json`。因此当前构建仍复现既有边界，常规 TUI 基线保持通过。
- 本轮只更新验收记录，没有改 TUI 产品代码、没有保留诊断钩子、没有降低断言，也没有删除证据或清理其他工作树改动；未暂存、提交、推送或发布。总 Goal 保持 active。

## TUI 分块标记写入间隔与 ReadFile 对照（2026-12-01）

- 当前 release `D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe` SHA-256 `8E91EB64CDA5D71C131715B89964A589B4DF64D6BA527AFB5BD5E619041E3242`：标准 TUI 19/19 通过，`.runtime/rust-3.0/tui-smoke-current-20261201/case-rfVup4/report.json`。隔离副本验证脚本分别以 0、1、5、20、50、100 ms 间隔写入拆开的 host marker；六组均断言失败 `Fragmented CRLF paste submitted before Enter`（`2 !== 1`），提前提交内容 `0~PASTED_中文😀`。报告见 `.runtime/rust-3.0/tui-split-probe-20261201/d0/case-eUQ3O0/failure.json`、`d1/case-To9bvQ/failure.json`、`d5/case-OgZs4t/failure.json`、`d20/case-cwqehL/failure.json`、`d50/case-w9XCjO/failure.json` 和 `d100/case-M2TItU/failure.json`。只分块正文／CRLF、不拆 ESC marker 的 0、20、100 ms 对照分别为 19/19 通过，报告见同目录 `body-d0/case-XgRRR8/report.json`、`body-d20/case-5RnaGK/report.json`、`body-d100/case-HAZIrD/report.json`。
- 独立 MinGW `ReadFile` 探针执行文件 `.runtime/rust-3.0/tui-readfile-probe-20261201/readfile_probe.exe` SHA-256 `CFB7E9A1AB1C28FB5EF9EF76037B4C0D01B656C3AACF8009885D40413A674600`；12 组原始字节摘要在 `.runtime/rust-3.0/tui-readfile-probe-20261201/report.json`，SHA-256 `62E354893F99F7BD56DB0EB24B397EE98B9FC52A4084A5B118AE395B77D6ED14`。6 组 one-shot 数据以 `1b5b3230307e`（`ESC[200~`）开头、以 `1b5b3230317e`（`ESC[201~`）结尾；6 组 split-marker 数据均以 `307e`（`0~`）开头、以 `7e`（`~`）结尾，ESC marker 不在读回数据中。此程序输出把 CJK／Emoji 转成 `?`，故只证明探针中的 marker 边界，不证明 Unicode 内容保真。诊断目录没有保存运行器 console 输出的日志文件。
- 这证明写入间隔变化未改变该注入／读取路径下的结果，不能据此判定 ConPTY 内部具体组件，也不能外推到真实交互终端。第 42 项仍未解决；不改产品代码、不启用 `0~` 启发式剥除、不降低验收断言。剩余下一步是人工真实交互终端粘贴或更低层只读边界观测。
