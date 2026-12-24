# Writer Mode


> 版本范围（2026-12-12）：原生 Rust Writer 的入口为 [modes/writer.rs](../ReverieCli-rs/crates/core/src/modes/writer.rs)及 [WStyle](../ReverieCli-rs/crates/core/src/modes/wstyle.rs)。下文记录工作流合同，并保留 Python 阶段的 Provider 恢复和文学评测方法；旧模型样本、Python 评测脚本和一次短篇通过不证明当前完整长篇/文学验收。

Writer mode is Reverie's focused long-form fiction environment. Its tool surface intentionally excludes terminal execution, browser control, media generation, runtime plugins, arbitrary MCP tools, and general Skill discovery.

## Native Workflow

The `serial_novel` tool creates a resumable project under `novels/<novel-id>/` and mirrors reader-friendly TXT exports under `novel/<novel-id>/` with:

- project brief and delivery target
- world, cast, architecture, style, and roadmap documents
- one control card per chapter
- one committed Markdown file per chapter in the managed project
- one plain-text `.txt` file per committed chapter in the reader export folder
- one merged `manuscript.txt` in the reader export folder
- continuity, timeline, and foreshadowing ledgers
- machine-readable progress state

The current Rust development source normalizes CRLF/CR to LF when reconstructing the reader export for audit, matching the export text view. The original committed chapter SHA-256 and character counts are still checked before comparing exported bytes; equal reader text does not excuse altered committed bytes. When a chapter has no supplied summary, its extractive fallback keeps a literal prefix and original punctuation, capped at 320 Unicode scalar values; this is a heuristic, not semantic summarization. Both corrections have isolated pure-function test evidence; the complete Writer audit and actual product build remain to be verified.

Reader TXT paths are relative to the selected workspace root (the directory selected with `--project` in the CLI). Chapter 1, for example, is `novel/<novel-id>/chapter-0001.txt`; a custom `output_dir` changes where project data is stored, not where these reader TXT files are written.

When creating a Writer project, choose a `novel_id` not already used in that workspace, even if its `output_dir` differs, because projects with the same ID write to the same Reader TXT directory.

`reader_manuscript_path` in Writer status reports the expected location, not a check that the file exists. Writer does not write a merged TXT when there are no committed chapters to export.

For novel and serial requests, `bootstrap` treats 100000 non-whitespace characters as the default floor unless the brief explicitly asks for a shorter form such as a short story or novella. New novels aim for 6000 non-whitespace characters per chapter with a 3000-character hard minimum and a 20000-character hard maximum. Existing saved projects retain their policy. Explicit new short-chapter targets below 3000 keep the delivery-minimum rule, with a 20000-character cap. This describes the current development source; full native product verification is still pending.

Every chapter must have a control card before it can be committed. The commit gate rejects drafts outside the chapter length contract, repeated-paragraph padding, 64-character passages copied from other chapters, generated-prose tic overuse, and placeholder text. Legacy projects retain their delivery-per-planned-chapter minimum. The new default keeps the 6000-character drafting goal separate from its 3000–20000-character gate; more chapters can be necessary to reach the novel's total. Completion is separate from drafting: `audit` re-reads chapter files, verifies their hashes and character counts, checks sequence and active-draft state, and verifies the mirrored TXT exports. A successful `audit` call means the checks ran, not that the manuscript is complete: if `completion_ready` is false, inspect `blocking_issues` (it already includes `mismatches`). The audit does not mark the project complete. The separate `complete` action runs the same checks itself and marks completion only when no blockers remain.

Later prompts can resume the same project by its stable `novel_id`; state is loaded from disk rather than reconstructed from chat history. One-shot Writer runs continue through `audit` and `complete`, and report failure if the persisted project status is not actually `complete`.

For an ordinary Writer reply in Desktop, **Pause reply** requests an end to the current connection and asks the core to preserve progress. Choose **Continue task** if it appears after the request ends. An explicit `/stop` or `/cancel` in the TUI does not ask to preserve the turn for continuation. Neither action rolls back chapters that have already been committed.

After a cancellation or failure, reopen the same workspace in Writer mode, identify the existing novel by its `novel_id`, and check its saved status and current chapter before asking to continue.
To read or copy the already-exported chapters, open `novel/<novel-id>/manuscript.txt` directly if present. This file contains committed chapters, not the current uncommitted draft; `/export` exports the conversation, and the presence of the TXT does not mean the interrupted chapter finished.

## WStyle Cards

`/wstyle` manages Markdown Cards under `<app_root>/.reverie/wstyles/`. Six bundled Cards install inactive. Application defaults are overridden by the current native novel; an absent field inherits and an empty novel list disables styles. Ordered composition changes each actual request's System Prompt, including direct prose and native recovery. Explicit incompatibilities reject activation, and same-layer combinations warn.

```text
/mode writer
/wstyle use delicate-prose dual-heroines gl-romance-beats --global
/wstyle current
/wstyle use commercial-serial-engagement --novel harbor
```

Switches preserve existing prose. Control cards, drafts and commits record Card IDs, content hashes and continuation segments. Explicit model-assisted review saves evidence without rewriting, and extraction creates disabled Cards from supplied samples. See [WStyle commands, format and scope](WSTYLE.md) and [Writer quality and evaluation](writer_mode.md#quality-and-evaluation).

## Provider Budgets And Recovery

Use the current model catalog and configured output budget. The current SenseNova 6.8 Flash and Flash Lite entries use the Anthropic-compatible Messages transport. Provider-managed thinking and output limits can affect how much finished prose one request returns; historical Flash Lite acceptance results do not verify the current model or package. WStyle review and extraction use separate bounded text-only calls, while ordinary chapter generation retains the native workflow.

`prepare_chapter` returns the hard minimum and recommended draft size, and the optional maximum for new projects. New default chapters recommend 6000 characters; explicit short or legacy projects retain the existing buffered recommendation. A planning target or Token budget is not evidence that the saved chapter meets its length contract. The recorded control-card minimum is also used for mechanical review, and commits must meet both the current delivery minimum and the saved minimum. An older card with no recorded minimum retains its legacy rule; a malformed explicit minimum is not silently weakened.

When a chapter fails only because it is short, `serial_novel` preserves the rejected draft under the native project and returns a safe append amount, capped at the remaining space when the project has a chapter maximum. The next tool call sends only `data.append_content`; Reverie merges it locally and re-runs every quality gate. The overlap check removes only a contiguous literally identical paragraph tail, or a complete exact replay of the saved draft, after normalizing line endings and trimming outer whitespace. Differences in punctuation, words or internal spacing are kept, as are repeated motifs outside the actual overlap. This prevents repeated multi-thousand-character API generations while preserving transactional counts and hashes. The separate duplicate-prose quality gate still applies. When a retry is blocked by non-length issues, Writer now explicitly requires a full rewrite instead of append mode. Test runs do not overwrite the user's selected provider.

Writer now reloads that preserved pending draft directly from the on-disk project state, trims overlap against the next continuation, auto-promotes short direct-prose retries back into a native `commit_chapter` call, and retries immediately when the model only repeats the preserved tail. This closes the failure mode where a valid continuation could stall as plain assistant prose instead of being committed transactionally.

`prepare_chapter` also lints the control card against its own negative continuity requirements. If the outline, hooks, or scene beats repeat phrases that the control card itself says must not reappear, the tool rejects the card before any new prose is generated.

Build and exercise the current standalone core and Desktop kernel separately when validating changes. Request-layer tests prove dynamic composition; original model samples and native multi-chapter audits provide separate evidence for generation and continuity.

## Tool Surface

Writer receives Context Engine retrieval, WebSearch/WebFetch, project memory, clarification, mode switching, and the native Writer tools. Generic file-editing tools are intentionally hidden from the visible Writer tool surface so prose and project state stay on the transactional `serial_novel` path:

- `serial_novel`
- `novel_context_manager`
- `consistency_checker`
- `plot_analyzer`

Novel intent in another Reverie mode should switch to Writer before drafting.

## Design References

The native implementation is original Reverie code. Its document-first and continuity-control design was informed by these MIT-licensed community projects, reviewed at fixed commits on 2026-07-03:

- [Novel-Control-Station-Skill](https://github.com/jingtai123/Novel-Control-Station-Skill), commit `68d14aa6137efe60f93a4c87a0eccef8c654464b`
- [chinese-novelist-skill](https://github.com/PenglongHuang/chinese-novelist-skill), commit `eb1185649437f2aaaa765f02be024132ea83d82d`
- [oh-story-claudecode](https://github.com/worldwonderer/oh-story-claudecode), commit `e3cb89205b8078eb1d6fcfe2faf113ab64666a33`

Reverie adopts the general ideas of disk-backed truth, outline-before-prose, per-chapter state writeback, interruption recovery, and deterministic post-write checks without copying their prompt libraries or prose guidance.

<a id="quality-and-evaluation"></a>

## 质量、历史评测与证据边界

以下是原 `WRITER_QUALITY.md` 的评测方法与带日期观察。`evaluate_wstyles.py` 运行 Python 路线；Rust 真实模型验证使用各自候选和专项验收，不能互认结果。

## Writer 质量检查与评测

Writer 的专项一致性和风格指标仍是表层文本启发式：英文情绪词按完整单词或词组匹配，时间线线索按实际命中位置去重，重复句提供各次原文及起止行、字节区间。小数和版本号中的点不视为句界，节奏和对白平均句长共享这一规则；这些指标不证明叙事、情绪或人物具有语义一致性。当前原生专项已编写集成夹具，实际运行尚待验收。

Writer 的软件行为和作品的文学效果分别验收。磁盘状态、章节长度、哈希和字符串重合能进行确定性检查；人物可信度、情绪、语言自然度和阅读吸引力需要阅读具体正文，无法从一个机械总分推断。

### 原生章节长度与恢复

新小说默认章节最佳目标为6,000个非空白字符，硬下限为3,000，硬上限为20,000；超出范围的原稿保留，需修订后再提交。旧项目继续使用原设置；新建且显式短于3,000字的章节保留原交付分摊下限，但也适用20,000字上限。此为当前 Rust 开发源码规则，原生整合实测尚待完成。新默认的6,000字是创作目标，最终 `audit` 仍要求达到整个小说的交付总量；若较短章节使计划篇数不足，需要继续后续章节。

章节门槛按非空白 Unicode 标量计数（包括扩展汉字、英文、数字、标点），不等于 UTF-8 字节、视觉字形或 Token 数。另列的历史汉字指标保留旧统计口径；语气分析的表层计数独立，不影响提交门槛和审计。篇幅应由真实发生的场景、判断、选择、反应和后果支撑，不能靠重复段落或反复总结凑字数。

提交仍检查长度、重复段落、前章连续64个非空白字符重合、固定表达过度使用和待写标记。长度不足的草稿保存于 `drafts/`，下一次只追加新的 `append_content`；其他阻塞问题要求明确修订正文。替换草稿和明确修订章节会保存历史版本及提交来源。提交前核对草稿归档与原文件逐字节一致，归档失败时不发布章节；确认归档后的待提交草稿清理不触发工作区删除恢复，其他文件仍受原有保护。修订当前章节不会把它自身的原文误判为跨章节复制。

中文待写标记按独立行、括号标记及“此处／下文／后文／正文待补或省略”等明确形式识别。“记录写得太省略”“列出待补材料”等普通叙述不会仅因包含这两个词而阻止提交；TODO、TBD、PLACEHOLDER 和英文待写标记仍会被拦截。这是确定性的文本检查，不能识别所有语义上的内容缺失。

### 控制卡与编辑证据

章节控制卡保留大纲、场景节拍、连续性约束、关系推进、开篇与结尾安排。可按故事需要补充五项可选内容：

| 字段 | 用途 |
| --- | --- |
| `narrative_function` | 本章在故事中的作用 |
| `character_goal` | 角色当前想完成的具体目标 |
| `causal_change` | 选择或发现产生的后果 |
| `emotional_change` | 有互动依据的情绪或关系变化 |
| `reader_expectation` | 实际事件建立或兑现的阅读期待 |

这些是计划和审稿的依据，不要求每章填满，也不能把清单写进正文。安静场景、日常故事和轻喜剧可以用适合题材的推进方式。

机械报告提供实际位置、引用、影响和修订建议。中文长短语重复不依赖空格分词；重复短语属于审阅线索，可能是有意回声，不自动增加硬门禁。对白长度、疑问与感叹次数、词汇多样性属于描述性指标，不能证明人物声线一致。旧 API 的 `consistency_score` 和综合文学分数字段保留为 `null`，不再给出固定70%或伪装成文学判断的总分。

`/wstyle review` 是单独的模型编辑建议。引用必须真的出现在所指正文行，Card 引用必须来自当前有效组合；模型意见仍可能错误或遗漏重要背景。审稿还接收当前章节之前最近三章的摘要、事件、人物、关系和时间线记录，合计最多8,000字符；较早或超限的记录整条省略并列入报告，不静默截断事实。前章记录来自已保存的摘要和更新，不能代替前章全文核对。报告明确记录纳入的前章、省略的上下文、原文哈希和局限。执行审稿不改写原稿，也不改变原生提交结果。用法、预算和报告目录见 [WStyle 指南](WSTYLE.md)。

### 可重复的原创对照

[评测脚本](../scripts/verification/evaluate_wstyles.py)使用[原创测试集](../scripts/verification/wstyle_corpus.json)，提供三个题材：

- 暴雨后旧供水站的成年双女主百合，检查独立目标、职业判断、对白和信任变化。
- 魔法邮局的女性群像轻喜剧，检查制度限制、动机、信息差和有后果的笑点。
- 注销车票 `0417` 与旧打印日志的都市悬疑，检查证据、推断边界和下一步调查期待。

每个设定比较关闭 WStyle、单 Card、多 Card，使用同一模型和主要参数，按固定随机种子安排匿名样本标签。另有三章原生连续性练习，第三章切换组合，保存控制卡、提交记录和完整性审计。本项固定文学评测仍要求每篇至少5,000个非空白字符，目标10,000，以维持历史评价口径；它独立于产品默认章节长度合同。只计算清理模型思考标记后的正文，排除章节与 Markdown 分节标题；标题不计入续写门槛，问题证据保持原文行号。原始响应另存用于追溯；达到 Token 上限的不完整输出不能冒充完成章节。

默认只生成离线计划，完全不调用模型：

```powershell
python scripts/verification/evaluate_wstyles.py --output .runtime/wstyle-evaluation-plan
```

明确允许使用已配置 Provider 后才执行真实生成，例如：

```powershell
python scripts/verification/evaluate_wstyles.py --output .runtime/wstyle-evaluation-live --execute --source sensenova --model sensenova-6.8-flash --allow-model-usage --max-tokens 65536 --reasoning-effort none
```

`--allow-model-usage` 包含可能产生费用的 Provider 调用；不传此标记时，执行只允许经实时目录确认输入、输出价格均为零的 OpenCode 模型。HTTP 限流和配额错误仍可能发生，不能把“免费”当作可用性保证。

长篇评测单次 Token 预算为8,192–65,536、超时上限300秒、无自动 API 重试；不要套用审稿与提取的编辑预算。`--reasoning-effort` 只覆盖本次 SenseNova 评测，不保存到应用设置，不能对由 Provider 管理思考的模型选择不存在的强度。模型和线路是否实际遵循请求选项，需要检查返回结果。

输出目录包含 `corpus.json`、`run.json`、`blind/` 正文、`private/` 提示词和 Card 对照、原始响应、表面观察及 `reader-review.md`。失败保留诊断。相同条件恢复可加 `--resume`；已修改的正文或不匹配的请求不会被覆盖。Reader 正文与原始响应分开保存，原始响应中可能含有模型的规划文本。

### 阅读方法与结论边界

先阅读匿名正文，记录语言、人物、因果、情绪、节奏、连续性、重复和阅读期待的具体位置、引用与影响，再解盲核对 Card 目标。记录不同意见和无法确定之处，避免“多卡更长，所以更好”的结论。模型审阅应明确标为模型意见，不能伪称独立读者评价。

字符串命中只能说明名字或物品被提到，不能证明故事事实被正确理解。三类设定的一次对照不能证明普遍提升；三章只能检验短程承接，不能证明十万字长篇稳定。没有真实读者、平台数据或授权文本研究时，不编造完读率、签约、推荐、收益或跨作者因果规律。

### 官方资料与研究范围

2026-11-11查阅了[番茄作家专区](https://fanqienovel.com/writer/zone)、[帮助入口](https://fanqienovel.com/writer/zone/help/article?rank1=10189&rank2=10191&rank3=0)及[低质量内容公告页面](https://fanqienovel.com/writer/zone/article/7642544663915675672)。部分页面只返回文章框架，未建立完整条款正文证据，不能据此宣称通过平台规则验收。

同时查阅了[创作与签约相关通知](https://fanqienovel.com/writer/zone/article/7490454318521270296)、[设定与连续性创作建议](https://fanqienovel.com/writer/zone/article/7668245714413027390)、[开篇与编辑建议](https://fanqienovel.com/writer/zone/article/7514529985286111294)。可访问的建议用于改善故事记录、开篇信息负担和人物行动依据；官方建议、平台正式规则、一般编辑经验与尚未验证的效果假设分别记录。

内置 Cards 提供可迁移的写作机制，不复刻具体作者的语言指纹。样本提取要求用户明确提供有权使用的材料，不绕过平台限制，不采集受限作品全文。原创性重合检查和有限样本观察也不构成授权或文学质量证明。
