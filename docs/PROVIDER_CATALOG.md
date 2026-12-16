# Provider model catalogs


## Rust 3.0 source and inventory boundary

Current native connection/configuration behavior is owned by [config.rs](../ReverieCli-rs/crates/core/src/config.rs), [provider_catalog.rs](../ReverieCli-rs/crates/core/src/provider_catalog.rs), source-specific modules and [custom_providers](../ReverieCli-rs/crates/core/src/custom_providers). Provider files are stored beside the owning config in `Providers/`; manual models use `Manual Models.json`. A conversation keeps a stable selection/reference; connection credentials and live inventory have their own ownership.

Use a current explicit catalog refresh and actual model response to check availability. A bundled model row, HTTP inventory or successful loopback test does not prove an external account supports tools, streaming, image/video or the same reasoning options. Native Gemini transport is implemented in Rust HTTP code; the Google Gen AI SDK references in the retained Python section do not describe the Rust runtime.

Exact TTL/retry/selection/restart behavior must be bound to the current candidate; separate candidates' successful checks are not one common release pass. Current remaining gates are in [the task index](../tasks/rust-3.0/README.md).

## Python 2.5.5 catalog and transport reference

The following source behavior and dated provider observations belong to the Python baseline. Named external models and fields can change; no live model request was made in this documentation audit.

For AIhubMix, Agnes, SenseNova, ModelScope, NVIDIA, OpenCode and custom providers,
the last successful `/models` response is the authoritative inventory for that
connection. A successful refresh replaces the entire previous list, including
when the new list is empty. Failed requests and malformed responses retain the
last successful inventory. Built-in catalogs are fallbacks only when no successful
inventory exists for the current endpoint and credential.

Provider connection settings and inventories live in `Providers/<NAME>.json`,
next to the global or workspace `config.json` that references them. Each workspace
with its own configuration has its own `Providers` directory. Manual model
profiles live in `Providers/Manual Models.json`. The main file holds application
settings, provider references, and the active model source.

Reverie migrates inline provider settings and custom inventory files in the older
`profiles` directory on load. It writes the new provider files before replacing
the index and keeps `config.pre-providers.json.bak` beside migrated canonical
configs. An older executable needs the original configuration layout.

The inventory is saved in the provider profile with a `model_catalog` connection
key. The key hashes the normalized catalog URL and credential. Custom providers
also include their API format. Changing the endpoint or credential associates
future inventories with a new connection key.
Custom model context limits entered by the user still override API context limits.

Use **Refresh catalog** in the desktop model picker to discover new models.
Explicit refreshes and provider availability probes save successful inventories.
Opening the picker and selecting a model use the saved inventory or built-in
fallback. The desktop applies the selected model and reasoning to the catalogs
already in memory. If a selected model disappears from a successful inventory,
the source uses an available model from that inventory. An empty inventory has
no usable runtime model. A newly added custom provider still requires a model choice.
Codex retains its own discovery mechanism. The Gemini source and compatible
Gemini providers list models through the Google Gen AI SDK.
OpenCode, SenseNova, Gemini and custom provider commands use the local catalog
when a supplied model query matches. Opening their full CLI selector or entering
an unfamiliar model query can refresh that provider. A successful OpenCode
inventory takes precedence over its built-in catalog setting. Agnes classifies
live chat models by their declared output modalities.

## SenseNova Messages API

SenseNova inference uses the Anthropic-compatible Messages API for all chat
models, including the Flash Lite model. The SDK receives the root URL
`https://token.sensenova.cn` and sends `POST /v1/messages` with Bearer authentication.
Existing root, `/v1` and `/v1/chat/completions` settings normalize to that root.
Model discovery continues to use `GET /v1/models`.

Messages use native Anthropic content blocks and tool schemas. Tool replies are
sent as `tool_result` blocks; signed thinking blocks are preserved for subsequent
turns. The non-thinking choice sends `thinking.type=disabled`. Models exposing an
effort control use `thinking.type=adaptive` with `output_config.effort`; other
reasoning models retain provider-managed defaults. OpenAI-only sampling fields
are not added to Messages requests.
Kimi K3 requires temperature `1`, so its saved configuration and request use
that value. GLM-5.3 rejects explicitly disabling thinking; its requests retain
the provider's thinking defaults even if the source previously selected an
off mode for another model.
SenseNova currently emits `content: null` in the initial streaming message. The
SenseNova stream adapter normalizes that initial value to `[]` before the SDK
accumulates content blocks, preserving the remaining events and SDK lifecycle.

The updated built-in chat fallback contains `deepseek-v4-flash`, `deepseek-flash`,
`glm-5.2`, `glm-5.3`, `kimi-k3`, `sensenova-6.8-flash-lite` and `sensenova-6.8-flash`.
Image-output models stay out of the chat selector. The live list always takes
precedence over these fallback IDs and metadata.

Official compatibility reference:
[SenseNova Skills FAQ](https://github.com/OpenSenseNova/SenseNova-Skills/blob/main/docs/faq_CN.md).
