# 语义资源取消卸载的租约保留

目标：取消尚未提交的语义资源卸载时，保持原选择记录、资源文件和当前版本的文件租约。依据主计划 §2.4 生命周期、§2.5 资源卸载与故障恢复；本切片不核销完整模型健康或跨平台验收，总 Goal 保持 active。

## 已知边界

- `semantic_resources.rs::remove` 当前先清除 `state.active`，后检查最终取消状态；实际 Windows 文件锁回归已得到 RED（exit 101）：取消后第三方可取得独占锁，原选择记录及资源目录却仍保留。
- 使用微小 manifest 夹具验证选择记录和 OS 租约，不把夹具视为 ONNX 模型或推理健康证据。
- 不实施待维护者选择的 `ignore` 本地依赖补丁，不改 Python，不提交、推送或发布，不清理历史证据。
- 证据写入 `.runtime/rust-3.0/semantic-removal-cancel-20261130`，沿用 D 盘 Cargo target，不新增大型资源副本或长期基准。

## 计划与验证

1. [x] 保存取消、其他 owner 占用及选择记录写入失败的 RED：实际运行 2 passed／3 failed，exit 101；三项均在原租约已丢失的断言失败，见 `red-failure-exits.log`。
   - 旧 release `7bd1fd09` 的真实 SDK 也已复现：基础检索成功并持有共享租约；Windows `active.json` 替换被拒（os error 5）后，原记录与目录仍在，第三方却已能取得独占锁。`red-sdk/case-0eLMCI/failure.json`、完整 SDK 事件及 `red-sdk-receipt.json` 保留，exit 1。
2. [x] 在释放当前版本前完成校验及最终取消检查，独占锁或记录写入失败时恢复原共享租约，原模型对象保留至记录提交。实际运行 5 passed／0 failed，exit 0，见 `green-native-lease.log`。尚不能代替 release SDK 运行与完整套件。
3. [x] 完成本切片的 fmt、locked Clippy、相关 crate 测试、真实 release 构建和 SDK 验证；明确保留 linked worktree 两项 RED，不引用历史成绩认证新源码。
   - 格式检查、locked workspace/all-targets Clippy（`-D warnings`）均 exit 0；完整 core 测试 315 passed／3 ignored／0 failed，exit 0。工作区测试 exit 101，在 CLI 9 passed 后因 Context 的两项已知 gitfile 回归失败而停止（Context 11 passed／2 failed），不是全工作区通过。既有 ts-rs 属性解析提示仍在。
   - `cargo build --locked --release --manifest-path ReverieCli-rs/Cargo.toml -p reverie-cli` exit 0；沿用 `D:\Reverie-Cli-build\3.0-u1\target`，新 EXE SHA-256 `489b6a9c5576fc6d97be965f949cc5abcc0402980ea49b5fdfcf4663ff0a86e2`，见 `release-build-receipt.json`。
   - 同一 EXE 的 `node scripts/verification/rust-semantic-removal-smoke.mjs <exe> <evidence>/green-sdk` exit 0；`green-sdk/case-mOFfNH/report.json` 通过 5 组，覆盖 Windows 记录写入拒绝、真实第二个 SDK owner、等待 writer lock 时取消，以及解除故障后的显式重试／单次修订递增。4 个 SDK 进程均正常 shutdown、exit 0；原生 helper 已退出，完整事件与退出状态保留。
   - 原生取消测试另覆盖取得 writer lock 后的最终提交检查；SDK 的取消边界是等待 registry lock，不混称同一场景。微小 manifest 夹具不加载 ONNX；真实模型、映射运行时 pending_restart、四平台、提交后 rename/remove 故障矩阵和新内核 Electron／发行包仍未因此验收。
4. [x] 命令、退出码和摘要已保存；主计划第 9 项、UNVERIFIED 47／76 和持续 progress 已更新。`verification-readback.json` 确认 825 项源码／脚本／用户输入摘要在构建期间观察点至 SDK 结束不变，report 与 release 摘要相同，测试进程无残留。仅完成此切片，完整 Goal 保持 active；无清理、暂存、提交、推送或发布。
