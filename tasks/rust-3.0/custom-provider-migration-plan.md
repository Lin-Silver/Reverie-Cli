# Custom Provider Native Migration Implementation Plan

## 2026-12-04 维护者追加决定：首次显式写入自动统一为 L2

维护者本轮明确选择“新增使用 L2 独立文件，旧条目自动迁移转化”，并进一步确认触发时机为“首次显式写入时迁移整份配置（新增、编辑、选择或刷新保存时）”。本节优先于下文旧版“新增沿用当前布局／不自动跨布局转换”的条款；原始只读合同证据和历史测试保持冻结。

- 纯读取仍兼容 L1／L2／L3，不改写原件、不自动创建迁移或备份。首次真正保存自定义 Provider 配置时，将当前作用域有效区中的全部自定义条目统一为 L2 独立文件；新增自定义 Provider 使用 L2。失败验证、失败目录刷新且未保存、取消和无写入的读取不伪造迁移成功。
- 已有合法且归属匹配的 L2 文件引用优先保留。L1 完整记录和 L3 引用库存转成 L2 时保留全部有效字段，以及 root／section／provider／model／catalog 的未知数据；保留未被 canonical 选中的旧别名，不批量改动其他作用域或非 custom Provider。
- 迁移前备份主索引和所有本次会改的 profile 原始字节，记录 SHA、归属、布局及一致性边界；任何备份失败均不得开始修改原件。旧 L3 库存和其他历史文件不自动物理清理。
- 全部新／更新 profile 先完成，再提交新索引。沿用原生锁、按文件原子替换、版本／归属冲突检测与可读回的事务收据；不得宣称跨文件天然原子。失败后实际恢复或明确报告待恢复状态，重启能辨认并安全重试，只有完整完成才能报告迁移成功。
- 为全 L1、全 L3、混合 L1／L2／L3、已有 L2 幂等、首次新增／编辑／选择／刷新保存、备份失败、逐文件失败、索引失败、并发／取消、原字节恢复增加真实 RED→GREEN 与独立进程读回。迁移后真实请求与作用域隔离仍按 C2–C5 验收，单独存储测试不能关闭完整迁移。

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development when explicitly delegated, or superpowers:executing-plans for inline implementation. Use superpowers:test-driven-development for behavior changes and superpowers:verification-before-completion before claims. The current worker only prepared this plan; no implementation or tests ran.

**Goal:** 让现有自定义 Provider 的数据、五个 SDK action、桌面管理与逐会话模型选择在 Rust 内核原生可用，保留 Python 数据兼容性、密钥来源和作用域，不把标准模型的任意 URL 当作完整迁移。

**Architecture:** 在现有 core crate 中增加聚焦的 `custom_providers` 模块，提供配置投影、目录、脱敏视图、选择和运行时模型；继续使用当前四种原生 transport。通过 ConfigStore 原子写与现有会话快照机制衔接三种历史存储布局，按显式 action 最小写入；不引入 Python 子进程、第二套数据库或通用插件框架。

**Tech Stack:** Rust/serde_json/reqwest、现有 ConfigStore/SQLite runtime_config、Node JSONL/HTTP 验证夹具、既有 React/Electron UI。依赖版本沿用当前 Cargo.lock/package lock；本计划不升级依赖。

**Spec:** 2026-12-03 只读合同核对；证据根 `.runtime/rust-3.0/custom-provider-contract-20261203T095304Z/`，其中 `CONTRACT.md`、`source-sha256.json`、`source-excerpts.json` 为冻结入口。范围来自已授权的原生迁移准备批次；完整 Rust 3.0 Goal 仍未完成。本文件首次创建，未改其他共享任务文档。

## Global Constraints

- 这是一份待实施计划，以下 checkbox 全部未完成。源码阅读、旧测试名称、既有四 transport 不等于本批构建／运行通过。
- 保留全部既有未提交内容、用户输入和历史证据；不 reset、clean、批量格式化、暂存、提交、推送、发布或清理缓存。不修改冻结 Python 作为制造通过的办法。
- 实施前重新核对本目录的源文件摘要及父任务资源安排；当前 AiO/Electron 与 Cargo 均由其他 worker 使用。本准备批次没有运行 Cargo、模型、网络或 UI。未来取得资源使用权后才能开始构建／运行。
- 仅改本迁移必需的文件。UI 已实现五个 action，不先重写 App；测试证明需要时才作小改。不要借迁移修改 AiO、Context、checkpoint、Gamer 或其他 Provider。
- 不读取真实用户配置、真实凭据或环境变量值。测试用隔离 app_root/project_root 和合成密钥，仅传给测试子进程；收据只记变量名和合成身份，不记录生产密钥。常规 payload、快照、日志和错误不得暴露 key/custom_headers。
- 先 RED，再最小 GREEN，再真实新 release 进程及原生 Electron；不降低旧断言、不将 loopback 认定为真实厂商服务／模型质量／四平台通过。
- 不改总 Goal 状态；本批成功也仅核销本迁移切片。测试、实现、外部验证和正式发行分别报告。

## Review Focus

1. 三种存储布局能否读取、保留未知字段、明确归属并实际恢复；坏引用、撞名、并发写、失败写是否保持原始字节可恢复。
2. 创建／编辑的 `sync_error` 与刷新 action 的失败是否区分；未提供 key、空白 key、显式 clear、env 来源的语义是否混淆。
3. 四协议的 URL/version、认证、自定义头、模型目录、输出上限、reasoning 和 timeout 是否真正进入 Rust 实际 HTTP。
4. CRUD/refresh 作用于库存，带 sessionId 的选择作用于该会话；旧快照、当前默认、global/workspace/AiO 是否隔离。
5. 仅在完整解析／执行链实现后公开 custom source 和五个 ACTIONS；禁止“UI 能列出但运行仍说未迁移”。

## 已核实合同与实现缺口

详细字段表和原始源码锚点见证据 `CONTRACT.md`。核心约束如下：

| 合同 | Python / UI 依据 | 当前 Rust 边界 |
|---|---|---|
| source 为 `custom`，provider 由 stable id 指定；UI `custom:<id>` 只是 picker 虚拟项 | custom_providers.py:9-13；App.tsx:6771-6789 | models.rs:133-139/231-284 与 lib.rs:763-769 仅接标准、ModelScope、NVIDIA |
| 四格式 `openai-chat` / `openai-responses` / `anthropic` / `gemini` | custom_providers.py:127-193 | request.rs 四 transport 存在；自定义目录源和认证适配尚缺 |
| 配置默认 `{active_provider_id:"",providers:[]}`，64 条 cap；id slug 最长48，重命名不换 id | custom_providers.py:237-241/359-396；desktop_catalog.py:906-1056 | 不能把 standard profile_id 当 provider_id |
| API key 为 stored → 明确 env → `REVERIE_<ID>_API_KEY` 回退；新写 env 名验证 | custom_providers.py:316-333；api_keys.py:8-23 | models::api_key 只做前两层，custom 必须补第三层 |
| 不补 `/v1`；重复 trim 已知 request suffix；Anthropic SDK root 的特殊处理需转换到最终 wire 地址 | custom_providers.py:244-313 | Rust transport 不经 Anthropic SDK，不能直接复制去掉 `/v1` 后的 runtime base |
| catalog parse 接受 array/data/models/results；大小写去重、排序，成功空列表是权威库存 | custom_providers.py:1006-1101；model_catalog_cache.py:10-28 | provider_catalog.rs 只有 bearer `/models`，不能直接覆盖 Anthropic/Gemini/custom headers |
| 新增／端点编辑：先保留记录，目录失败返回 `sync_error`；显式 refresh 失败应报错并保留原数据 | desktop_catalog.py:881-1077；sdk_bridge.py:1345-1412 | 五个 action 尚未在 ACTIONS/dispatch 完整接入 |
| 首选模型保存一次逐模型 context limit；只能选目录中存在的 id，大小写匹配；显式选择可 enable | desktop_catalog.py:1080-1118 | 需要新选择器及 compact 回包 |
| 普通状态只发脱敏摘要；显式 reveal custom 请求才返回 effective key | desktop_catalog.py:319-359/804-859 | lib.rs:893-915 还不接 kind=custom |
| 自定义会话快照只存 provider_id、model 与五项选择设置；跨 Provider context limits 另存 | session/runtime_config.py:29-161 | models::capture/resolve 没 custom 分支和 custom_context_limits |

### 历史数据与未知字段规则

- 布局 L1：`custom_providers` 内联完整记录；兼容 `customProviders` 别名、手工 id→record mapping 的非破坏投影。canonical 与别名同时出现时按 Python canonical 优先读取，保留未被选中的原字段。
- 布局 L2：`config_path.parent/Providers/<name>.json`，主配置 `custom_providers.providers=[{id,profile}]`；profile 是平铺完整 custom record，带 `provider_id` 且 inventory 为数组，并非 built-in 的 `{chat:{...}}`。
- 布局 L3：旧 `catalog_profile` 只引用 app_root `.reverie/profiles/<filename>` 的库存；合并 `models`、`model_context_limits` 和可选 `connection_key`，原引用和原文件不得自动删除。L2 profile 优先于 L3。
- 本批读取不迁移文件、不写回默认值。实施时默认保持已有布局；新增记录复用该配置的当前规范，不为了编辑一条记录重序列化所有 Provider。迁移或跨布局写入前，先备份主配置与所有本次会改的 profile 原字节，记录 SHA、路径、归属、布局和一致性边界；读取未知字段与运行时投影分离。
- root/section/provider/model/catalog 的未知字段均保留；API patch 的未知字段仍拒绝，不能把“保留旧字段”变成“接受任意编辑字段”。不能用 Python normalizer 重建 JSON 而静默丢掉未知字段、重复 id、超过64条的旧数据或不可识别值。对不安全／歧义输入明确报错，保留原字节，不擅自截断修复。
- 验证 profile 文件名、Windows 保留名、控制字符、相对路径穿越、绝对路径、provider_id/id 和 inventory。未知归属／链接目标不可冒用其他 profile；不批量认领或删除。新文件名沿用显示名安全化、80字符和大小写冲突规则；已有合法 profile 引用在普通编辑中优先保留。
- 已核实 Python 使用 `.config.lock`，当前 Rust 使用 `config.lock`，锁文件名不互通。不得据 Rust 内部锁宣称旧客户端可同时安全写入。先对自定义写入做原件版本／归属检查；如需承诺跨版本同时写，必须另定向验证共享锁协议，不能借本批全局改锁。
- 主索引最后提交；复用现有按文件原子写和 selection revision/冲突检测方案，不谎称跨文件天然事务。故障注入必须验证 profile 写成功／index 写失败后重启仍可辨认前后状态且安全重试。备份失败时不开始改原件。
- 只在用户显式删除 Provider 时删除其库存引用；物理清理仅限该作用域旧索引拥有且身份仍匹配的文件，先备份，清理失败如实呈现并保留文件。迁移不启动自动旧文件清理。
- 实际恢复演练用独立合成 app_root：恢复原 index/profile 字节，启动真实 Rust 重新读取、模型列表与路由一致；仅创建 backup 不算恢复验收。不要写回真实配置。

## Task 1 / C0：固化纯合同与聚焦单元测试

**Files:** Create `ReverieCli-rs/crates/core/src/custom_providers.rs` 与 `custom_providers/tests.rs`；Modify `core/src/lib.rs` 仅注册私有模块。不能先加入公开 ACTIONS/source。

- [ ] RED：为 source/id/name/64 cap、四格式及 aliases、URL trim、不自动 `/v1`、默认字段、模型目录 schema、大小写去重和权威空列表写表驱动测试。以合成输入和人工核对的期望值为 oracle，不能用被测 Rust 生成 expected。
- [ ] RED：key 三层优先级、新 env 名拒绝非法字符、空白 patch 保留、clearFields 仅 `api_key`、env 显式转换清除 stored key；未知 patch 拒绝且不修改原对象。
- [ ] GREEN：实现最小纯函数（建议 normalize/project/find/key/catalog_view/choose/runtime/session_settings）；函数名可服从当前风格，不扩展通用抽象。raw Value 原样保留，派生 view 单独构造。
- [ ] 验证：资源交还后运行 `cargo test --locked -p reverie-core custom_provider`，记录 RED/GREEN 的命令、exit code、test 名单和源码 SHA；此处命令尚未运行。

## Task 2 / C1：兼容读取、局部写入与备份恢复

**Files:** Modify `core/src/config.rs`；tests 放当前 config tests 或聚焦子模块；Create fixtures in new `.runtime/rust-3.0/custom-provider-<UTC>/fixtures/` only at execution time。

- [ ] RED：L1/L2/L3、BOM/中文/长路径、canonical/alias、mapping、坏 JSON、缺 profile、身份错配、重复 id、撞名、未知字段、只读原件逐字节不变。
- [ ] RED：既有 L2 更新不动其他 provider/profile；未知字段跨编辑保存；新增失败和备份失败不损坏 index；注入 profile/index 分别失败及并发修改后冲突可重试。cap 仅阻止新增，不能截断既有输入。
- [ ] GREEN：扩展 ConfigStore 的 custom 有效配置读取和按 provider_id 更新；reuse 原生锁/atomic_json/backup，不将 custom profile 放进 built-in `chat`。保持 root 与 profile 身份检查、选中状态一致性。
- [ ] 验证：聚焦测试、真实 Rust 独立进程读三种 fixture，确认错误不重置／重写；记录备份 SHA 与恢复后原字节 SHA，并在恢复 app_root 上再启动／发实际请求。

## Task 3 / C2：运行时模型与会话隔离

**Files:** Modify `core/src/models.rs` 与新 custom module；必要时仅扩展 `core/src/session/defaults.rs` 的已有接口，不改无关会话逻辑。

- [ ] RED：`active/capture/resolve_selection` 接 custom；reference `{source:"custom",provider_id,model,profile_id:""}`；允许的 provider_settings 仅 `reasoning_effort,thinking,model_context_limits,max_tokens,timeout`，没有 URL/key/custom_headers/catalog。
- [ ] RED：A→B→A 保存 `custom_context_limits`，默认/其他会话不变；重启按当前凭据来源执行，快照不复制 key。旧 provider/model 缺失执行报错；Catalog 视图仍可供用户显式修复，不静默替换模型。
- [ ] RED：sessionId 选择只更改该会话 runtime_config/revision/configuration_versions 并保留消息/时间/规则/pins；无 sessionId 选择才改默认，沿用已确认的启用前固化旧继承会话策略，覆盖 global/workspace/AiO 与独立配置排除、archive/deleted、幂等及失败。
- [ ] GREEN：runtime 投影 key、格式、实际 URL、headers、context、max output、request_timeout、vision/tool 能力和协议选项；不把 storage record 直接塞给 transport。恢复旧快照只取允许的覆盖字段。
- [ ] 验证：单元／数据库聚焦测试后，通过新 release 两次启动和两个不同 loopback endpoint 复验新旧会话、显式修复与路由；统计每条用户消息和每个 task run，防重复提交。

## Task 4 / C3：四协议目录、参数与错误合同

**Files:** New custom module；only if required Modify `core/src/provider_catalog.rs`、`provider/request.rs`、`provider.rs`。不改变 ModelScope/NVIDIA 既有 body 或 catalog oracle。

- [ ] RED：Chat/Responses 用 bearer；Anthropic `x-api-key`+`anthropic-version:2023-06-01`；Gemini `x-goog-api-key`、显式 version 或默认 v1beta、分页和非 generateContent 模型过滤；custom headers 合并后不得伪造 `X-Reverie-Client`。
- [ ] RED：无 version/custom prefix/粘贴完整 endpoint/Anthropic `/v1`/Gemini版本 URL 都检查最终 GET/POST wire path，不照抄 SDK root 导致漏 `/v1` 或 `/v1/v1`。
- [ ] RED：目录 array/data/models/results，model 字段 aliases、显式 vision=false 优先于名称猜测、reasoning=None 与 false 区分、用户 context limit 优先、成功空目录清空可选列表、错误／超时不写坏旧库存。
- [ ] RED：连接 cache identity 与 Python 相容：SHA-256 NUL-joined(models_url,key,format)，TTL300秒，只显式 refresh 强制；凭据／URL／format 改动不得继承不匹配 catalog。不要打印 key 或把旧 catalog 当活跃服务证明。
- [ ] RED：三种显式options helper的输出 cap=min(provider,model)，Chat max_tokens、Responses max_output_tokens/reasoning summary/include、Anthropic thinking budget；Gemini custom的max/thinking caller接线仍须定向核实后映射到generationConfig，不把预期当既有实测。timeout 进 request_timeout，off 不带 reasoning flags，max 按公布等级映射。
- [ ] GREEN：目录与 runtime 纯投影先最小实现，不抽象重写所有 provider。Python reasoning helper 的四档 narrowing 顺序及进程内记忆已核实，但触发重试条件/实际调用链不在本准备范围：在启用此行为前定向核对 caller 和现有 retry 合同，再写失败先行测试；不得把任意4xx都重试，也不得跨模型/重启错误记忆。未实现不得声称完整 reasoning 兼容。
- [ ] 验证：real JSONL process + 本地 HTTP server 的逐请求断言；直接验证 URL/headers/body/retry次数/取消/stream分片/tool round-trip，不以单元序列化测试替代。

## Task 5 / C4：五个 action 与 UI 必需合同

**Files:** Modify `core/src/lib.rs`；必要时 `ReverieCli-ui/src/core-protocol.ts`／`electron/core-actions.test.ts`。Reuse 现有 `App.custom-reasoning.test.tsx` 和 `App.interaction.test.tsx`；只有失败证明必要时改 App。

- [ ] RED：add 接 `provider` 对象并兼容 Python 顶层 payload；update 接 providerId/patch/clearFields；delete/refresh 接 providerId；选择接 providerId/modelId/contextLimit/reasoning/compact 及现有 session/project/assistant scope。
- [ ] RED：普通回包 `type:"custom-provider.updated",provider|null,models,workspace`；compact select 为 `selection:{model,provider},workspace`，不附全量库存／密钥。无 compact 时普通回包。id 透传。
- [ ] RED：create/endpoint edit 持久化后拉目录失败正常回包带 sync_error；显式 refresh 失败是 error envelope，旧记录／时间不被伪更新；validate 失败保持 modal 草稿、原配置不写，成功但 sync_error 关闭 modal 并显示错误（沿用现有 UI）。
- [ ] RED：revealProviderSecret kind=custom+providerId+api_key 仅显式请求返回 effective key；bulk sources/normal mutation/snapshot/error 不泄露。短 key mask 不可反推出全文。
- [ ] GREEN：完成以上后才把五个 action 加 ACTIONS、custom source 加 models::sources 并展示四 format。这里修改 ACTIONS 会改变总数，更新受影响的协议快照时必须说明理由，不能据数量宣称所有旧动作均迁移。
- [ ] 验证：UI focused tests、core action envelope tests、typecheck、check:core-types；原 SDK 不支持的 custom 现能完整执行，不能只看 UI 列出条目。

## Task 6 / C5：真实 release／Electron 验收与证据

**Files:** Create `scripts/verification/rust-custom-provider-smoke.mjs`、`rust-electron-custom-provider-smoke.mjs`；reuse `rust-bridge-client.mjs`；不覆盖既有 NVIDIA/ModelScope 脚本或历史输出。

最小真实进程验收组（新脚本必须实现，当前不存在，不能直接当可运行命令交付）：

| 组 | 可观测检查 |
|---|---|
| R1 | 三布局读取/脱敏/未知字段，读取不写；新增与更新只动归属文件；两次进程重启 |
| R2 | 四格式 catalog GET、真实鉴权与路径，empty/malformed/401/超时及旧库存保留，sync_error 与 refresh error 区分 |
| R3 | stored/env/derived 三层 key、轮换/clear/reveal；合成 env 仅在测试进程设置，普通回包和SQLite无 secret |
| R4 | 四格式真实 POST，stream/non-stream、Unicode分片、tool call/result、context/max output/reasoning/timeout/custom headers |
| R5 | 首选context、重复切换、A→B→A、未知模型拒绝、rename stable id、disable/delete与重启 |
| R6 | 新会话/已有快照/真正无快照旧会话、global跨项目/workspace/AiO隔离，配置历史与消息无重复 |
| R7 | 失败写/并发/取消/备份失败/恢复，原文件与备份SHA、重启后路由；cleanup不误删其他profile |
| R8 | 原生Electron点击增改删/刷新/来源切换/首选context/reasoning，坏输入保留草稿，sync_error呈现、两次重启、截图人工检查 |

- [ ] 所有输出在新的 `.runtime/rust-3.0/custom-provider-<UTC>/` 中；构建/测试/SDK/GUI各自目录，mkdtemp case 不覆盖。
- [ ] 收据含源文件与lock/script/EXE/UI build摘要、命令/退出码、原始JSONL/HTTP路径与参数、SQLite检查及截图；仅用合成 key，流量日志中认证值应以 fixture身份/散列表示。
- [ ] 复验既有标准四协议、ModelScope/NVIDIA、附件和会话作用域关键路径。检查不属于本批的原失败并单列，不弱化测试或修复无关模块。
- [ ] 最终读取报告/manifest，重新核对原始失败与成功身份；报告明确只验本地HTTP合同，不证明真实供应商、计费、模型质量、四平台或正式安装包。

## 未来执行命令模板（本准备批次均未执行）

先取得父任务的 Cargo/Electron 使用安排，重新检查磁盘。`$batch` 必须是本批新建且不存在的目录；target 优先由主任务分配，以下示例是在项目内单独 target，不擅自重用他人缓存。

```powershell
# G:\Reverie\Reverie-Cli；执行时创建，不复用已存在目录。
$batch = Join-Path (Get-Location) ('.runtime/rust-3.0/custom-provider-' + [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ'))
if (Test-Path -LiteralPath $batch) { throw 'Choose a fresh evidence directory' }
New-Item -ItemType Directory -Path $batch | Out-Null
$env:CARGO_TARGET_DIR = Join-Path $batch 'cargo-target'
cargo test --manifest-path ReverieCli-rs/Cargo.toml --locked -p reverie-core custom_provider
cargo fmt --manifest-path ReverieCli-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path ReverieCli-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path ReverieCli-rs/Cargo.toml --workspace --locked
cargo build --manifest-path ReverieCli-rs/Cargo.toml --release --locked -p reverie-cli --bin reverie
# 已核实 CLI package 为 reverie-cli，bin 为 reverie；实际运行前绑定新 EXE 的 SHA。
# 新 smoke 脚本实现并检查参数后，传入该 EXE 与 $batch 下新的 sdk/electron 子目录。
# UI commands run from ReverieCli-ui; no build/start/clean before artifacts and output paths are scoped.
npm --prefix ReverieCli-ui run test -- src/App.custom-reasoning.test.tsx src/App.interaction.test.tsx electron/core-actions.test.ts
npm --prefix ReverieCli-ui run typecheck
npm --prefix ReverieCli-ui run check:core-types
```

已静态核实 `crates/cli/Cargo.toml` 的 package/bin 名；以上命令仍均未执行，不能当作构建或测试收据。禁止执行无范围的格式化写、clean、pack/install或覆盖历史dist。按当前UI构建脚本选择独立输出后再build和原生运行。

## C6：交付与状态更新

**Files:** 未来由主任务按授权仅更新 `tasks/rust-3.0/plan.md`、`UNVERIFIED.md`、当前 continuation 的 custom 对应项；本准备没有修改这些文件。

- [ ] 报告实际实现的函数/action/布局/协议，与未做的 `/provider` 命令全量 parity、probe状态、reasoning重试 caller、真实厂商／模型／多平台分别列清；不要把这些未核对边界自动写为通过。
- [ ] 列源码/脚本/二进制/UI摘要，RED/GREEN/full workspace、真实进程/Electron命令/退出码与报告路径，恢复原字节与失败证据。
- [ ] 不删除历史失败，不宣称完整3.0完成，不关闭Goal。若新证据改变本合同或需要改变迁移语义，先定向检查；仍有会改变实现的歧义时只问一个明确问题，再执行依赖部分。
