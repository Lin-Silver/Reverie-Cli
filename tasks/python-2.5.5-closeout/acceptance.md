# Python 2.5.5 验收矩阵

> 历史来源/验收记录：下文的 17 项资产、旧 main/tag/commit 和授权属于原日期。2026-12-12 已发生 Git 历史重写，远端引用与部分公开资产已改变；旧对象摘要仍作为历史标识保留，不代表当前可访问。现有下载状态见[发布说明](../../docs/releases/v2.5.5.md)。历史批准不授权重新移动标签或发布。

## 最终验收与交付状态（2026-11-22）

核对时间 UTC：2026-11-22T09:19:21.299494+00:00。

最终来源：`f029496d19138176b857bedb54f7eeb225973471`；源码树 `98316a5246dc4b64ed0f016637f6ef91fd5a6172`；annotated `v2.5.5` 的 tag object 为 `6b941a075204df72a449ab906157fd4229725601`，peeled 目标与实时远端 main 均为上述源码提交。正式 Release：https://github.com/Lin-Silver/Reverie-Cli/releases/tag/v2.5.5，非 draft、非 prerelease，Latest=v2.5.5。最终 17 资产已发布并逐项核对本地/GitHub 字节数与 SHA-256。

本次按用户停止虚拟机后再次授权的后台回归、实际编译、原生包及工具验证范围正式发布。所有独立工作和交付核对已完成；完整真实模型 Writer 正向流程仍未通过，旧八小时、真实多屏/DPI、完整前台/干净宿主/产品与文学验收仍未完成。正式发布交付完成不代表全部旧验收或全部工具流程通过。没有恢复 VM、截取宿主画面或操作宿主前台及游戏。

最终报告：`.runtime/python-2.5.5-closeout/release-v2.5.5/report.md`、`report.json`；完整程序和元数据：同目录 `assets/`；最终公开说明：GitHub Release body，与本地 `final-release-notes.md` 逐字核对。公开数据已脱敏。私有配置、测试原稿、原始模型响应与失败资料保留在本任务 runtime，不纳入提交。

| 功能或门槛 | 实际结果 | 验收命令或操作与精确证据 |
|---|---|---|
| 相关源码/测试/版本/发布配置提交 | 已选择性提交并正常推送；版本权威来源与必要锁均为2.5.5；无tracked diff | Git main/origin/main/v2.5.5 peeled=f029496d19138176b857bedb54f7eeb225973471；最终两个提交只修改junction夹具与公开说明；source-final-f029496.json |
| 最终源码完整Python回归、安全及工作区边界 | 3611通过、8原有跳过；904.98秒；JUnit3619项、零failure/error；起止SHA一致 | Python3.10.11完整pytest；python-final-f029496/run.json、pytest.log、junit.xml |
| 精确最终Test与发行main/tag构建 | Test八作业全部成功；main四平台成功；tag四平台及Publish全部成功 | Test44992756397；main Build44992756377 attempt2；tag Build44997463227 attempt3；最终run/jobs原始API JSON |
| Desktop/TypeScript/翻译/实际编译 | 527通过、1原有跳过；两套TS、1118翻译/82模板、renderer/Electron真实编译通过 | background-build-tools-92dfcfa/desktop-r2；其Python运行、Desktop及Rust源码子树与最终SHA逐项相同；最终Test Desktop作业也成功 |
| 依赖/Rust/文档 | 36 maintained/70 optional精确pin同步、pip check通过；Rust2单元通过；39文档/195本地链接零错误 | dependencies.json、rust-tests.json；docs-final-check.json；最终产品源码子树相等 |
| 四平台实际tag程序及内核身份 | 十程序、四内核记录、合并内核/资产清单/SHA256SUMS共17项；大小、GitHub摘要、架构与native provenance通过 | 四份tag-ci/*-verification.json；assembly-final.json；release-final.json；最终aggregate实际重新计算所有资产SHA |
| RIU原P2/P3/rich/P4及原生隔离 | 四平台各171断言、共684通过；另252隔离检查；1000行、100视图/200消息、20注册及60输入样本未缩减 | Verify exact installed payload；四份最终tag native报告。原p95<100ms门槛：Win33.3/Linux51.0/arm48.8/Intel96.8ms |
| Intel原性能失败与完整重跑 | 原main117.1ms、tag119.1ms首败保留；同包诊断不替代失败；完整unchanged main73.8ms、tag96.8ms重跑通过；长尾根因未确定 | 原logs/traces/native报告及完整失败ZIP仍保留。main869114537字节，tag869111741字节，均完整GitHub SHA/CRC通过 |
| 正式Release与发布操作 | 已正式发布、Latest；17资产上传且既有资产ID/digest未改变；初次draft查询失败资料保留 | Release454302327；Publish137147772947成功；release-notes-edit-before.json与release-final.json资产集合一致 |
| 独立实际published Windows CLI | --kernel-info实际2.5.5/frozen/win32/x64；SDK桥接与正常关闭/重启通过 | 独立下载reverie.exe，274570854字节，SHA396808de38250dcd7986cdc02927006d280599f55066356e472fb6ed5d316b38；exact-published-cli/identity.json |
| 实际SDK/Rust/WStyle/项目删除工具效果 | 六组全部通过，三个SDK生命周期正常exit0且无所属残留；embedded Rust增量/忽略/检索/重命名/删除/故障报告恢复、Card选择/删除墓碑、memory.sqlite3删除与原文件保全 | tools/verify_published_sdk_255.py；published-sdk-r1/report.json；独立磁盘读回与进程身份核对 |
| Writer软件基线与正式包恢复 | baseline92dfcfa真实第一章6134非空白字符、软件恢复/审稿/提取16项历史成功仍有效并标注身份；正式包章节/session/Cards/原文/未完成writing状态恢复通过；一次真实审稿通过 | baseline writer-recovery-r6/report.json；正式包published-writer-r1至r7的原稿哈希/进程与独立磁盘检查；5000最低/10000章目标/30000总目标保持 |
| 正式包完整真实Writer正向流程 | 未通过：六个完整结束尝试、11实际请求。Flash三轮输出无效/不精确/缺字段；DeepSeek两次与Kimi一次限流HTTP429。未削减输入、提高原cap或放宽JSON/精确引文检查 | published-writer-r1/r2/r3/r4/r5/r7/report.json及diagnosis；原4096审稿/6144提取cap；GLM5.2未在实际目录，未发送推理。全部真实配置/旧稿未改、正常退出、无所属残留 |
| 全新单次28800秒/AiO原完整负荷 | 未完成，未计通过。旧不足八小时运行不拼接、不恢复 | 用户停止虚拟机后本轮不再执行。历史原始包、预验收与不足八小时记录见下方，不能用当前RIU性能代替AiO完整契约 |
| Computer Use完整前台/文本视觉模型闭环 | 原生代码、协议/安全/边界回归有证据；完整最终包前台输入、交付中取消、图片/窗口坐标、开始菜单/托盘等仍未完成 | 用户要求后台工作，本轮不发送前台输入，不用SDK/协议或截图代替物理输入与实际产品效果 |
| 真实多屏与不同DPI | 未验证；用户明确本次无第二块物理显示器 | 不以模拟viewport代替。完成原门槛需要真实第二显示器及不同缩放 |
| 完整最终包干净宿主安装/首次启动/解压/旧数据/退出/卸载 | 四平台CI实际installed payload与隔离通过；原完整干净原生宿主手动产品流程仍未完成 | tag native/isolation证据独立记录，不将CI隔离改称全部干净宿主验收；本地VM已由用户删除，不恢复 |
| 其他完整实际模型/Provider/AiO产品与文学评审 | 软件回归及已列工具证据保留；原完整真实服务流程/正文文学验收未完成 | 确切模型/软件机械状态与文学质量分开，未用关键词/字数/API200改判质量 |
| Python完整项目归档交接 | 精确归档基线为f029496d19138176b857bedb54f7eeb225973471；本会话未创建未来分支或实施Rust主线切换 | HANDOFF.md；完整Python/桌面/Rust Context Engine布局保留；不能将annotated tag object误作源码提交 |

真实模型剩余最小环境：能够承载原完整审稿/提取输入和4096/6144原辅助输出cap的真实服务TPM/RPM额度，且模型返回符合单JSON对象/必需字段/精确源引文的结果。已尝试原Flash、单次backoff后的默认DeepSeek和实时目录中的Kimi安全替代，输出拒绝及429均独立记录；这些替代证据不足以证明正向流程完成。

以下为历史记录；其旧SHA、旧包及当时待完成状态保留，当前事实以本节和最终report.json为准。

## 历史正式发布进度（已被最终结果覆盖）

最新检查点：最终本机全量与精确源码 Test、四平台 main Build 已通过；`v2.5.5` 已正常推送并固定指向 `f029496d19138176b857bedb54f7eeb225973471`。Tag Build 44997463227 的 Windows/Linux/Apple Silicon 成功，Intel 正在原生验收。前三平台 native evidence 完整下载并核对 SHA/CRC，实际标签程序包下载中；正式 Release、17 资产校验及实际 published CLI/SDK/Writer 尚未完成。表中已有 main 成功证据覆盖下段较早的“正在执行/尚未创建标签”叙述。

用户在完成后台测试/实际编译/工具验收后明确授权提交GitHub并完成Python 2.5.5正式发布。当前最终候选f029496d19138176b857bedb54f7eeb225973471已正常推送main，Python运行源码和Desktop源码子树与92dfcfa逐项一致；完整差异仅三份发布文档和真实junction测试夹具。b19f0cc Test44991321817的Windows PowerShell准备超时原日志保留，原测试本机通过；新夹具保留真实mount-point类型检查、拒绝访问和外部目录保全，54聚焦检查通过/1原有跳过。当前Test44992756397、Build44992756377和本机最终SHA完整回归正在执行；尚未创建标签。公开范围和未验证项见docs/releases/v2.5.5-verification.md。原八小时/多屏/完整产品及文学门槛保持未验证，不用发布或编译通过改写旧结果。最终发布证据位于.runtime/python-2.5.5-closeout/release-v2.5.5/。

| 最终发布门槛 | 当前结果 | 精确身份与证据 |
|---|---|---|
| 相关修复与正常GitHub提交 | 两文件最小测试夹具/失败披露已提交并普通push；无tracked diff | f029496；junction-ci-diagnosis.md；source-final-f029496.json |
| 最终本机Python完整回归 | 3611通过/8原有跳过，904.98秒，JUnit 3619项、零失败/错误；起止SHA一致且无tracked diff | python-final-f029496/{run.json,pytest.log,junit.xml} |
| 最终Test与安全/桌面/文档 | 八作业全部success；完整Desktop527/1原跳过；Windows CI3310/309平台或依赖跳过 | Test44992756397；f029496-main-test-success.json、f029496-main-test-success.log |
| 最终四平台native main Build | 四平台全部success；各171原协议/UI/性能断言及隔离通过。Intel首轮P4 p95=117.1ms失败、同包诊断84.6ms仅诊断；完整原作业重跑p95=73.8ms通过，60样本/原100ms门槛保持，最大值192.8ms仍保留，长尾根因未确定 | Build44992756377 attempt2；四份main-ci/*-native-audit.json；原失败包869114537字节完整GitHub SHA/ZIP CRC通过并保留，transfer-complete-failed-package-macos-x64-14743208803.json |
| v2.5.5标签与标签实际构建 | 精确最终Test、四平台Build和独立native报告全部通过后创建并正常push新annotated v2.5.5；目标f029496；标签实际四平台构建正在执行 | Tag Build44997463227；pretag-gate.json、tag-identity.json；tag object6b941a075204df72a449ab906157fd4229725601；尚未正式Release完成 |
| 完整十程序/四内核/合并清单/资产清单/校验文件 | 等待实际标签资产逐字节与native provenance核对 | 预期最终17个Release assets |
| 实际published Windows CLI/SDK/Writer | 验证脚本已绑定f029496，等待真实标签/Release资产 | tools/verify_published_sdk_255.py、verify_published_writer_255.py |
| 原完整旧验收及文学质量 | 未完成、暂停或环境不可用，未记通过 | 八小时、真实多屏/DPI、前台与完整产品/文学验收见下方历史矩阵和公开限制 |

## 历史：停止虚拟机时的范围（随后已授权发布）

用户最新调整：停止全部虚拟机工作；不重建、启动或继续验收用户删除的虚拟机。本轮仅完成当前Python源码回归、依赖/Rust、桌面测试和真实编译，以及无需宿主前台输入的冻结CLI/SDK/工具效果检查。原全新28800秒、虚拟机实机验收与正式发布流程暂停，不把未完成项改为通过。

当前后台验收计划与结果：.runtime/python-2.5.5-closeout/background-build-tools-92dfcfa/。以下保留原完整发布范围与历史检查点；这些待完成门槛不在本轮执行，也不视为通过。

## 本轮后台验收结果

基线：main与实时origin/main均为92dfcfa376ca87451e2384dc6d3b5d1515ca3bcc，源码树1cdb7b9970fd5c123111bb09b359b8656d77e8f1。完整报告、命令、证据与产物SHA见上述目录 report.md、report.json 和 SHA256SUMS-windows-local.txt。

| 本轮门槛 | 当前结果 | 实际证据 |
|---|---|---|
| Python全量、安全与边界回归 | 3611通过/8原有跳过，1212.29秒，JUnit零失败/错误；起止SHA一致 | python-final-92dfcfa/{run.json,pytest.log,junit.xml} |
| Desktop/翻译/类型/实际编译 | 原参数完整527通过/1原有跳过；1118翻译/82模板；两套TypeScript与renderer/Electron编译退出0 | background-build-tools-92dfcfa/desktop-r2/；首轮worker超时及独立122项通过日志保留 |
| 依赖/Rust/文档 | 36/70精确pin、pip check通过；Rust2单元通过；38文档/194链接零错误 | background-build-tools-92dfcfa/{dependencies.json,rust-tests.json,docs-check.json} |
| 标准Windows构建与身份 | build.bat --no-pause退出0；CLI/安装包/便携包完整大小与SHA二次核对；版本2.5.5 | windows-local-build.json、assets-final-verification.json、SHA256SUMS-windows-local.txt |
| 实际冻结CLI/SDK/工具 | 本地新CLI和精确CI CLI各6组SDK/Rust/WStyle/删除/重启检查通过，各3个SDK进程退出0、无残留；真实配置与项目文件按字节保持 | 两套packaged-sdk-r1/report.json |
| Writer真实模型及软件效果 | 第一章6134字符、无协议污染、writing正确；隔离恢复/同参数审稿/Card提取16项通过，所有已有小说文件不变，只有五个规定审稿新文件，重启Card保留且未自动启用 | writer-real-r1/report.json、writer-recovery-r6/report.json、writer-validation-diagnosis.md；原失败轮次保留 |
| Writer文学与模型边界 | 已阅读全文，存在因果/物件/追加衔接问题，文学未记通过；一轮真实模型返回无效JSON被正确拒绝，同一请求SHA复测成功 | writer-body-review.md、writer-recovery-r5/report.json、strict-json-diagnosis.json |
| 同一源码GitHub CI | Test八作业success；Build四平台success，Publish skipped；Intel原P4=160.5ms失败保留，原完整复测93.4ms通过，60样本/100ms门槛未改 | ci/final-github-status.json、四份native-intake证据；真实模型质量样本0 |
| 结束状态 | 真实配置SHA保持，无所属SDK/Writer/内嵌Rust进程残留；无tracked diff；未创建tag/Release | background-build-tools-92dfcfa/report.json、final-verification.log |
| 原完整发布范围 | 用户暂停；本轮不补八小时/前台/多屏/干净环境/完整产品及文学验收，未完成项保持未完成 | 原矩阵和历史检查点继续保留 |

## 历史完整发布检查点与原验收矩阵

以下是缩小范围前的检查点，已完成的本轮后台结果以上表与新报告为准。其余原发布门槛保持暂停和未验证，不依据本轮编译通过改为发布通过。

更新UTC：2026-11-22T03:27:47.421Z。main/origin/main=92dfcfa376ca87451e2384dc6d3b5d1515ca3bcc，tracked diff为空，仅专用计划未跟踪。冻结414包真实Writer复现正文混入规划及工具协议，最小修复已选择性提交并正常推送92dfcfa；5项先红后绿、相关222通过/1原跳过，真实旧响应经修正源码重放只提交精确5264正文字符。Test44977748787八作业全部通过；Build44977748755 Windows/Linux/Apple Silicon成功、Intel原P4输入性能门槛失败，完整原作业137080868746复测中，publish跳过。原P4与同包诊断证据已完整核验；原p95=160.5ms，同包诊断p95=94.8ms，同包诊断94.8ms不能覆盖原失败。92dfcfa本地完整Python3611通过/8原有跳过、1212.29秒，起止SHA一致且tracked diff为空。414四平台14历史资产及684原生断言已完整校验，只证明414；新92dfcfa包及全部真实流程仍须复验。414客体已完成无Python/Git的CLI/NSIS/首次GUI与实际托盘正常退出，现已安全关机；新clean克隆两次误报running，原快照与元数据保持。全新连续28800秒尚未开始。真实物理多屏/不同DPI硬阻塞未豁免，未创建tag/Release或合格Python归档基线。

| 功能/门槛 | 已有证据与适用契约 | 待完成/验收命令或操作 | 当前结果 | 对应源码/包身份与新证据 |
|---|---|---|---|---|
| Git/范围/工作归属 | 本会话统一负责；用户已批准三文件资源修复 | 相关源码/回归选择性提交并正常推送；全部硬门槛后才发布 | main/origin/main=92dfcfa；仅专用计划未跟踪；无v2.5.5标签 | 92dfcfa376ca87451e2384dc6d3b5d1515ca3bcc；writer-textual-payload-fix/source-push.log |
| 版本与远端 | Python/UI authority均为2.5.5候选；原发布门禁保持 | 精确92dfcfa Test和四平台Build、全部本地硬验收成功 | Test八作业success；Build三平台success、Intel failure、Publish skipped；未发布 | Test44977748787；Build44977748755；ci-92dfcfa/test-jobs-001.json、build-jobs-002.json |
| Python 完整回归 | 历史414完整3606通过/8原跳过、1134.54秒；结果只适用414 | 92dfcfa从全新输出执行全量，起止SHA/diff核对；最终JUnit与日志 | 完整3611通过/8原有跳过、1212.29秒，起止SHA一致且tracked diff为空；新Writer先5红后54绿，相关222绿/1原跳过，最终聚焦5绿；CI Test八作业通过 | python-final-92dfcfa/run.json、pytest.log；writer-textual-payload-fix/{red,green,related,final-focused}.log |
| 依赖/metadata | 36直接/70可选精确pin同步；原依赖门槛不变 | 最终manifest、实际完整包及安装身份逐项核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。精确pin、316全平台CI、14资产完整ZIP摘要/CRC/成员摘要与内核manifest通过；客体417验证源码哈希与imports通过 | dependency-final；Test44927443915；candidate-assets-31624c9.json；ci-31624c9/*-asset-verification.json；final-31624c9-verifier-support-setup.json |
| 安全与工作区边界 | 原锁/边界负荷保持；316源码/coverage/security CI通过 | 安装界面的实际项目管理及AiO恢复继续 | 下列为历史包证据，当前92dfcfa候选须复验。最终冻结独立CLI隔离项目数据删除、源文件与配置逐字节保持、索引忽略/删除/重启通过；三次SDK正常退出0 | python-final-31624c9；Test44927443915；final-package-host-sdk-native-31624c9/report.json |
| Windows 项目数据删除 | 原WinError32先红后绿；原文件保全要求不变 | 安装版仍需实际项目管理界面操作 | 下列为历史包证据，当前92dfcfa候选须复验。最终316独立CLI通过；memory.sqlite3和sessions清除，源文件与配置逐字节保持，三次SDK进程退出0 | final-package-host-sdk-native-31624c9/report.json；standalone CLI5679851026e2；宿主前台输入为零 |
| Rust Context Engine | 既有crate/2单元；四平台compiled SDK/index smoke | 安装与便携的实际上下文界面仍随产品流程检查 | 下列为历史包证据，当前92dfcfa候选须复验。既有crate两单元cargo test --locked再次通过；316实际打包索引增量、忽略、重命名、删除、搜索、worker故障、重启与清理通过 | rust-final-31624c9.log；Build44927443965；final-package-host-sdk-native-31624c9/report.json；Rust包SHA2a7fd97f13cd |
| Desktop 测试/翻译/类型 | 523通过/1跳过；1118翻译/82模板；5df Desktop CI成功 | 新实际包须复验正常托盘退出及产品流程 | 下列为历史包证据，当前92dfcfa候选须复验。修复后完整527通过/1原跳过；聚焦14通过；1118翻译/82模板与两个TypeScript检查通过 | gui-shutdown-fix/desktop-full-tests-final.log、focused-tests-final.log、desktop-types-i18n-final.log；31624c9 |
| Renderer/Electron 真实构建 | 5df Windows/Linux/macOS arm64/x64全部原生作业成功 | 完整316实际资产下载、摘要、成员与安装身份核对 | 下列为历史包证据，当前92dfcfa候选须复验。本地实际构建exit0，既有chunk警告保留；316四平台真实CI构建首次全部成功 | gui-shutdown-fix/desktop-renderer-electron-build-final.log；Build44927443965 |
| 文档与资源 | 用户明确批准两文档既有删除+UPSTREAM说明；19资源回归通过/1跳过 | 便携实际首次解压与资源保全、公开报告脱敏继续 | 下列为历史包证据，当前92dfcfa候选须复验。文档38篇/192链接零错误；最终独立CLI与实际NSIS安装通过；587安装资源完整集合/大小/SHA、两项省略及Defender无检测通过 | protected-resource-resolution/；windows-clean-vm/all-installed-resource-hashes-31624c9.json、all-resources-and-defender-31624c9.json；原隔离失败保留 |
| RIU P2：Windows | 原exact installed/portable P2/P3/rich/P4门槛保持 | 最终本地真实模型与产品操作，独立验证实际效果 | 下列为历史包证据，当前92dfcfa候选须复验。316实际原生CI与原报告逐项通过；模型质量样本0，不替代真实模型 | Build44927443965；ci-31624c9/native/；native-report-intake-summary.json |
| RIU P2：Linux | 原deb/AppImage与P2/P3/rich/P4门槛保持 | 最终资产摘要与manifest核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316实际原生CI及全部原报告通过，独立CLI/AppImage/deb/manifest已完整校验 | Build44927443965；ci-31624c9/linux-x64-asset-verification.json；native-report-intake-summary.json |
| RIU P2：macOS arm64 | 原DMG安装/P2/P3/rich/P4/卸载门槛保持 | 最终资产摘要与manifest核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316实际原生CI及原报告通过；CLI/DMG/manifest全部校验；模型样本0 | Build44927443965；ci-31624c9/macos-arm64-asset-verification.json；native-report-intake-summary.json |
| RIU P2：macOS x64 | e546首失败145.5ms及原完整重跑73.5ms保留；60样本/100ms不变 | 最终资产摘要、manifest及原报告逐项核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316首次实际原生CI及全部原报告通过；CLI/DMG/manifest完整校验；旧失败未删除 | Build44927443965；ci-31624c9/macos-x64-asset-verification.json；native-report-intake-summary.json；ci-e5468fc/ |
| RIU 图片校准 | 原500ms与顺序断言未改；完整源码回归和各OS Test通过 | 原500ms与顺序断言保持；新完整源码和实际包仍继续 | d44相关385项全部通过，包含原失败图片校准；bac全量的占位区域滚动超时已以运动DOM重现并最小修复；新完整回归待结果 | d44f170；D盘riu-frame-discovery-fix/red.log、green.log、full.log；原deadline3000ms/图片500ms未改 |
| RIU 完整包流程 | 历史414四平台原P2/P3/rich/P4及684断言逐一通过，模型质量样本0 | 92dfcfa全部平台原门槛及实际模型流程；逐个读取原失败证据 | Windows/Linux/arm64原生成功；Intel原P4失败，原精确p95=160.5ms；同包诊断94.8ms不覆盖失败，完整原作业复测中 | Build44977748755；ci-92dfcfa/macos-intel-failed-job-137071319277.log；刷新native证据下载中 |
| AiO 存储原性能 | 原1000对话/10000长消息/100000事件/4 writer×100/800单次提交保留；399首次三轮p95=58.18/131.47/237.94ms，两轮失败 | 实际新包原生预验收与八小时；继续检查长尾及真实锁故障 | 暂停本任务VM写入后的独立三轮p95=41.87/55.00/55.18ms通过；首次失败与3.2–5.1秒长尾保留，不宣称根因已完全解决 | persistence-final-399977d/；persistence-isolated-399977d/run.json、dataset/comparison.json、host-resources.json；harness SHA在run.json |
| AiO 原生预验收 | 原1004对话/10000长消息/100000事件/4流/输入/帧/资源口径保持；官方2.5.3总体失败保留，仅作为原内存参考 | 同一隔离客体官方baseline及316最终portable、实际托盘生命周期已完成 | 下列为历史包证据，当前92dfcfa候选须复验。最终便携33项全通过；198.328秒、4轮四流/1整轮隐藏；输入p95=41.3ms、RAF62.25、frame p95=15.7ms；1719/1719样本、max gap0.938秒；完整100行复制、真实逐字回复、第二条排队、正常退出及无残留通过 | windows-clean-vm/final-preflight-31624c9-report-collected-1956.json；报告SHAc95bcf2ef613；原baseline报告SHA20a8148161b9；原harness SHA797fbee9c293；portable SHA766bc8f61b11 |
| AiO 连续八小时 | 单次全新连续28800秒；原1004/10000/100000/四流与全部性能/原文门槛不变 | 最终92dfcfa包原生预验收后从全新目录单次连续运行；不能续接旧316短运行 | 尚未开始；316主动停止旧运行1370.844秒/26轮/整体false，保留为失败；新最终包必须重新运行 | scripts/verification/conversation_package.py SHA797fbee9c293d62aa155ac9c0b29faee0a318f1ad800b88770c06afe9dc2959f；旧final-stability-31624c9-report.json |
| AiO/普通对话独立配置 | 原包harness四lane真实SDK进程、合成模型路由/规则保持；配置authority为事务快照 | 最终安装GUI中两普通对话与AiO主线独立选择；实际模型请求体与保存版本核对，切换工作区/对话后重读 | 92dfcfa实际安装包及真实模型尚待运行；合成协议证据不算真实模型通过 | 最终92dfcfa包/隔离客体；sdk_bridge、AiORuntime和Electron coordinator已核对实际源码路径 |
| AiO四任务真实并行 | 原四执行槽位，Git写任务在隔离checkout；原worker与main桌面边界不变 | 真实调度模型创建四个受控文件任务；观察四任务重叠、切换工作区/对话、独立核对原工作区文件和验收/汇入结果 | 待最终92dfcfa真实打包GUI和模型执行；不得仅凭HTTP200或代理结束通过 | 实际模型请求/回复、task_runs/aio_tasks、隔离Git与最终产物分别记录 |
| AiO暂停/停止/恢复 | 原native preflight的有限控制不能代替实际任务；恢复要求先核对已有作用 | 实际任务中暂停/继续、停止后拒绝后续动作；正常退出/新进程恢复已存任务与部分原文，已有效果不得盲目重放 | 待执行；旧316八小时停止只证明其实际生命周期 | 最终92dfcfa包；干净客体、实际任务控制、磁盘消息/事件和进程正常退出记录 |
| AiO记忆纠正/删除/导出 | 原保存内容、来源和抑制墓碑契约；JSON/Markdown与配套事件文件保持完整 | 安装GUI中查看/纠正/删除隔离测试记忆；后续实际判断及新进程核对不再复活旧证据；实际CLI导出与磁盘原文/任务记录比较 | 待最终92dfcfa包真实产品流程；不改动真实用户记忆 | AiOMemoryStore、原生/export命令及导出来源范围已核对；最终包证据待生成 |
| AiO/独立对话产品操作 | 独立配置、四任务、跨工作区/对话继续、任务恢复、暂停停止、记忆纠正删除及导出 | 包内真实运行与 SQLite/事件独立读回；区分 fixture 与真实模型 | 待执行 | 最终包 |
| Computer Use 语义闭环 | GPT-OSS-20B provider=openai-chat、vision=false；零图片和精确效果要求保持 | 冻结SDK实测已完成，其他产品流程继续 | 下列为历史包证据，当前92dfcfa候选须复验。r5真实5请求全部HTTP200/零图片，仅find/set_value/get；精确中文及随机码由UIA和应用内Text getter独立读回，SDK成功/有效最终交付、内核退出0、无残留全部通过 | windows-clean-vm/real-text-r5-31624c9-report.json、events.json、private-evidence.zip；kernel56292c385416/native d27466703132；原记录器、连接及r4服务流错误保留 |
| Computer Use 视觉闭环 | 随机六字符像素不暴露UIA；真实SenseNova anthropic/vision=true | 最终冻结SDK与独立应用Text getter/MouseUp已验证 | 下列为历史包证据，当前92dfcfa候选须复验。r4全16检查通过：11个实际HTTP200请求、真实图片传输、随机码EKWQRJ精确读回、对角拖动计数1、有效最终交付、内核退出0/无残留。r2事件文件缺失原失败保留，诊断和观察修复可追溯 | windows-clean-vm/real-vision-r4-31624c9-report.json、events.json、private-evidence.zip；fixture-text-diagnostic-31624c9-report.json；helper fa9fd026d398 |
| Computer Use 物理输入/取消 | 原语义、物理16、交付中取消8全部断言保持 | 新安装包实际引擎重跑已完成；源码harness仅显式选择已安装binary | 下列为历史包证据，当前92dfcfa候选须复验。三轮退出0；中文多行物理输入、点击次数、拖动、移动/resize/minimize/maximize/restore及图失效通过；交付期间取消、单次down/up、松键、后续输入拒绝且无后来点击均通过 | windows-clean-vm/native-contract-*-31624c9-report.json、stdout.log、private-evidence.zip；原harness与仅binary参数适配的执行文本/哈希均保存；原文件字节未变 |
| Computer Use 坐标/窗口 | 旧移动图失效已有证据；仍须最终包 | 图片缩放/裁剪、遮挡、移动/resize、身份/ref失效、screen/window坐标 | 待执行 | 最终包与实际 Windows 窗口 |
| Computer Use 开始菜单/托盘 | 5df UI0/内核1原失败保留；316最小正常退出修复 | 最终portable生命周期与开始菜单实际操作继续 | 下列为历史包证据，当前92dfcfa候选须复验。新316实际安装GUI托盘点击正常退出，UI8628/core2404退出码均0，无所属残留；旧失败由新实际包证据覆盖 | windows-clean-vm/first-gui-tray-exit-31624c9.json；GUI SHA dc510632c99f；目录core56292c385416；原失败保留 |
| Computer Use DPI/多屏 | 原生枚举仅一块1920×1080 scale1.0；用户确认本次无第二物理屏 | 需要第二块物理显示器和不同缩放后实际移窗/截图/输入 | 硬环境阻塞，未豁免，不能用viewport替代 | environment/native-displays.json；2026-11-21用户答复 |
| 干净 Windows 环境 | 干净快照/初始无Python/Git/Reverie，Defender更新且保持启用 | 最终便携首次解压/再次启动、旧控制数据恢复、卸载仍待执行 | 下列为历史包证据，当前92dfcfa候选须复验。新316独立CLI系统PATH、kernel-info、真实NSIS安装、9关键文件、首次GUI、完整587资源及实际托盘正常退出通过；之后加入验证依赖与源码 | windows-clean-vm/final-31624c9-clean-bootstrap.json、clean-cli-and-install.json、first-gui-settled-readback.json、first-gui-tray-exit-31624c9.json、all-resources-and-defender-31624c9.json |
| Writer/WStyle 软件 | 原章节5000下限/10000目标、整本30000、三章第三章切卡、新进程恢复、Cards操作与导出 | 新92dfcfa冻结CLI/GUI/portable/installer完整规划、写作、切卡、恢复、审稿/提取及原稿SHA | 414真实SenseNova暴露key/value工具包装正文污染及一请求无message_stop超时；已最小修复包装解析与回落，所有原门槛保留；新包真实流程待运行 | 92dfcfa；writer-frozen-414a74a-r1/report.json；writer-textual-payload-fix/diagnosis.md、real-envelope-native-replay/report.json；回放只证明修正源码 |
| Writer 真实对照与文学评审 | 同模型3题材×关闭/单卡/多卡九篇及三章真实生成；所有全文已读并解盲 | 最终包Writer/WStyle CLI/GUI/便携/安装流程；公开评审脱敏 | 长度软件检查通过；正文存在可定位事实/推理/连续性缺陷，文学未通过 | reader-review.md、reader-review-007-009.md、reader-review-continuity.md；三章17949/30000，writing且completion_ready=false |
| 模型/Provider/SDK | 316全平台compiled SDK smoke及最终全量回归通过 | 最终包真实文本视觉、Writer/RIU模型任务及产品桥接继续 | 下列为历史包证据，当前92dfcfa候选须复验。冻结独立CLI SDK/Rust/WStyle/删除/重启正常退出通过；真实模型完整闭环仍待新观察修复重跑 | Test44927443915；Build44927443965；final-package-host-sdk-native-31624c9/report.json；真实任务失败保留 |
| Windows x64 正式资产 | 原独立CLI/NSIS/portable/kernel manifest目标保持 | 最终便携、恢复与卸载实际操作继续 | 下列为历史包证据，当前92dfcfa候选须复验。316四个完整候选资产已下载并通过ZIP/CRC/成员SHA/manifest及架构核验；CLI与NSIS安装/首次GUI/托盘通过；未正式发布 | candidate-assets-31624c9.json；candidate-SHA256SUMS-31624c9.txt；ci-31624c9/windows-x64-asset-verification.json；安装包SHA d242476a19f6 |
| Linux x64 正式资产 | 原CLI/AppImage/deb/manifest目标保持 | 资产及原生报告核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316四个完整候选资产已校验；原生CI P2/P3/rich/P4全部成功；未正式发布 | candidate-assets-31624c9.json；candidate-SHA256SUMS-31624c9.txt；ci-31624c9/linux-x64-asset-verification.json |
| macOS arm64 正式资产 | 原CLI/DMG/manifest目标保持 | 资产及原生报告核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316三个完整候选资产已校验；原生CI P2/P3/rich/P4全部成功；未正式发布 | candidate-assets-31624c9.json；candidate-SHA256SUMS-31624c9.txt；ci-31624c9/macos-arm64-asset-verification.json |
| macOS x64 正式资产 | 原CLI/DMG/manifest目标保持；旧失败保留 | 资产及原生报告核对已完成 | 下列为历史包证据，当前92dfcfa候选须复验。316三个完整候选资产已校验；原门槛/样本不变，首次原生CI全部成功；未正式发布 | candidate-assets-31624c9.json；candidate-SHA256SUMS-31624c9.txt；ci-31624c9/macos-x64-asset-verification.json |
| 验证存储/证据保全 | G盘曾0字节，失败/截断文件保留；无Python内核目录迁移 | 长运行持续检查空间；仅本任务静态缓存转存D，原G路径junction保留 | 下列为历史包证据，当前92dfcfa候选须复验。三缓存ci-5df/316/e546完整集合/大小/逐文件SHA两地一致；最终下载全部校验完成，无下载写入者；G约13.2GB/D约73.9GB可用 | D:/Reverie-Cli-closeout-artifacts-20261121-01a1fd01/storage-recovery-ci-*/report.json；ci-31624c9/*-asset-verification.json |
| Release/归档基线 | 全部适用门槛通过后才正式tag/Release；真实多屏未豁免 | 精确92dfcfa四平台构建与完整资产、全部真实产品/模型、全新28800秒和物理多屏不同DPI | Intel Build失败、本地完整验收未完成、物理多屏硬阻塞；无正式tag/Release，无合格Python归档SHA | main/origin/main=92dfcfa376ca87451e2384dc6d3b5d1515ca3bcc；Test44977748787；Build44977748755 |

每次结果更新应同时写出命令、UTC起止时间、退出码、源码与相关 harness/包 SHA-256、证据路径。八小时、模型闭环、物理多屏及干净系统需要独立真实证据。

历史2026-11-21物理停止检查点（后来后台会话已继续）：Computer Use工具报告用户物理Escape；随后未再调用电脑控制工具或执行前台输入。后台Python全量(session21915)与Writer生成(session36779)仍运行，待读取完成结果；不可预先记为通过。四份真实原始配置SHA均未改变。交接 `.runtime/python-2.5.5-closeout/HANDOFF-physical-stop-20261121.md`。
