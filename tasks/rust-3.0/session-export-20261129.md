# GUI 完整会话导出：2026-11-29 本机验收

本记录只认证本次导出切片。完整 Rust 3.0 Goal 保持 active；主计划、UNVERIFIED 和原验收门槛继续有效。main HEAD 为 8dd27a831dc426d9395e9a6e1ead8ab64ee7b022，改动未提交、未推送、未发布，未删除旧目录。

## 实现合同

- renderer 只提交在原生选择器前固定的显式 projectRoot/sessionId/assistantId；没有项目 owner 时 main 拒绝，不回退到当前项目。
- 用户选择目录后调用 Rust exportSession 读取完整持久 transcript，不以 renderer 分页记录拼装导出。
- Electron 在所选目录下创建唯一 reverie-export-* bundle，排他写入主文件和所有 AiO 事件伴随文件；校验路径、文件名、Windows 保留名和大小写重复。取消不调用核心或新建 bundle。
- 失败只清理本次不完整 bundle；已有文件保留，清理失败报告残留位置。busy 阻止重复提交，导航及草稿继续保留。
- 源码入口：ReverieCli-ui/electron/session-export.ts、main.ts、preload.ts、src/App.tsx。聚焦测试包含实际 main/preload 片段、bundle 文件系统行为和 renderer 交互。缺失/空白项目 owner 的两条回归先失败，再修复。

## 程序身份与检查

内核：D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe，SHA-256 `0c8710b3d8e19843337d73dfbc3d1df6640a02f531673dba6acf2176028eff47`。本切片未改 Rust，复用该已验证 release。新 UI build 为 `851907f7dbfe8cba`；仍是源码 dist Electron，尚未制作新实包。旧解包候选 ce7c1e39666c6dec 不认证本次 UI 改动。

证据根：`.runtime/rust-3.0/full-continuation-20261129/`。

| 检查 | 结果 | 证据 |
|---|---|---|
| npm test（ReverieCli-ui） | 81 files passed / 1 skipped；658 tests passed / 1 skipped | export-full-suite.log |
| npm run typecheck | 通过，1303 translations / 86 templates | export-typecheck-final.log |
| npm run check:core-types（设置既有 D 盘 CARGO_TARGET_DIR） | 通过 | export-core-types-configured.log |
| npm run build | 通过，UI 851907f7dbfe8cba | export-build.log |
| 真实 release Rust→Electron→原生目录选择→磁盘 | 7 项通过，errors=[] | export-native-final.log；export-native/case-OUN62z/report.json |
| 稳定菜单与成功结果视觉检查 | 菜单 opacity=1，文字和边界正确；成功路径换行、transcript 和草稿可见 | case-OUN62z/visual-qa.json、settled-menu.png、result.png |

原生命令：

```powershell
node scripts/verification/rust-electron-session-export-smoke.mjs `
  'D:\Reverie-Cli-build\3.0-u1\target\release\reverie.exe' `
  '.runtime/rust-3.0/full-continuation-20261129/export-native'
```

普通与 AiO 各写入 143 条含中文/emoji/CRLF 的原始消息，renderer 仅加载 60 条（before=83）。普通/AiO × Markdown/JSON 四种导出的全部文件均与 Rust 返回的 UTF-8 字节精确相同，首条与第 143 条均存在；AiO JSONL 伴随文件及引用正确，配置 secret 脱敏。原生 helper 限定 Electron PID、#32770、准确窗口标题与控件，确认路径读回后操作真实 Windows 目录选择器，没有 mock picker。

两次原生取消不创建 bundle；缺失会话错误通过真实 preload/IPC 返回且不写文件。导出前后 conversations/messages/configuration_versions/history_versions/task_runs/aio_segments/events/outbox 原始行一致，keep.txt 和 composer 草稿不变，renderer errors 为空。

## 保留的失败和未验证边界

- 首次 check:core-types 未配置既有 target 的失败日志 export-core-types.log 保留；配置 target 后单独通过，不将其描述成协议失败。
- 原生脚本准备阶段的 AiO 主线、portal 菜单定位、目录选择器 Edit ID1152 修复前失败 case-VjDeGT/case-dWk228/case-4oOOJo 保留。使用真实 aioControl 初始化主线并在 Electron 期间停用，未放宽产品断言。
- 截图原先处于入场动画中间，独立 visual QA 只重新检查稳定菜单，未重复已通过整批。初始化/动画失败收据也保留。正式 probe 后加的动画等待只影响截图，该脚本版本没有再跑整批；实际导出成功由前述 report 单独证明。
- 后续源码改动必须重新核对身份；新实包、其他平台原生目录选择、完整生命周期/故障矩阵、真实模型、磁盘 rollback、RIU 和长期记忆均不由本记录认证。
