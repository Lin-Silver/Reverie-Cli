# Rust 3.0 附件、Electron 恢复与 AiO 续接证据（2026-11-29）

**2026-12-12 官方 Live2D/Cubism 范围修订：** 官方 Live2D/Cubism 已按用户决定从完整 3.0.0 移除（`REMOVED_BY_USER`），包括 Rust 内核/SDK/C ABI 接线、Native 渲染与运行库、官方插件、下载/导出、许可和发布验收。不再安排开发、分配负责人或把它列为发布阻塞；移除不等于验收通过。后台控制保持必需。Gamer 首发要求以后续[2026-12-13 范围决定](gamer-basic-release-scope-20261213.md)为准。详见[当前范围修订](live2d-scope-removal-20261212.md)；下文旧快照及原始结果保留，冲突的历史要求以本修订为准。

本记录的日期按 America/Denver 的 2026-11-29；实际检查跨至 2026-11-30 UTC。本批实现及本机验收已完成：附件来源绑定、Electron 排队纯附件恢复、真实 Windows Electron/Provider/SQLite、同源码重建候选与 AiO 原生桌面闭环均有当前来源收据。此前“历史图片快照/当前根重读二选一”的阻塞已由原文件与源码证据澄清，无需新增字节快照即可修复原始来源根绑定。本批 Goal 仅按上述范围关闭；完整 3.0 继续以 [主计划](plan.md) 和 [未验证清单](UNVERIFIED.md) 为准，尚未完成。

## 目标、来源与工作边界

- 根据维护者提供的 `1.txt`、`2.txt` 恢复 u1/u2 的不完整记录，并结合 u3 与源码核对。本轮不再要求维护者重述已有资料。
- 当前 Goal 是附件/多模态、纯附件排队恢复、项目根/执行根解析和 AiO 原生桌面闭环这一批次，不代表完整 3.0 产品验收。实际会话模式为 Default，未声称已切换 Plan 模式。
- 来源 HEAD：`8dd27a831dc426d9395e9a6e1ead8ab64ee7b022`，分支 `main`，包含接手前已有的未提交改动。未提交或推送；保留 `1.txt`、`2.txt`、Python 收尾资料及其他无关工作。
- 证据根：`.runtime/rust-3.0/continuation-20261129/`。下文相对报告路径均以此为根；旧报告不覆盖或改称通过。

## 已实现并验证的变更

1. Composer reference/copy 附件从项目根读取，首次 inline `@` 媒体从实际 run 执行根读取。host 为新 local_image/local_video marker 分配 UUID source_id；SQLite 的 local_attachment_sources 表保存 ID、原始根及完整 marker，与用户消息在 begin_run 同一事务提交。历史物化按可信数据库来源查根并严格匹配完整 marker，重启、fork/resume、软删除及完整 SQLite backup 后仍可解析原来源；未知/篡改 ID 或 marker 拒绝。没有保存媒体字节快照，原文件缺失或同长内容篡改仍拒绝，不回退新 run 的同名文件。缺少 source_id 的旧 marker 保留既有兼容行为，路径能力、类型、大小与 SHA-256 校验继续执行。
2. Rust `begin_run` 使用保存的 `raw_prompt` 比较排队原文，避免附件展开文本造成错误的身份不匹配；保留配置、run ID 和只启动一次的校验。
3. Electron 恢复接受字符串空 prompt 加非空附件数组，缺少 prompt、类型错误或无文本无附件的记录仍拒绝恢复。
4. Electron 恢复执行时将持久化原请求与运行元数据分开。重新注册队列使用原请求，执行使用恢复后的配置、会话与 run ID；未放松 Rust 的请求身份校验。
5. 桌面验证探针在生产隔离函数创建实际工作树后才准备双根图片夹具，避免误写上一任务的目录。组合 smoke 补充读取失败收据并将总报告标为失败，防止 app.quit 返回 0 或首阶段成功掩盖恢复失败；成功路径新增恢复请求两根历史图片摘要及重启前 SQLite 原始行不变断言。

来源实现位于 ReverieCli-rs/crates/core/src/session/local_media.rs、session.rs、host.rs、host/attachments.rs，专项回归位于 host/tests.rs。新增的 historical_visuals_keep_their_original_execution_root_after_restart 先因误读新根同名图片失败，证据 original-root-red.log；修复后的 3 个来源回归还覆盖 recorded_visual_sources_reject_forgery_missing_files_and_changed_bytes 与 recorded_visual_sources_survive_fork_resume_and_sqlite_backup。它们全部包含于下表当前 workspace 结果，没有修改文件缺失/篡改拒绝规则来取得通过。

Rust raw-prompt 回归的失败证据见 `queued-attachments-red.log`；Electron durable-request 回归修复前为 2 failed / 12 passed，见 `recovery-identity-red.log`。修复后的全量回归如下。

## 当前来源的验证结果

| 检查 | 结果 | 原始证据 |
|---|---|---|
| `cargo fmt --all -- --check` | 退出 0 | `source-root-fmt.log` |
| `cargo test --workspace --locked` | 310 passed，3 ignored，0 failed | `source-root-rust.log` |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 退出 0 | `source-root-clippy.log` |
| `cargo build --release --locked` | 退出 0 | `source-root-release.log` |
| `npm test` | 627 passed，1 skipped | `source-root-electron.log` |
| `npm run typecheck` | 退出 0；1300 translations / 85 templates | `source-root-typecheck.log` |
| `npm run build` | 退出 0；build ce7c1e39666c6dec | `source-root-ui-build.log` |
| electron-builder Windows unpacked | 退出 0；在 G 盘生成当前候选 | `source-root-package.log` |
| 四协议附件 SDK/Provider | 11 项 / 25 HTTP，通过 | `source-root-attachments/case-NgkbRW/report.json` |
| MCP 图片/音频投影 | 5 项 / 21 HTTP，通过 | `source-root-mcp-media/case-ouDXJm/report.json` |
| Windows Electron picker/Composer/双根/重启完整组合 | 整体 8 项通过、退出 0，总计 5 HTTP；历史行与原来源图片不变 | `sr-ea-retry/case-8rwxe2/report.json` |
| 重建 EXE 纯附件排队与三次进程启动 | 3 项通过；1 次 Provider 请求、1 条用户消息，原会话不复制 | `sr-package-recovery/case-7I4OQ2/report.json` |
| 重建 EXE GUI 发送/显示/停止与持久化 | 4 项通过 | `sr-package-gui/case-6LjAGy/report.json` |
| Rust AiO 原生窗口闭环 | 7 项 / 37 次回环模型请求，通过、退出 0 | `sr-aio/case-VykVtp/report.json` |
| 同内核 Computer Use 扩展检查 | 23 项通过、退出 0，含跨内核桌面互斥、取消与按键释放 | `sr-computer/case-e8UxQQ/report.json` |

Rust 命令针对 ReverieCli-rs/Cargo.toml，使用已有 D:/Reverie-Cli-build/3.0-u1/target；npm 命令在 ReverieCli-ui 执行。原始构建日志仍含 ts-rs 属性解析提示、测试 canvas 提示及 Vite chunk 大小警告，不将其隐藏或改称零警告。当前源码对应 310/627 结果，旧 307/627 与 7721 内核结果仅为历史。

SDK 多模态检查覆盖 OpenAI Chat/Responses、Anthropic、Gemini 的真实本地 HTTP、原文/CRLF、图片、fresh 配置与 pins、重启续接、同长内容篡改拒绝和轻量 SQLite 持久化。MCP 检查覆盖同轮图片/音频投影、工具顺序及后续轮不重放媒体；这些均不是外部厂商模型质量验收。

Electron 组合真实打开 Windows 原生文件选择器，导入项目外中文/emoji PNG，经实际 Composer、Rust、Provider 和 SQLite 核对。fresh 不继承源历史，源行保留；双根同相对路径的 HTTP 图像摘要分别为：

- 项目图片：`f6d6acb2dcf66d4e1b6419962726cf72cb16371556bc7dbdfd4e66e2caee2b8c`。
- 执行根图片：`3b30af8caba0b68d4eafdcae0c92391792702c80d420f68c7e3636dfb582c2f9`。

完整组合的进程 PID 为 19776、7816；排队 run 为 dd1665de-e1ed-4a27-a93b-a55593b5385e，session 为 3a8e1d90fd39487f92210050da83e1f7。重启前 4 HTTP、恢复后总计 5 HTTP，run 为 completed，纯附件用户消息仅 1 条；恢复请求包含上述两张历史图片的原摘要，所有重启前消息 payload/digest/ID/sequence 保持不变。

包内恢复使用真实 ReverieUI.exe、production renderer/preload/host、相邻 Rust 内核、回环 Provider 和 SQLite。进程 PID 为 14004、16012、8568；session 为 a933b5b25ef04702ab63acd5f66edd33，run 为 71e55c3f-45d9-4f8f-9a11-88df63e03e6e；第二次启动恢复，第三次确认没有重放，总计 1 次 Provider 请求及 1 条用户消息。已实际检查当前案例 recovered.png 和 GUI 的 packaged.png，附件、中文/emoji 回复与中立停止状态可见；WAIT 取消后 errorCount 为 0，部分输出及原草稿保留，无 typing 残留。

## AiO 验收范围

真实 Win32 前台窗口的 Unicode 标题、PID、HWND、进程名、bounds 和 idle 元数据与夹具一致，事件 ID 由宿主生成且不接受伪造。PID/进程过滤、disabled/paused/proactive-off 抑制观察均通过。

回环模型先作无工具判断，再创建持久主角色任务；原生工具实际输入中文/emoji、读回、单次计数并保存精确字节。取消实际运行中的 native wait 后，同批后续写入没有启动，原编辑器、计数及保存文件不变。worker 的 catalog 和直接伪造主角色调用均拒绝桌面工具；Gamer 任务拒绝且不入队；bridge 重启后任务、单条原文和真实结果保留。

当前 sr-computer/case-e8UxQQ 检查以两个实际 Rust kernel 进程验证桌面串行占用及取消 owner 后恢复；还检查截图输入、遮挡/过期拒绝、OS Escape 和组合键释放。实际命令为 node scripts/verification/rust-computer-use-smoke.mjs D:/Reverie-Cli-build/3.0-u1/target/release/reverie.exe .runtime/rust-3.0/continuation-20261129/sr-computer --physical，原始日志 sr-computer.log，退出 0。这里的 --physical 是脚本选项，不表示真人按键、四档实际 DPI 或物理多屏已验收。

原 AiO 前台失败和 `case-l0ueqV` 的时间戳断言失败保留；本次没有放宽焦点、安全锁或时间戳断言。一次通过不证明不存在间歇性焦点/时钟问题，也不替代完整 Electron 主动调度或 7200 秒稳定性门槛。

## 重建候选身份

- 当前构建及实际 GUI 验证目录：G:\Reverie\Reverie-Cli\.runtime\rust-3.0\continuation-20261129\candidate-ce7c1e39666c6dec\win-unpacked。
- UI build：ce7c1e39666c6dec；重新计算构建摘要一致，asar 中 107 个 UI/main/preload/trust 构建输入及单独的 dist-electron/reverie-build.json 逐字节一致。
- ReverieUI.exe SHA-256：2c05ec7d726cccf1f8ea414a039149dc6417bb763f18ec6ce4c08032143171ba。
- app.asar SHA-256：60e113d6444f745e5082a5fe40282828ca5e1c97c29365db1c05902bf0e4c1d4。
- 内核 52,839,424 字节，SHA-256：0c8710b3d8e19843337d73dfbc3d1df6640a02f531673dba6acf2176028eff47。
- release、UI 暂存及当前 G 盘包内核一致，可信内核清单包含该摘要；--kernel-info 为 Rust / win32 / x64 / 3.0.0-dev / sdk-bridge.v1，Context Engine 为可用的 in-process Rust。
- 完整身份收据：source-root-candidate-identity.json；来源清单 source-root-build-source.json 的 536 个源码摘要及 1.txt/2.txt 全部未漂移。electron-builder 只去掉 package.json 的 scripts、devDependencies、build，其他字段一致。
- 身份辅助脚本 verify-source-root-candidate.mjs 按 Windows 原生分隔符提取 asar，构建 hash 仍用 /；精确核对 689 个已暂存文件。打包仅省略 builtin_skills\reverse-skill\upstream\skills\pentest-tools\src-hunter\references\.gitkeep，已断言该精确路径及大小 0；它是空打包占位，不是 Defender 缺失文件。689 包括内核与安全暂存资源，不是完整技能/组件数量。

旧 D 盘 EXE 的 GPU 子进程启动失败保留，本轮直接在 G 盘生成新候选并实际启动；不据此声称 D 盘问题已修复。候选仍缺少 Defender 阻止的单份旧技能参考文件，没有读取、恢复或复制它；full_asset_set_verified 为 false。旧 948 项描述属于先前候选/枚举口径，不作为当前 689 个文件逐字节核对的依据。这是解包开发候选，不是安装包、正式 Release 或完整资产验收。

## 历史失败与诊断修正

旧 7721 内核的组合 smoke 第二进程当时越过请求身份校验，但在重物化历史媒体时返回 The system cannot find the file specified. (os error 2)。双根图片夹具只放入上一轮实际 execution worktree，且 .reverie/ 被忽略；新 run 工作树没有该文件。当时 workspace_root: execution 被按当前执行根解析，历史 marker 未绑定首次来源，造成误读新根。原文件仍在旧根，故后续修复原始来源绑定即可，无需先决定媒体字节快照。

证据为 `electron-attachments/case-Rmhw7o/failure.json`、`electron-recovery.log`、`restart-queued.json` 和 SQLite。此前 `case-USwAia` 的请求身份失败也保留。`case-Rmhw7o/report.json` 的 `passed:true` 仅来自旧探针的首阶段，**不能作为整个组合 smoke 通过证据**。

修订失败收据与总报告处理后，已实际重跑同一组合命令，得到新案例 `electron-attachments/case-9QcEkv/`：首阶段仍完成 6 项检查及 4 次 Provider 请求，第二进程恢复仍因历史媒体缺失报 `os error 2`；本次父脚本正确退出 1，`failure.json` 和总 `report.json` 均为 `passed:false`，没有生成成功恢复收据。原始输出见 `electron-aggregate-receipt-verification.log`。排队 run 为 `475d80c5-906b-42b5-a089-11d6163dc613`，session 为 `d3793d939b924cd4a49dec344a749e58`，首进程 PID 为 3396。已读回两个失败报告和排队记录，并重新核对 release 内核 SHA-256 仍为上述 7721 摘要；这验证了总失败报告修复，没有解决历史媒体语义。

后续对该失败案例执行了只读 SQLite 事务审核：`PRAGMA integrity_check` 返回 `ok`，原 session ID 只有 1 个会话，消息共 7 条且 ID 唯一；用户消息由排队前 3 条增加为 4 条，最后一条 `raw_prompt` 为空，没有追加成功助手回复。对应 run 只有 1 条，状态为 `failed`、revision 为 3；原 prompt 和所有排队附件字段均保留。`SessionStore::begin_run` 会按现有存储契约将 request 更新为带 `_native_started:true`、已核验 SHA-256 和运行元数据的启动请求，因此不以启动后的 request 全文等于排队原 JSON 为断言。审核收据为 `electron-attachments/case-9QcEkv/failed-recovery-sqlite-audit.json`。这项检查不证明失败案例已成功交付 Provider，也不代替成功路径的三进程恢复证据。

先前曾把该问题写成“等待维护者选择保存首次字节或当前根严格重读”，并标记批次 blocked；这是不完整诊断，现已由原文件和源码证据纠正。当前可信来源绑定不改变原文件缺失/篡改拒绝规则，也不跳过失败历史；新独立组合 8 项收据证明恢复，原失败报告不修改。

来源修复后的第一次组合 source-root-electron-attachments/case-FohcaQ 停在 renderer“正在连接 Reverie 内核”，24 秒初始化窗口超时，checks 为空且尚未进入附件断言；desktop.log 只有退出时 Application is closing。原 source-root-electron-attachments.log、failure.json/png 和 electron-full.log 保留。打包结束后相同脚本在新目录 sr-ea-retry/case-8rwxe2 通过，未修改产品代码或放宽超时/断言；初始化失败原因仍未确定，不宣称并发负载或产品缺陷已定因。

## 本批关闭与后续开发顺序

本批依赖顺序已完成：来源失败回归→可信 SQLite 来源绑定→310/627 回归→11 项附件及 5 项 MCP HTTP→8 项 Electron 完整组合→同来源重建候选→3 项包内恢复/4 项 GUI→7 项 AiO/23 项 Computer Use。桌面 GUI/原生输入 smoke 串行执行；后续只做文档与来源/身份核对，没有再改产品源码。最终差异、输入保留及来源核对记录见 closeout-verification.json；本批未提交、推送或发布。

全树 git diff --check 另有接手前 tasks/rust-3.0/continuation-20261128.md 的 EOF 多余空行；该文件本轮未修改，不为通过检查而清理无关改动。本批涉及的文档末尾空行已处理，其余工作树的差异检查单独核对并在关闭收据中记录，不将全树检查改称全部通过。

后续规划及每步完成检查已写入主计划“后续开发规划与检查”：

1. 核销第一方缺口，先确认 NVIDIA 图片/视频、ModelScope 视觉、磁盘 rollback 与 GUI 导出的真实入口及语义，再实施聚焦回归和 Provider/文件/SQLite/重启链路。
2. 完成 Electron AiO 主动调度与真实模型行动，检查观察→判断→持久主角色→受限行动→可见结果及取消/重启，区别当前受控回环证据。
3. 完成 Context Engine CPU/可选 GPU、记忆和独立资源；四市场及全部组件、真实 MCP/OAuth、Gamer 四示范和原生 Cubism，逐项保留许可、安装、更新与失败回退验收。
4. 按原安排补齐四平台原生包、四档真实 DPI/多屏、7200 秒及完整质量/性能验收；延期项不因本批完成而取消。正式安装包/完整资源/发行须另有来源、资产和 workflow 收据以及发布授权。

NVIDIA 图片/视频尚未迁移，ModelScope 视觉仍明确拒绝。外部 Provider/账户、真人键盘、实际 DPI、多平台、安装包、完整资源和 AiO 长期稳定性均不在本轮通过声明中。
