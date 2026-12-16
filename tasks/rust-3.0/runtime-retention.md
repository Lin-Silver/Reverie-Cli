# .runtime 保留与清理边界

> 文档导航修订（2026-12-12）：[主计划、专项合同与历史证据入口](README.md)统一说明各文档职责。下文旧‘当前’、接口数、原件路径和保留要求均属于各自日期；2026-12-11 部分原件已按单独授权退役。历史通过、授权和仍在运行的描述不能推定为今天状态；当前验收须绑定实际候选。官方 Cubism 已移除的决定优先于旧要求。

## 2026-11-30 扩展取消最终候选续验

- 保留 `.runtime/rust-3.0/plugin-cancellation-20261130` 全部 RED／GREEN、mutation 与夹具错误、两个旧 EXE（abf530d9、3996f144）、原生 lock-holder／replacement-reader 源码与二进制、原始包、配置、SQLite、事件、终端输出、十张最终截图、1166 项构建摘要、完整构建和五组 runtime 收据、作者自审及 final-readback.json。最终 1b367145 的通过不覆盖历史失败，不能只留 report。
- 九入口写锁取消和原子替换重试取消的最终 driver 通过；回退完整父 driver 也以同一 EXE 正常退出。production UI dist 未改，不是新实包；G 盘正式打包空间前置仍开放。
- approved-cleanup-inventory.json 只读盘点：已批准 debug 目录不存在，Python build/venv 342,733,804 bytes／18,370 文件，build/lib 19,954,168 bytes／967 文件；无重解析链接或已识别的使用进程。删除调用在 CreateProcess 前被自动审批以 blocked by policy 拒绝，未执行删除，approved-cleanup-blocked.json 读回两目录仍在。没有换工具绕过；不将任何空间快照差额称为回收收益。
- 原 VM／模型／历史证据、用户输入和 D 盘 target 的保留边界不变。此前 VM Junction 目标缺失的现场发现仍有效，不以本次通过修复或改写。

2026-11-30 现场核查：项目根 `G:\Reverie\Reverie-Cli\.runtime` 仍存在，`git ls-files -- .runtime` 无输出，不能依靠 Git 恢复这里的内容。本次只读核查，没有执行删除。整删会丢失当前与历史验收资料，不能视为普通缓存清理。

## 当前需要保留

- `.runtime\rust-3.0`：原生及 Electron 验收日志、报告、截图、实际 SQLite、项目／来源配置、原始附件媒体、测试夹具、失败样本和旧候选；包括 `full-continuation-20261129\progress.md` 和 `storage-collision-20261130`。只留下 report JSON 无法复验依赖原文件的检查。
- `.runtime\python-2.5.5-closeout`：2.5.5 发布与未完成验收的历史证据，以及可继续验收的虚拟机环境。Rust 迁移没有授权删除这些资料。
- `.runtime\python-2.5.5-closeout\windows-final-active\vm-offline\acceptance.vmdk`：现场大小 31,773,425,664 bytes（约 29.6 GiB），与同目录 `.vmx`、`.nvram`、`.vmxf` 等配套资料一起保留。它是虚拟机磁盘，不能通过重新编译项目重建其现有状态。
- `.runtime\python-2.5.5-closeout\windows-clean-vm`：Junction，指向 `D:\Reverie-Cli-closeout-artifacts-20261121-01a1fd01\windows-clean-vm`；不要递归清理它的外部目标。
- 项目根用户输入 `1.txt`、`2.txt`、源码、参考树和 `D:\Reverie-Cli-build\3.0-u1\target` 均不在本次清理范围内。

## 已有的精确清理授权

| 路径（均相对项目根） | 2026-11-30 核查 | 删除后影响 |
| --- | --- | --- |
| `.runtime\rust-3.0\target\debug` | 已不存在 | 后续使用该 G 盘 target 需重新编译 |
| `ReverieCli-py\build\venv` | 仍存在 | Python 打包虚拟环境需重建 |
| `ReverieCli-py\build\lib` | 仍存在 | Python 构建副本需重新生成 |

此前助手删除操作被自动审批以 `blocked by policy` 拒绝，不能宣称助手已回收这些空间。授权不扩展到其父目录、其他缓存、证据或虚拟机；若需要进一步回收空间，先逐项列出绝对路径、占用和重建／证据损失后果，取得维护者批准。没有完整副本且未经批准前，先完整保留上述两个 `.runtime` 顶层目录。

空间是带时间的快照：2026-11-30 02:28:55 -07:00，G 可用 1,336,819,712 bytes，D 可用 10,550,943,744 bytes。先前 G 的 8,714,387,456 bytes 不再是最新值；不得把快照差额当作本轮清理收益。

## 2026-11-30 桌面／解包续验后读回

- `.runtime` 及上述两个主要子目录仍存在；Git 跟踪文件仍为 0。VMDK 仍为 31,773,425,664 bytes，Junction 目标未变；本轮未删除任何文件。
- 新增证据保留在 `.runtime\rust-3.0\context-ignore-watch-20261130`：Electron、独立解包候选 `package-followthrough-final\candidate-6a4b0f98dee27e36\win-unpacked`、包内 GUI／附件跨进程恢复的原始媒体、SQLite、截图、日志和失败探针，以及 `desktop-package-readback.json`。不要仅保留成功报告，或用新收据覆盖原 `final-evidence-receipt.json`。
- `desktop-package-readback.json` 的空间快照为 G 可用 614,670,336 bytes、D 可用 10,080,755,712 bytes；不代表执行过清理。独立解包已结束且没有候选残留进程，正式 Windows build 的 8 GiB 前置仍未满足。进一步清理或迁移仍需逐项批准，完整 Goal 保持 active。

## 2026-11-30 本次问答与租约续验读回

- 本次只读核查确认 `.runtime` 下仍为 `python-2.5.5-closeout`、`rust-3.0` 两个目录；29.6 GiB 的 VMDK 和指向 D 盘的 Junction 均仍存在，没有执行删除或迁移。
- 新增 `.runtime/rust-3.0/semantic-removal-cancel-20261130` 也属于验收证据：保留原生 RED／GREEN、旧 release 的 SDK RED、新 release 的完整 SDK 事件、微型原始夹具、构建日志与收据、源码／输入摘要及 `verification-readback.json`。其中微型资源不是真实模型。
- 最新空间与进程快照见该 `verification-readback.json`；G 盘仍不足 1 GiB，不能以 D 盘 release 构建成功代替正式 Windows 打包的 G 盘空间前置。保留清单及精确清理授权不扩大。

## 2026-11-30 显式卸载恢复续验

- 保留 `.runtime/rust-3.0/semantic-removal-recovery-20261130`：原问题探针、原生和 UI RED／GREEN、首轮 UI 全套失败及独立复验、构建日志／收据、真实 SDK 故障组与磁盘快照、两次 Electron 的原始夹具／配置／截图／日志、源码和输入摘要。SDK 微型模型及 Electron 剩余文件是测试夹具，不是真实 ONNX 质量证据。
- 现场读回 `.runtime`、31,773,425,664 bytes 的 VMDK、VM 配套目录及原 Junction 均存在；旧 G 盘 `target/debug` 不存在，已批准的两个 Python build 子目录仍存在。本轮没有执行进一步删除或迁移。
- 同根 `tui`、`tui-session-fixture`、`tui-readiness`、`tui-final` 及 driver 日志／收据属于新增终端验收证据；前两项 harness 失败、中间通过和最终严格断言通过均保留。最终目录含两次 ConPTY 原始输出／屏幕文本、微型剩余文件夹具和实际 SQLite；不可只留下成功报告。`tui-verification-readback.json` 单独记录后续时点，不覆盖旧读回。
- 结束后的实时空间、进程和路径摘要写入本证据根的 `verification-readback.json`；先前 G 可用 593,141,760 bytes／D 可用 8,289,910,784 bytes 仅为本轮一个带时点的快照，不是清理收益。正式 Windows 打包的 8 GiB 前置仍未满足，未创建新实包。

## 2026-11-30 真实映射运行库恢复续验

- 保留 `.runtime/rust-3.0/semantic-runtime-removal-20261130`：首轮表名误用的失败、只读数据库诊断、最终六项通过的完整 SDK 事件、原生文件占用 helper 的源码／编译／退出收据、三库、registry 各阶段快照和 driver 命令／退出日志。不能仅保留最终报告。
- 原 `semantic-resources/int8-gather-v2` 模型包及来源／许可证保持原位，全部字节摘要和硬链接计数实测前后相同；只向产品显式删除 API 提交本轮新建的隔离硬链接夹具。没有执行一般磁盘清理或扩大原三个路径的删除授权。
- 此批独立读回为 `runtime-verification-readback.json`；旧恢复／TUI collector 保留。空间仍按带时点快照记录，不能称作回收收益，正式打包空间前置继续开放。

### 独立读回的后续现场发现

本次 collector 首次进程筛选误匹配自己的 pwsh.exe，第二次又在解析旧 VM Junction 时失败；三个 collector 版本及两份失败说明独立保留，不改写成功 SDK 报告。只读双重核对确认 Junction 本体仍在、指向 D:\Reverie-Cli-closeout-artifacts-20261121-01a1fd01\windows-clean-vm，但其目标当前不存在。此前目标可用的观察仅为历史，当前不可据此恢复该 VM；目标何时、为何消失没有足够证据。31,773,425,664 bytes 的另一 acceptance.vmdk 仍在。此发现单独记为保留资料的缺口，不改变六项语义运行库验收结果，未执行删除或修复链接。

## 2026-11-30 扩展回退与冷启动恢复

- 保留 `.runtime/rust-3.0/plugin-rollback-recovery-20261130` 全部原生／SDK／Electron RED、格式失败、SQLite 长路径诊断、成功事件、原始插件包与配置、SQLite 及备份、终端原始输出、截图、构建日志／收据和 1160 项构建摘要。目录中的 green 名称不能代替实际通过状态。
- `startup-surfaces` 六个产品流程通过后父 Node 因 ConPTY worker 挂起，保留原 -1 退出收据、停止前后进程快照和最小真实 ConPTY 退出诊断；不能只保留 passed 报告。只结束已确认的本批 harness，没有清理文件。
- `startup-verification-readback.json` 保存此时点的身份、SQLite、Git、进程和空间；既有 VM／模型／历史证据及三个精确清理授权边界不变，正式打包空间前置仍开放。

## 2026-11-30 Context 自研 gitfile／commondir 续验

- 保留 `.runtime/rust-3.0/context-linked-worktree-20261130`：真实 Git RED 夹具与引用文件、scanner／watcher 全部失败和成功日志、Windows 父目录重命名失败、1162 项构建基线和五步收据、新 EXE 的 linked 15 组及 ordinary 19 组 SDK 原始事件、Git 命令、SQLite、进程退出收据与 `final-readback.json`。
- 首次 `final-sdk/case-CvZbsP` 在改写隐藏 `.git` 时遇到 verifier EPERM；原夹具不得替换。`gitfile-open-diagnosis` 的副本与诊断证明无 SDK／watcher 也复现默认写入失败，原 `.git` 摘要不变；最终 `final-sdk-retry/case-v85J41` 与 `final-ordinary-sdk/case-cYc7qR` 的独立成功证据分别保留。
- 本轮没有删除／迁移文件、生成新实包或扩大清理授权；G／D 可用空间只由独立读回保存带时点快照，不称作回收收益。完整 Goal active，原 VM／模型／用户输入和历史失败仍按上述边界保留。
