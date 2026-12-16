# Changelog

<a id="history-provenance"></a>

Historical entries describe their recorded version; see [release-history provenance](legacy/README.md#release-history) for date and tag qualifications.

## v3.0.0 — Unreleased

### In Development

- Continued the Rust CLI, SDK, and Desktop migration under the [complete 3.0.0 plan](../tasks/rust-3.0/README.md), with source manifests still reporting `3.0.0-dev`.
- Removed official Live2D/Cubism integration and distribution from the [3.0.0 scope](../tasks/rust-3.0/live2d-scope-removal-20261212.md).

### Planned UI

- Planned [Copy and triangular Run controls](../tasks/rust-3.0/gui-tui-completion-design-20261205.md#markdown-command-run) for Shell, Python, and JavaScript blocks, opening the sidebar terminal and executing at the originating project's root.
- Planned idle project-terminal reuse before creating a new terminal.

### Documentation

- Separated current Rust guides from Python compatibility manuals and dated acceptance records.
- Consolidated duplicate documentation and shortened historical changelog entries.

## v2.5.5 — 2026-11-23 (Python Reissue)

### Runtime

- Restored the Context Engine to pure Python for the final 2.5.5 reissue.
- Fixed open SQLite handles blocking Windows project-data deletion.
- Fixed concurrent WAL initialization and unnecessary workspace-statistics journal transitions.
- Fixed unfinished provider responses surviving client shutdown.
- Fixed Desktop shutdown to close SDK kernels before forcing process cleanup.
- Fixed Writer planning and chapter continuation ending novels prematurely.
- Fixed Writer progress checks with punctuation after novel IDs.
- Fixed retrieval-cache invalidation, bounded workspace discovery, and repeated message-token counting.
- Fixed RIU conversation ownership and package-fixture Git isolation.
- Fixed version-only builds leaving stale installed package metadata.

### AiO and Conversations

- Replaced Computer Controller mode with AiO assistant mainlines, task branches, proactive messages, and lifecycle controls.
- Added independent conversation configuration, stable model references, and background execution across workspace switches.
- Added SQLite history, paged reads, configuration revisions, durable stream fragments, and resumable legacy migration.
- Added AiO exports with companion events and memory correction or deletion.
- Added shared execution slots, isolated Git write tasks, and conflict-preserving incorporation.
- Fixed linked-checkout ownership and explicit AiO control routing.
- Fixed saved-message byte preservation, atomic memory-cache publication, and persistence diagnostics.
- Removed proxy credentials from conversation snapshots, configuration exports, and legacy AiO event records.

<a id="v2-5-3"></a>

## v2.5.3 — 2026-11-03

### Desktop

- Added Liquid Glass with independent appearance preferences, adaptive materials, and reduced-motion support.
- Added RIU metric cards, tables, image recommendations, sources, links, and recoverable interactive views.
- Added workbench Git review, user terminals, context inspection, structured input, and resumable task history.
- Added image-model selection, SenseNova image editing, and attributed design and animation Skills.
- Improved sidebar transitions, toolbar alignment, wallpaper visibility, composer focus, and dialog surfaces.
- Refreshed the assistant avatar and simplified user-message presentation.

### Providers and Runtime

- Added RATS discovery and capability negotiation with RTP task-workspace lifecycle management.
- Added custom provider management, per-model context limits, and reasoning compatibility.
- Fixed SenseNova reasoning budgets and interrupted-response continuation.
- Improved Context Engine retrieval, conversation loading, session persistence, Skill discovery, and idle-kernel cleanup.
- Improved native Python Engine window handling, input, resizing, and shutdown.
- Fixed standalone Windows packaging, Linux package paths, Git 2.56 workspace detection, and upstream checksums.

<a id="v2-5-0"></a>
<a id="reverie-cli-v250---trusted-portable-core-and-multi-platform-releases"></a>

## v2.5.0 — 2026-07-17

### Packaging

- Added `--kernel-info` identity checks and SHA-256 allowlists for trusted sibling kernels with internal-kernel fallback.
- Added explicit `reverie`, `reverieui`, and portable `--tui` launch routes.
- Added Windows installer and portable packages, Linux AppImage and deb packages, and separate Apple Silicon and Intel DMGs.
- Split core/Desktop and plugin publishing into separate rolling releases.
- Added release asset checks for filenames, sizes, protocol metadata, and SHA-256 hashes.
- Added rolling prereleases from main and consolidated platform metadata into `reverie-kernels.json`.
- Improved portable startup by using the bundled onedir kernel and avoiding repeated full-payload scans.

### Desktop and Context

- Added persisted Simplified Chinese and English Desktop localization.
- Added responsive sidebar collapse with `Ctrl/Cmd+B` and a persistent restore control.
- Improved Desktop typography with integer font sizes and an 11 px caption minimum.
- Replaced the cached center emblem with the versioned dream-portal asset.
- Improved context recommendations with cached ranking, Chinese intent expansion, and generated-bundle filtering.
- Improved context compression with bounded transcripts, lazy fallbacks, and compact serialization.
- Improved automatic `codebase-retrieval` routing and background mention recommendations.

<a id="v2-4-0"></a>
<a id="reverie-cli-v240---desktop-context-engine-and-release-upgrade"></a>

## v2.4.0 — 2026-07-16

### Desktop

- Added an Electron Desktop backed by the compiled Python SDK bridge.
- Added photographic backgrounds, translucent surfaces, and configurable blur, dimming, and strength.
- Added contextual file and symbol mentions with native arbitrary-file attachments.
- Added project-data removal while preserving project source, configuration, and rules.
- Added in-process workspace switching without restarting the shared kernel.
- Fixed clipped toolbar menus and responsive floating layers.

### Context and Providers

- Added automatic Context Engine warmup with live indexing and readiness status.
- Improved model-window-aware context assembly and workspace-service disposal.
- Added Codex proxy URL normalization, custom headers, environment-key modes, strict schemas, and model discovery.
- Added the built-in OpenCode source and session selection.
- Improved native ModernGL framebuffer support and backend diagnostics.
- Improved startup by moving harness enrichment and Skill warmup off the interactive critical path.
- Changed MCP discovery to run silently in the background without exposing unavailable tools.

### Safety and Releases

- Added internal shadow-Git mutation checkpoints and separate approved-deletion backups.
- Restricted mutating tools to the workspace and blocked inline interpreter commands.
- Pinned maintained Python dependencies and expanded platform CI and security checks.
- Added version-tag release automation and staged Windows binary replacement.

### Updates — 2026-07-17

- Updated Agnes discovery from its live inventory with a classified offline fallback.
- Added archived-conversation menus and confirmed bulk deletion.
- Refreshed the empty-chat emblem and preserved real filenames in Release labels.

<a id="v2-3-4"></a>
<a id="reverie-cli-v234---writer-sources-memory-and-engine-upgrades"></a>

## v2.3.4 — 2026-07-06

### Writer

- Added `serial_novel` project bibles, chapter controls, continuity ledgers, recovery, and completion audits.
- Restricted Writer tools to fiction, retrieval, web research, memory, interaction, and mode switching.
- Added novel-intent routing and provider-compatible first-tool handling.
- Added one-shot continuation and target-bound chapter stopping.
- Fixed append-only draft recovery, overlap trimming, and chapter-shortfall retries.
- Documented upstream influences and license provenance for the fiction workflow.

### Providers and Context

- Added the WebGemini source with optional cookie and proxy settings.
- Added dedicated Gemini CLI, Codex, NVIDIA, and ModelScope source management.
- Added redacted provider smoke checks and NVIDIA GLM-4.7 catalog support.
- Fixed standard model lists for manually configured compatibility services.
- Fixed streaming timers and token counters while providers are quiet.
- Added typed context fragments and automatic memory indexing, redaction, scoring, and recall.
- Moved project data to `.reverie/projects/<project-path-key>/`.

### Plugins and Desktop

- Added Blender MCP installation and lifecycle commands.
- Updated provider, Context Engine, and smoke-result surfaces in Desktop.
- Removed the local Automations panel and bridge actions.
- Removed retired Godot/O3DE release assets and corrected their reference-only status.
- Added `/mcp list` as an alias of `/mcp status`.

<a id="v2-3-3"></a>
<a id="reverie-cli-v233---reverie-ui-sdk-bridge-and-plugin-releases"></a>

## v2.3.3 — 2026-05-04

### Desktop and SDK

- Connected Plugins, Settings, Chats, Automations, Search, and Chat to real SDK actions.
- Unified Desktop colors, responsive controls, streaming batches, and bounded transcript rendering.
- Added plugin lifecycle, session-management, and settings bridge actions.
- Added shared CLI and GUI settings metadata, validation, and persistence.
- Added local file-backed automations with Windows Task Scheduler integration.

### Releases

- Added main-branch core and plugin release builds with stale Godot/O3DE asset removal.
- Added remote plugin manifests, fallback asset discovery, and offline local scans.

<a id="v2-3-2"></a>
<a id="reverie-cli-v232---nvidia-profiles-and-global-config-reliability"></a>

## v2.3.2 — 2026-05-02

### Providers and CLI

- Added model-specific NVIDIA request profiles, context budgets, and thinking controls.
- Added NVIDIA catalog support for GLM-5.1/5.2, DeepSeek V4, Kimi K2.6, and Mistral Medium 3.5.
- Removed deprecated MiniMax M2.5 and Kimi K2 Thinking catalog entries.
- Added ModelScope through the Anthropic SDK with a built-in model catalog.
- Fixed global model persistence, workspace-config saves, and output-token clamping.
- Restored global configuration as the default unless workspace mode is explicitly enabled.
- Improved cold-start context indexing, streaming stability, and footer redraws.
- Added project-wide coding guardrails and a simpler tool list.
- Added harness closure states, recovery playbooks, and dirty-workspace awareness.

### Gamer and Plugins

- Added plugin-local MMD Tools for PMD/PMX models, VMD motion, and VPD poses.
- Added the Game Models plugin and `/plugins models` planning, download, selection, and inspection commands.
- Added the Blender authoring workbench and `/blender` source, export, preview, and registry workflows.
- Improved humanoid scaffolds with fused body cores and continuity reports.
- Added production-character facial deformation, skinning stress actions, material maps, and import contracts.
- Added automatic Blender repair queues, repair history, and visual QA reports.
- Added stylized character blockouts with clothing, hair, weapons, and export wiring.
- Added headless Blockbench validation and glTF export.
- Added historical Godot/O3DE delivery adapters and runtime plugins.
- Removed Unity/Unreal runtime adapters from Gamer planning.
- Added text-to-image diagnostics, Live2D readiness reports, and stricter atlas validation.
- Moved plugin SDK/runtime resources into the portable plugin depot.
- Replaced application icons with transparent PNG and ICO assets.

<a id="v2-3-1"></a>
<a id="reverie-cli-v231---base-reverie-subagents"></a>

## v2.3.1 — 2026-04-19

### Subagents

- Added base-Reverie Subagent rosters with model selection, stable colors, and lifecycle metadata.
- Added `/subagent`, `/subagents`, and bounded delegation through the `subagent` tool.
- Added inheritance of the active mode's rules, tools, MCP services, plugins, and Skills.
- Restricted Subagents to base Reverie and blocked nested delegation.
- Added colored Subagent ownership labels to live and completed tool output.

<a id="v2-3-0"></a>
<a id="reverie-cli-v230---harness-runtime-audit-and-prompt-run-stability-upgrade"></a>

## v2.3.0 — 2026-04-15

### Prompt Execution

- Added one-shot `reverie -p` execution with optional mode selection.
- Added structured prompt reports, persistent harness snapshots, and `/doctor history`.
- Added verification classification and sanitized headless output.
- Added harness recovery guidance with workspace and external-capability context.

### Modes and Documentation

- Updated Atlas to route simple tasks back to base Reverie.
- Updated Writer to clarify creative briefs before long-form generation.
- Added one-shot follow-up handling for Writer and Spec-Driven.
- Added Harness Engineering documentation and consolidated Gamer guide navigation.

<a id="v2-2-0"></a>
<a id="reverie-cli-v220---large-scale-3d-game-generation-upgrade"></a>

## v2.2.0 — 2026-04-11

### Gamer

- Added large-scale production profiles, vertical-slice contracts, and regional release forecasts.
- Added party, elemental, world-streaming, commission, and regional-objective data contracts.
- Added generated Godot runtime data and HUD summaries for the expanded systems.
- Added party-scale, runtime-coverage, and transition-budget checks.
- Improved repeated planning with cached reference intelligence scans.
- Fixed duplicate live tool logs and repeated finished-command output.

<a id="v2-1-24"></a>
<a id="reverie-cli-v2124---tui-stability-and-build-flow-cleanup"></a>

## v2.1.24 — 2026-04-09

### Fixes

- Fixed duplicate selector panels and unstable model-picker redraws in Windows terminals.
- Fixed the invalid PyInstaller `--specpath` argument when building from the spec file.
- Kept build outputs, caches, and runtime temporary files inside the project.
- Added build-window pauses on success and failure.

<a id="v2-1-21"></a>
<a id="reverie-cli-v2121---tui-performance-streaming-controls-and-settings-upgrade"></a>
<a id="reverie-cli-v2121---squad-search-upgrade"></a>

## v2.1.21 — 2026-04-04

### TUI and Settings

- Added live tool-output panels and a `Ctrl+T` task drawer.
- Improved streaming transcript density and Markdown rendering.
- Added `/settings`, tool-output styles, and explicit thinking visibility controls.
- Added automatic migration of missing output-style settings.
- Improved shared SSE parsing, Windows command execution, and UTF-8 BOM retrieval.

### Gamer Squad Search

- Added vanguard, suppressor, anchor, and boss-anchor squad roles.
- Added alert search duration, anchor points, and persistent regional search behavior.
- Added ranged-response positioning and local anchor defense.
- Connected generated squad contracts to the Godot enemy runtime.

<a id="v2-1-20"></a>
<a id="reverie-cli-v2120---alert-network-upgrade"></a>

## v2.1.20 — 2026-04-04

### Gamer

- Added regional alert-network contracts and world-graph guard networks.
- Added enemy alert propagation and converging reinforcements.
- Added regional networks for Starter Ruins, Cloudstep Basin, and Echo Watch.
- Connected patrol routes to shared alert responses.

<a id="v2-1-19"></a>
<a id="reverie-cli-v2119---patrol-route-upgrade"></a>

## v2.1.19 — 2026-04-04

### Gamer

- Added region-aware patrol routes and world-graph patrol lanes.
- Added shared Godot patrol data and local guard-route ownership.
- Added regional sweep routes with archetype-based combat tuning.
- Fixed region-specific HUD purification counts as patrol populations expand.

<a id="v2-1-18"></a>
<a id="reverie-cli-v2118---regional-encounter-upgrade"></a>

## v2.1.18 — 2026-04-04

### Gamer

- Added defender encounters in secondary regions and shared enemy archetypes.
- Added combat-gated basin and observatory objectives.
- Added relay-defense and elite-backed spire encounters.
- Fixed frontier enemies affecting root-shrine progression and regional HUD counts.

<a id="v2-1-17"></a>
<a id="reverie-cli-v2117---region-objective-upgrade"></a>

## v2.1.17 — 2026-04-04

### Gamer

- Added playable regional objectives with world-graph links and saved completion state.
- Added persistent Basin Insight and Watch Resonance rewards.
- Connected regional rewards to combat, movement, and stamina tuning.
- Added current-region objectives and progress to the HUD.

<a id="v2-1-16"></a>
<a id="-reverie-cli-v2116--region-travel-upgrade"></a>

## v2.1.16 — 2026-04-03

### Gamer

- Added multi-region Godot layouts and gateway-driven travel.
- Added region-specific spawns, return gateways, landmarks, and NPC placement.
- Added save/load support for active and discovered regions.
- Added regional activation and travel progress to the HUD.

<a id="v2-1-15"></a>
<a id="-reverie-cli-v2115--detour-reward-upgrade"></a>

## v2.1.15 — 2026-04-03

### Gamer

- Added optional elite detours and combat-gated reward caches.
- Added runtime reward sites and saved encounter or reward completion.
- Connected detour rewards to guard, movement, and stamina tuning.
- Fixed optional elites blocking critical-path shrine completion.

<a id="v2-1-14"></a>
<a id="-reverie-cli-v2114--encounter-director-upgrade"></a>

## v2.1.14 — 2026-04-03

### Gamer

- Added encounter sequencing and a generated encounter director.
- Added melee, ranged, and multi-phase guardian pattern libraries.
- Added phase-aware boss timing, lunges, bursts, and pressure.
- Added active-encounter HUD summaries and saved boss-phase state.

<a id="v2-1-13"></a>
<a id="-reverie-cli-v2113--guard-loop-upgrade"></a>

## v2.1.13 — 2026-04-03

### Gamer

- Added guard, perfect-guard timing, stamina costs, and damage reduction.
- Added source-aware melee and projectile blocking with counter-poise feedback.
- Added guard-state HUD indicators and perfect-guard counter windows.

<a id="v2-1-12"></a>
<a id="reverie-cli-v2112---reverie-gamer-guided-quest-arc-and-gateway-priming"></a>

## v2.1.12 — 2026-04-03

### Gamer

- Added guided quest stages from meeting the guide through shrine activation.
- Added NPC briefings, gateway unlocks, and saved quest progression.
- Connected NPC anchors and region gateways to explicit arc progress.
- Added active quest-stage progress to the Godot HUD.

<a id="v2-1-11"></a>
<a id="reverie-cli-v2111---reverie-gamer-guardian-finale-and-boss-encounter-template"></a>

## v2.1.11 — 2026-04-03

### Gamer

- Added the Shrine Warden archetype and shrine-guardian finale encounter.
- Added boss tiers, burst-projectile settings, and phase thresholds.
- Added phase escalation and radial boss attacks to the generated Godot runtime.

<a id="v2-1-10"></a>
<a id="reverie-cli-v2110---reverie-gamer-region-gateways-and-npc-anchors"></a>

## v2.1.10 — 2026-04-03

### Gamer

- Added interactive NPC anchors and region gateways to generated Godot scenes.
- Added NPC, gateway, active-arc, and Reverie Engine route contracts.
- Added expansion-route and anchor summaries to the runtime HUD.

<a id="v2-1-9"></a>
<a id="reverie-cli-v219---reverie-gamer-continuity-expansion-backlog-and-resume-state"></a>

## v2.1.9 — 2026-04-03

### Gamer

- Added durable content-expansion plans, expansion backlogs, and resume-state artifacts.
- Added region, NPC, and quest-arc seeds for Reverie Engine and Godot.
- Added continuity snapshots and a dedicated production-plan lane.
- Connected project planning and slice generation to persistent continuation data.

<a id="v2-1-8"></a>
<a id="reverie-cli-v218---reverie-gamer-prompt-compiler-runtime-registry-and-3d-slice-builder"></a>

## v2.1.8 — 2026-04-03

### Gamer

- Added prompt compilation, scope estimation, runtime selection, and vertical-slice generation.
- Added request, production-plan, runtime-registry, system-specification, and task-graph artifacts.
- Added a data-driven Godot third-person slice with save/load, quests, progression, enemies, and shrine objectives.
- Added melee and ranged combat, lock-on, skills, dash invulnerability, and combat feedback.
- Added deterministic subsystem packets, dependency ordering, and slice readiness scores.
- Updated Gamer discovery and prompts to use the complete planning-to-slice workflow.

<a id="v2-1-7"></a>
<a id="reverie-cli-v217---tool-discovery-upgrade-mode-aware-tool-browser-prompt-slimming-and-snapshot-removal"></a>

## v2.1.7 — 2026-04-03

### Discovery and TUI

- Added `tool_catalog`, `skill_lookup`, and direct MCP resource listing or reading.
- Added shared tool metadata, aliases, mode-aware discovery, and result-size budgets.
- Added a searchable `/tools` browser with recommendations and mode previews.
- Improved prompt compactness, command styling, and selector resizing.
- Fixed retrieval-context fallback, legacy Atlas filename encoding, and redundant Atlas confirmation.

### Removed

- Removed automatic workspace snapshots and project-copy backups from the active runtime.
- Removed snapshot paths from active cleanup and configuration guidance.

<a id="v2-1-6"></a>
<a id="reverie-cli-v216---codex-style-skills-support-single-file-gamer-runtime-integration-and-runtime-packaging-cleanup"></a>

## v2.1.6 — 2026-03-30

### Skills and Gamer

- Added `SKILL.md` discovery, explicit `$skill-name` injection, and automatic Skill matching.
- Added `/skills` with nested-repository discovery and executable-root storage.
- Added primitive glTF generation and preview renders.
- Added playblast, frame-sequence, and encoded video export with optional bundled FFmpeg.
- Added Ren'Py import, executable menu conditions, stage actions, and audio effects.
- Updated one-file packaging to include Gamer, modeling, Ren'Py, and video modules.

### Configuration and Build

- Standardized MCP persistence on `.reverie/mcp.json` with legacy-file compatibility.
- Fixed build-time test invocation and retained the noninteractive executable sanity check.
- Removed the tracked test directory from that historical distribution.

<a id="v2-1-5"></a>
<a id="reverie-cli-v215---reverie-gamer-modeling-pipeline-engine-cleanup-and-blockbenchashfox-integration"></a>

## v2.1.5 — 2026-03-28

### Modeling

- Added `game_modeling_workbench` and `/modeling` for setup, registry sync, starter assets, and imports.
- Added source/runtime model directories, preview renders, and model registries.
- Added a Gamer-only Ashfox MCP entry with optional live-editor integration.
- Added model-aware engine inspection, validation, packaging, and resource loading.
- Standardized `reverie_engine` with `reverie_engine_lite` as a compatibility alias.
- Removed external-reference modeling bridges and root-level helper scripts.

<a id="v2-1-4"></a>
<a id="reverie-cli-v214---llm-first-rotation-context-intelligence-mcp-and-provider-refresh"></a>

## v2.1.4 — 2026-03-27

### Context and Modes

- Added persisted Atlas research and document-driven implementation settings.
- Added model-authored session handoffs, automatic rotation, repair, and retry backoff.
- Improved task-oriented retrieval, plain-text fallback, Git history, and memory ranking.
- Added legacy Atlas mode aliases and clearer runtime storage boundaries.

### MCP, Providers, and TUI

- Added stdio, streamable HTTP, and legacy SSE MCP transports.
- Added dynamic MCP tools and interactive server management.
- Improved Codex catalogs, proxy URL normalization, and Gemini relay models.
- Fixed NVIDIA system-message ordering and model-specific request payloads.
- Improved streaming formatting, token estimates, diff previews, and selector performance.
- Reused saved NVIDIA credentials in Computer Controller mode.
- Removed the Iflow source and its commands, proxy, and configuration.

<a id="v2-1-3"></a>
<a id="reverie-cli-v213---computer-controller-mode-switching-and-context-intelligence"></a>
<a id="reverie-cli-v213---post-release-updates-still-v213---reverie-gamer-production-upgrade--reverie-engine-lite"></a>

## v2.1.3 — 2026-03-15

### Desktop Control and Context

- Added explicit Computer Controller mode with screenshot, pointer, keyboard, scroll, and drag actions.
- Added NVIDIA provider management and in-session mode switching for other modes.
- Improved repository-first prompts, session memory recall, and optional LSP integration.
- Fixed provider payload parsing and standardized Codex context metadata.

### Gamer Update — 2026-03-16

- Added blueprint planning, project scaffolding, playtest analysis, and telemetry tools.
- Added the built-in Reverie Engine Lite runtime with 2D, 2.5D, and 3D samples.
- Added `/engine`, `/blueprint`, `/scaffold`, and `/playtest` commands.
- Expanded asset, narrative, NPC, statistics, simulation, and configuration tools.
- Updated Gamer prompts for playable-first implementation and repeated verification.

<a id="v2-1-2"></a>
<a id="reverie-cli-v212---workspace-sandbox--command-audit"></a>

## v2.1.2 — 2026-03-14

### Safety

- Restricted file and asset operations to the active workspace.
- Added audited command allowlists and blocked arbitrary shells or unsafe operators.
- Hardened archive extraction against path traversal.
- Disabled automatic image-generation dependency installation by default.
- Restored safe .NET scaffolding with project-local home, package caches, and temporary files.
- Added `/clean` for workspace memory, cache, and audit data while preserving configuration and rules.

<a id="v2-1-1"></a>
<a id="reverie-cli-v211---command-flow-ux-and-memory-upgrade"></a>

## v2.1.1 — 2026-03-12

### TUI and Providers

- Improved help, settings, selectors, tool cards, narrow layouts, and persistent streaming input.
- Added direct Codex switching, reasoning selection, and simplified command flows.
- Improved Gemini personal-account login, Code Assist bootstrap, and thought-signature preservation.
- Added official Gemini bundle fallback for OAuth token refresh and clearer authentication failures.
- Fixed draft preservation after normal completion or interruption.
- Improved session-memory handoff, secret handling, and configuration writes.

<a id="v2-1-0"></a>
<a id="reverie-cli-v210---session-memory--reliability"></a>

## v2.1.0 — 2026-02-27

### Memory and Runtime

- Added session snapshots, cross-session memory indexing, and stronger session rotation.
- Improved provider payload handling, Context Engine indexing, and CLI reliability.

### Updates — 2026-03-04

- Fixed Python 3.14 packaging, web-search fallback, and image-runtime dependency retries.
- Improved prompt and tool-call reliability.

### Updates — 2026-03-09

- Added native Gemini CLI and Codex relay commands with endpoint overrides.
- Fixed Codex model catalogs and added reasoning-depth selection.
- Improved message and tool-call sanitization for relay compatibility.

### Updates — 2026-03-10

- Added four-level Codex reasoning labels and structured live tool cards.

### Updates — 2026-03-11

- Fixed `/codex thinking` and expanded searchable help with subcommands and examples.
- Added a richer settings dashboard and reduced startup or selector redraw work.
- Fixed narrow-terminal layouts while preserving normal scrollback and wheel scrolling.
- Added Escape interruption, live follow-up input, and multiline editing improvements.
- Hardened OAuth secret handling and standardized Codex context metadata.
- Refreshed welcome panels, response headers, tool cards, and command completion.

<a id="v2-0-4"></a>
<a id="-reverie-cli-v204--provider-relay-fix--enhancement"></a>

## v2.0.4 — 2026-02-22

### Providers

- Added native OAuth credentials, endpoint discovery, and DashScope-compatible fallback.
- Fixed Qwen model context lengths and credential-cache priority.
- Added real-time token usage with warning colors.

<a id="v2-0-3"></a>
<a id="-reverie-cli-v203--critical-fixes--enhanced-context-management"></a>

## v2.0.3 — 2026-02-17

### Context and Providers

- Fixed model switching deleting conversation history and context.
- Added request-provider thinking controls and vision-file uploads.
- Added `count_tokens` and real-time context usage indicators.
- Added `/CE` status, compression, information, and statistics commands.
- Improved proactive context guidance and separated tool descriptions from mode prompts.
- Fixed thinking-model suffix handling and API payload sanitization.

<a id="v2-0-2"></a>
<a id="reverie-cli-v202---provider-integration"></a>

## v2.0.2 — 2026-02-15

### Providers

- Added direct provider integration with local credential discovery and refresh.
- Added reverse-proxy compatibility and simplified provider setup.

<a id="v2-0-1"></a>
<a id="-reverie-cli-v201--text-to-image-integration--stability-fixes"></a>

## v2.0.1 — 2026-02-13

### Images

- Added `text_to_image` with configured model selection and explicit model paths.
- Added image-runtime configuration, migration, and embedded generation resources.
- Added advanced generation-option passthrough.
- Fixed duplicate input-tool registration, fallback model-path resolution, and canonical mode values.

<a id="v2-0-0"></a>
<a id="-reverie-cli-v200--reverie-gamer-mode--game-dev-toolchain"></a>

## v2.0.0 — 2026-02-04

### Gamer

- Added Reverie-Gamer with a GDD-first workflow and RPG-focused design tools.
- Added story, asset, packaging, balance, simulation, statistics, level, and configuration tools.
- Added phased tasks with priorities, dependencies, estimates, and blockers.
- Added Lua/GDScript context parsing and game-context summaries.
- Added `/mode`, `/gdd`, and `/assets` commands.

<a id="v1-4-1"></a>
<a id="-reverie-cli-v141--advanced-context-engine--nexus-integration"></a>

## v1.4.1 — 2026-01-17

### Context and Workflow

- Added semantic indexing, dependency graphs, commit-history indexing, and unified context management.
- Added Nexus phase tracking, persistent task state, and checkpoint recovery.
- Added file checkpoints, rollback selection, version history, and retention cleanup.
- Added timestamp-based session names and metadata.
- Updated Writer prompts to require outline review before drafting.
- Added keyboard navigation, search, paging, and cancellation to TUI selectors.

<a id="v1-4-0"></a>
<a id="-reverie-cli-v140--reverie-ant-autonomous-agentic-enhancement"></a>

## v1.4.0 — 2026-01-12

### Ant and Context

- Updated Ant prompts for task decomposition, planning, implementation, and verification phases.
- Added documented `task.md`, `implementation_plan.md`, and `walkthrough.md` artifact workflows.
- Expanded Context Engine guidance for decisions, patterns, and artifact reuse.
- Improved task-boundary reporting and user-review request semantics.
- Fixed agent identity to consistently use Reverie.

<a id="v1-3-1"></a>
<a id="-reverie-cli-v131--thinking-display-update"></a>

## v1.3.1 — 2026-01-04

### Thinking Display

- Added streamed reasoning display with distinct purple typography and status indicators.
- Added parsing for `reasoning_content`, `thinking`, and thinking-boundary markers.
- Added thinking-specific theme helpers and decorations.

<a id="v1-3-0"></a>
<a id="-reverie-cli-v130--dreamscape-update"></a>

## v1.3.0 — 2025-12-28

### Dreamscape

- Added the Dreamscape palette across CLI banners, panels, tables, and Markdown.
- Improved prompts, command completion, settings, and tool-output presentation.
- Fixed fragmented streams, duplicate responses, and end-token handling.
- Centralized theme management and simplified streaming formatters.

<a id="early-tag-baseline"></a>

## v1.2.5 — 2025-12-26 (Tagged Baseline, Release Unverified)

### Recorded Baseline

- Recorded symbol indexing, dependency retrieval, tool calling, streaming, TUI code display, and session or Git context in the tagged README.
