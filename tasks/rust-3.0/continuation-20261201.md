# Reverie CLI Rust 3.0 续接记录（2026-12-01）

总 Goal 继续保持 active。本记录只覆盖本次已核实的计时口径和当前工作树检查，不表示完整 3.0 或 Context Engine 质量／性能门槛通过。

## 已确认的基础检索性能判定口径

维护者确认以冻结的 16 条 basic 题按固定顺序组成的完整批次作为基础检索减半门槛的判定单位。冷启动与预热分别采集 30 个完整批次，分别计算批次总耗时的中位数和 p95，并与最终纯 Python 主基线的对应指标比较。逐题耗时保留作诊断，不单独决定该项门槛。计划已同步到 `plan.md`，原未验证项编号 4 保留，改为注明口径已确认、成绩仍未验证。

## 当前工作树验证

在 `G:\Reverie\Reverie-Cli\ReverieCli-rs` 对当前工作树运行：

- `cargo fmt --all -- --check`：通过。
- `$env:CARGO_TARGET_DIR='D:\Reverie-Cli-build\3.0-u1\target'; cargo test --locked -p reverie-core`：337 passed、3 ignored、0 failed。忽略项是需要 Node loopback OAuth 与可用系统凭据库的测试。
- `$env:CARGO_TARGET_DIR='D:\Reverie-Cli-build\3.0-u1\target'; cargo test --quiet --locked --workspace`：378 passed、3 ignored、0 failed；覆盖 workspace 的 CLI、Context、语言、lookup、migration、resources、core、platform 和 protocol 测试目标。
- `$env:CARGO_TARGET_DIR='D:\Reverie-Cli-build\3.0-u1\target'; cargo clippy --locked --workspace --all-targets`：退出码 0，无 Clippy lint。构建仍显示既有 ts-rs 无法解析 `deny_unknown_fields` 的警告。

以上是源码格式、单元／集成测试与静态 lint 证据，不替代实际 Rust Context Engine 冻结题集评测、发行包质量、语义 CPU p95、Electron 产品流程或四平台验收。本轮未构建或替换 release 产物。

## 冻结语料与磁盘边界

- 当前 C 盘隔离语料目录读回 1,588 个文件、42,841,997 字节；既有物化收据列明清单 SHA-256 `1a6dff14965e8f3a8a734f170aeb2cad55ad0d60a83f97d0be93be57892ef25e`，并记录逐文件 Git blob 与工作区哈希验证通过。本轮读回计数和收据，没有再次对 1,588 个文件逐个重算摘要。
- 本轮未在 G 盘重建或运行冻结语料测评；`G:\Reverie\Reverie-Cli\.runtime\phase0B\baseline` 和原 C 盘 worktree 对应 baseline 目录在本轮检查时均不存在。
- G 盘仍有获准删除的 `ReverieCli-rs\target\debug`，大小 1,868,675,356 字节（约 1.74 GiB）；进程检查未发现从该目录启动的进程。尝试删除该精确路径时，命令执行器两次拒绝递归删除命令，因此目录未删除，也未尝试替代通道。除本段记录外，本轮没有清理 `.runtime`、语料、收据、SQLite、媒体、虚拟磁盘或用户输入。

## 后续

按当前 Rust 源码与真实调用路径查明冻结题集 runner，并核对当前可运行 release 身份、冻结查询／语料／Python 基线摘要及机器条件。只有 runner 能对 Rust Context Engine 的真实返回原文评分时，才执行 48 题 × 30 次 Recall 和既定的 CPU 语义性能测量；nDCG@10 仅作观测。未核实的计时成绩仍列在 `UNVERIFIED.md`，不以单测、loopback、旧 Python 结果或缓存命中替代。

本轮没有提交、推送或发布。

## Context Engine 冻结质量／性能辅助批次（2026-12-01）

独立批次报告：`C:/Users/Raiden/.codex/worktrees/reverie-rust-3-0/Reverie-Cli/.runtime/rust-3.0/context-quality-assist-20261201-021100/README.md`；结构化结果、原始返回、命令与逐文件摘要均在同目录。该批验证冻结查询及三份基线的实际 SHA-256，release `8e91eb64cda5d71c131715b89964a589b4df64d6ba527afb5bd5e619041e3242` 绑定到当时保存的 G 盘未提交源码快照；真实 Context Engine 采集完成 48×30 次和 16 次预热，但没有获得正式 Recall 通过结论。

初始语料核对在 2026-12-01 09:13:08 UTC 通过，1,588 文件／42,841,997 字节；Defender 于 09:16:47 UTC 隔离其中 68,771 字节文件，正式冷态与质量运行均在隔离后。最终为 1,587 文件／42,773,226 字节。缺失相对路径、SHA-256、事件 1116/1117 与索引影响见 `corpus-quarantine-impact.json`；没有恢复文件、添加排除项或更改安全设置。该文件不是直接标注目标、153 条预期证据仍可在实际索引中表示，这不豁免完整冻结语料合同。

共享评分器首次处理原生返回时有 270 条因 `raw_lines` 终止换行与 Rust `join(LF)` 尾空行规则差异而被拒绝。维护者随后同意仅用现存 `numbered_lines` 规则诊断重算：逐一核验 300 个差异片段的冻结源 SHA-256 与精确行范围后，使用未修改的 evaluator 对 1,440 条真实采集记录重算。basic/hard Recall@10 为 0.5000/0.2734375，nDCG@10 为 0.4630069/0.2345569；48 题齐全，但该采集发生在冻结语料少 1 个文件之后，故仅作诊断，正式质量验收仍未验证。至少 94/130 条 required 证据在 30 次中从未进入最终 top-10，现有遥测不足以定位损失发生在哪个检索阶段。

16 题基础完整批次冷态／预热各 30 批，Rust/Python median 与 p95 比率为 0.3159/0.3068、0.3605/0.3589；Rust/Python 扫描集合分别为 1,462/1,460 与 1,454/1,451，warm 批次 23–30 有并行 CPU 负载，OS 文件系统缓存未控制，故严格可比性仍未验证。完整语义链外部负载下 CPU p95 为 4,534.7536 ms（门槛 2,000 ms）；硬件 CPU 为 Ryzen 5 5600X、推理实际使用 CPU、N=16、单查询并发已核实，受控空闲机结果未验证。产品 72 行及估算 12,000-token 约束通过本机检查，不等于完整质量通过。

后续最小动作：通过获准的安全处理获得完整受控语料，运行前后重新逐文件核验；由主会话裁定行尾适配契约且保留原 scorer 拒绝及原始返回，随后重采集真实 Rust 质量和受控性能。单独重新评分不能补足缺失语料。该批没有修改产品源码、共享评分器或冻结输入，也没有提交、推送或发布；完整 Rust 3.0 Goal 保持 active。

## Windows TUI split-marker boundary investigation (2026-12-01)

The independent child report is `C:/Users/Raiden/.codex/worktrees/reverie-rust-3-0/Reverie-Cli/.runtime/rust-3.0/tui-split-marker-20261201-124851/README.md`; structured results are in the adjacent `report.json`. Its direct system ConPTY C probe used synchronous `WriteFile` and captured raw `ReadConsoleW` UTF-16, reproducing loss of the already-written opening `ESC[20` before the console API returned. The probe does not pass through Rust, Node, a socket, or xterm. This narrows the observed path to host write through console API return; the responsible internal Windows component remains unknown. The executable probe SHA-256 is `2d8938d5087c3108fba374292f25b078e6bd859224727c9e84a36ff58650f70c`.

The bound release SHA-256 is `8e91eb64cda5d71c131715b89964a589b4df64d6ba527afb5bd5e619041e3242`. Its ordinary TUI smoke passed 19/19. The split-marker smoke still failed before explicit Enter; the focused actual-product run had 3 controls pass and 3 regressions fail. The report demonstrates a character-stream collision between split-marker input and legitimate literal `0~` text, so no lossless recovery rule has been established and no heuristic repair was made. The evidence manifest contains 605 files and 65,924,026 bytes; an independent read-only verification matched every file size and SHA-256. The report records no product source edits and no Rust rebuild or unit-test run in this batch.

第 42 项继续为 UNVERIFIED。Windows Terminal／classic conhost 的真实物理粘贴和 IME 行为仍待交互式宿主验证；不根据独立 C 探针推断具体 Windows 内部根因。

## Approved Rust debug-cache cleanup status (2026-12-01)

Re-resolved `G:/Reverie/Reverie-Cli/ReverieCli-rs/target/debug` to the exact approved child path under `G:/Reverie/Reverie-Cli/ReverieCli-rs`. Before the attempt it contained 1,868,675,356 bytes; G had 1,003,520 free bytes. No reparse points or Cargo/Rust/CLI process using that path were found. The execution layer rejected the recursive removal command before PowerShell ran; the target directory therefore remains and no cleanup was performed in this attempt. Do not claim space was reclaimed. The next minimum step is to run the already-approved removal through an execution route that accepts this exact scoped operation, then verify the path is absent and read back free space.

## Context Engine diagnostic rescore and current cache readback (2026-12-01)

The user-approved diagnostic rescore is preserved at `.runtime/rust-3.0/context-quality-terminal-blank-rescore-20261201-01/`. The generated-file manifest was re-read and all four listed file sizes and SHA-256 digests matched. The 300-row fragment audit had 0 invalid rows; the frozen evaluator SHA-256 matched the recorded identity, and `node --check rescore-terminal-blank.mjs` exited successfully. The report covers 1,440 unique actual calls across 48 complete queries and records formal acceptance as unverified.

The evaluator's numbered_lines parser removes one trailing split artifact after LF splitting. The diagnostic preserved the returned terminal empty source row only for fragments whose full source digest matched the frozen manifest and whose exact declared source range matched. This did not change the evaluator, labels, corpus manifest, captures, or thresholds. Recall@10 is basic 0.5000 and hard 0.2734375; nDCG@10 is 0.4630069 and 0.2345569 as an observation. Because the formal captures ran after one frozen source file was quarantined, these diagnostic values do not establish quality acceptance or the relative Python-baseline gate.

A later path check found that `G:/Reverie/Reverie-Cli/ReverieCli-rs/target` is a junction to `C:/Users/Raiden/.codex/worktrees/reverie-rust-3-0/Reverie-Cli/.runtime/rust-main-target`; the G and C debug paths resolved to the same directory file ID. The approved debug cache still contains 1,868,675,356 bytes and no Cargo, rustc, or CLI process was found using it. The exact C target removal attempt was rejected before PowerShell execution, so it remains present. Current drive readback was G: 16,096,051,200 bytes free and C: 407,950,589,952 bytes free; no cleanup effect is attributed to the changed readings.

## Approved Rust debug-cache cleanup follow-up (2026-12-01)

After the earlier execution-layer refusals, the user again explicitly approved deleting the resolved C: target. Immediately before deletion, the G: `ReverieCli-rs/target` junction still resolved to `C:/Users/Raiden/.codex/worktrees/reverie-rust-3-0/Reverie-Cli/.runtime/rust-main-target`; the exact `debug` child was not a reparse point, contained 3,988 files / 1,868,675,356 bytes, and no Cargo, rustc, or Reverie process executable was found under it. The approved target was removed; a subsequent existence check confirmed it is absent. Drive free-space readback after removal was C: 409,562,730,496 bytes and G: 16,091,369,472 bytes. The G: junction and all other paths remain untouched. This supersedes the earlier “target remains” cleanup status only for the later attempt; the earlier refusal remains part of the history.
