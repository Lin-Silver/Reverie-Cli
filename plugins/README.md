# Runtime Plugin Source Tree

> Scope checked on 2026-12-12: current native plugin lifecycle is in [plugins.rs](../ReverieCli-rs/crates/core/src/plugins.rs). Source-plugin `-RC` protocol and historical Python `/plugins deploy/run/models` examples below are separate from the current Rust terminal command family; use its [CLI reference](../docs/CLI_COMMANDS.md). The public [plugins-latest API](https://api.github.com/repos/Lin-Silver/Reverie-Cli/releases/tags/plugins-latest) currently lists three EXEs and one manifest; this inventory check did not run those programs.

Plugins in Reverie CLI are portable software/runtime bundles, not another user-facing prompt layer beside Skills or MCP. They help users deploy and run heavyweight local environments beside `reverie.exe`, while protocol-ready plugin executables can also expose focused `rc_*` tools to the AI.

## Directory Roles

- `ReverieCli-py/reverie/plugin/` (historical Python manager; native manager is `ReverieCli-rs/crates/core/src/plugins.rs`)
  Main-process discovery, manifest parsing, protocol handshakes, dynamic `rc_*` tool exposure, and `/plugins` command integration.
- `plugins/<plugin-id>/`
  Source for one official or optional runtime plugin before packaging.
- `dist/.reverie/plugins/<plugin-id>/`
  Installed plugin/runtime depot used by packaged or source-checkout runs.
- `dist/.reverie/plugins/<plugin-id>/runtime/`
  Portable SDK/runtime payloads created by a plugin executable or `/plugins deploy`.

## Installed package descriptions

The description in the Plugins view belongs to the selected inventory row. If a version is active, the native row describes that version; otherwise the row can describe a candidate. Selecting a different version in the candidate picker does not change the row's description. Desktop labels it **Package-declared description (unverified)** and shows it as plain text. It is the package's own wording, not a marketplace review, proof of publisher identity, or permission to run anything. Trust and enablement are separate settings.

For repeated or blank names, compare the full package IDs shown in the list. **Inventory entry N** is a fallback for a row without a usable native ID; it is a position in this inventory, not a permanent ID. **Unknown (code)** means the status code is not recognized. **Result unconfirmed** means the status is missing or the other fields do not support its `ready` claim. Neither label means the package is enabled.

SDK clients can read `plugins.records[].description` from `listPlugins` or `record.description` from `inspectPlugin`. The field is optional: an older response or a package without usable text may omit it. A missing description is not an error; leave it out of the UI rather than showing an empty label. The native projection also omits declarations over 2,048 UTF-8 bytes and those with control characters other than tab or line endings.

Verification for this field is limited to source review and synthetic checks. A same-build native serialization and type-generation run, and a live Electron check, are still pending.

## Official Plugins

There are three official Reverie runtime plugins: Blender, Game Models, and Ren'Py. The optional glTF Validator catalog entry and retained legacy engine
executables are separate from these three plugin sources.

- `plugins/blender/`
  Official Blender Portable plugin. Its packaged `reverie-blender.exe` embeds `blender-5.1.1-windows-x64.zip`, can unpack it on demand with `rc_blender_ensure_runtime` or `/plugins deploy blender`, and can clone MMD Tools into its plugin-local `addons/` folder for PMD/PMX/VMD/VPD import workflows. Enabling the plugin also registers its bundled RuiC Card Skill for source-preserving browser/OBS 2D avatars, layered illustration/cards and reference-guided humanoid authoring.
- `plugins/game_models/`
  Game auxiliary model depot manager for plugin-local Python venvs, HuggingFace model snapshots/caches, 8GB-VRAM deployment planning, selectable model profiles, and guarded heavy-model downloads.
- `plugins/renpy/`
  Optional external Ren'Py SDK manager for native lint, compile, and distribution. Reverie Engine owns `.rpy` inspection, outlining, validation, and migration.

## Plugin Release

Compiled official plugins use the dedicated `plugins-latest` GitHub Release, separate from the core/desktop Release. Changes under `plugins/` or the shared plugin protocol trigger the plugin workflow, which rebuilds all three official Windows x64 executables, validates their `-RC` handshakes, and prepares `plugins-manifest.json`. A push builds candidate artifacts; the current plugin publish job requires a manual workflow run on `main`. Rust core candidate builds do not publish a core/desktop prerelease on every push. The Ren'Py plugin has a compiled build entry; its external SDK is installed on demand. Live2D/Cubism is no longer distributed as an official plugin, and Cubism SDK/Core files are not bundled.

## Fixed Protocol

Every runnable runtime plugin should support:

- `<plugin-entry> -RC`
  Return the Reverie CLI handshake JSON.
- `<plugin-entry> -RC-CALL <command> <json-arguments>`
  Execute one plugin command and return a JSON result.

When a command has `"expose_as_tool": true`, Reverie can surface it as `rc_<plugin>_<command>`. Empty `include_modes` means the command is available in every mode unless `exclude_modes` blocks it.

Handshake payloads may also include `skills`, `system_prompt`, and `mcp_servers`. `mcp_servers` are transient MCP server definitions owned by an enabled and trusted plugin; Reverie normalizes them into the existing MCP schema and overlays them at runtime without writing them into the user's `.reverie/mcp.json`.

A Skill can set `metadata.resource_dir` to its persistent package directory
inside that plugin's installation. Reverie retains plugin ownership and
enable/trust gating while allowing `skill_lookup read_resource` to read text
files confined to that package. Resources outside the plugin folder are rejected.

## Blender Flow

1. Build `plugins/blender/dist/reverie-blender.exe`.
2. Install the plugin into `dist/.reverie/plugins/blender/`.
3. Run `/plugins deploy blender` or call `rc_blender_ensure_runtime`.
4. For MMD assets, call `rc_blender_ensure_mmd_tools` once or let `rc_blender_import_mmd_model` prepare it automatically.
5. Run `/plugins run blender`, `rc_blender_run_script`, `rc_blender_import_mmd_model`, or the built-in `blender_modeling_workbench`.

The Blender zip is a build input for the plugin executable. It should not need to remain as a separate file in the installed `dist/.reverie/plugins/blender/` depot after packaging.

MMD Tools is cloned from `https://github.com/MMD-Blender/blender_mmd_tools.git` into `dist/.reverie/plugins/blender/addons/blender_mmd_tools/`. The plugin sets Blender user config and Python paths to plugin-local folders when probing or launching Blender, so this does not require a global Blender add-on install.

## Game Model Flow

1. Build `plugins/game_models/dist/reverie-game-models.exe`.
2. Install the plugin into `dist/.reverie/plugins/game_models/`.
3. Run `/plugins deploy game_models` or call `rc_game_models_prepare_environment`.
4. Run `/plugins models plan ram=24 vram=8` or call `rc_game_models_deployment_plan` before downloads.
5. Run `/plugins models select trellis-text-xlarge profile=low_vram download` or call `rc_game_models_select_model` when choosing a model/profile.
6. Call `rc_game_models_download_model` with `dry_run=true` first, then download only models that fit the local hardware profile.

Model snapshots, caches, and virtual environments must stay inside `dist/.reverie/plugins/game_models/` unless the user explicitly registers an external model path.

## Galgame Plugin Flow

Reverie-Gamer should propose creative direction, routes, systems, asset contracts, and verification plans. Specialized visual-novel execution belongs in plugins:

1. Use the built-in `reverie_engine` tool for Ren'Py inspection, outlining, parser validation, import, and migration. Install `plugins/renpy/` only when native SDK lint, compile, or distribution is required.
2. Keep Ren'Py runtime artifacts, generated MCP helpers, and engine-specific docs under `dist/.reverie/plugins/<plugin-id>/`.
3. Use built-in TTI/TTV tools for still CG, backgrounds, mood images, and short video inserts.
