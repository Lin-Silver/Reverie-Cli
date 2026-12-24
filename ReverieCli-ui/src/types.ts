import type {ContextWatchState,SemanticResourcesState,SkillRecord,SkillsState,PluginRecord as NativePluginRecord} from './generated/core-types';
export type {SkillRecord,PinnedSkillsState,SkillsState} from './generated/core-types';

export type ViewId = "chat" | "tools" | "rats" | "tasks" | "subagents" | "skills" | "plugins" | "recovery" | "settings" | "context" | "markets" | "connectors";

export interface SubagentSpecRecord {
  id: string;
  name: string;
  enabled: boolean;
  color: string;
  mode: string;
  created_at: string;
  updated_at: string;
  model_ref: Record<string, unknown>;
}

export interface SubagentRunRecord {
  run_id: string;
  subagent_id: string;
  task_id: string;
  status: string;
  started_at: string;
  ended_at: string;
  summary: string;
  error: string;
  log_path: string;
}

export interface SubagentsState {
  available: boolean;
  agents: SubagentSpecRecord[];
  runs: SubagentRunRecord[];
}

export interface SubagentRunLog {
  run: SubagentRunRecord;
  subagent: Partial<SubagentSpecRecord>;
  model: { model?: string; display_name?: string; provider?: string };
  assignment: string;
  events: Array<Record<string, unknown>>;
}

export type RatsPermission = "read" | "project" | "edit" | "asset" | "ai" | "run" | "build";

export interface RatsCompactTool {
  key: string;
  name: string;
  category: string;
  summary: string;
  permission: string;
  flags: string[];
  schema: string | null;
}

export interface RatsProviderSelection {
  providerId: string;
  executable: string;
  permissions: RatsPermission[];
  discoveryRoot?: string;
}

/** Deprecated compatibility view for pre-provider-neutral packaged Desktop clients. */
export interface RatsEngineSelection {
  executable: string;
  permissions: RatsPermission[];
}

export interface RatsServiceRecord {
  serviceId: string;
  providerId: string;
  serviceKind: string;
  product: string;
  productVersion: string;
  executable: string;
  pid: number;
  endpoint: string;
  protocol: string;
  descriptorPath: string;
  catalogRevision: string;
  nativeToolCount: number;
  startedUtc: string;
  probeLatencyMs: number;
  enabled: boolean;
  connection: "connected" | "available" | "unreachable";
  sessionActive: boolean;
  permissions: RatsPermission[];
  /** The contract identifier the service published, or the assumed pre-contract default. */
  contract?: string;
  /** Permission classes the live service declared, which may exceed this build's list. */
  declaredPermissions?: string[];
  permissionToolCounts?: Record<string, number>;
  features?: string[];
  constraints?: string[];
  limits?: Record<string, number>;
  tools: RatsCompactTool[];
  loadedToolNames: string[];
  error: string;
}

export interface RatsProviderRecord {
  providerId: string;
  product: string;
  serviceKind: string;
  /** Every kind this provider answers for; `serviceKind` is the first of them. */
  serviceKinds?: string[];
  label?: string;
  permissions?: RatsPermission[];
  toolTags?: string[];
  /** True for a provider read from the settings file, false for a compiled-in one. */
  custom?: boolean;
}

/**
 * One user-declared provider, exactly as the core stores and returns it.
 *
 * Data only, never callables: the core builds the executable and process
 * validators from these fields. `discoveryRoot` holds path *segments* relative
 * to the provider executable's own directory, because a descriptor is only
 * trusted inside the root its own declared executable resolves to.
 */
export interface RatsCustomProviderDefinition {
  schema: "reverie.rats.custom-provider/1";
  providerId: string;
  product: string;
  label: string;
  serviceKinds: string[];
  /**
   * Not narrowed to `RatsPermission`: the core keeps any well-shaped class name
   * so a provider can declare a class this build was never compiled with.
   */
  permissionClasses: string[];
  toolTags: string[];
  discoveryRoot: string[];
  executableIdentity: "path" | "product_name";
  executableProductNames: string[];
  executableError: string;
}

export interface RatsDiagnosticEntry {
  timestampUtc: string;
  level: "info" | "warning" | "error";
  event: string;
  serviceId?: string;
  providerId?: string;
  operation?: string;
  reason?: string;
  path?: string;
  durationMs?: number;
  count?: number;
}

export interface RatsTaskRecord extends Record<string, unknown> {
  provider_id: string;
  service_id: string;
  task_id: string;
  tool: string;
  status?: Record<string, unknown>;
  events?: Array<Record<string, unknown>>;
}

export interface RatsState {
  protocol: "reverie.rtp/1";
  stateVersion?: number;
  settingsVersion?: number;
  statePath: string;
  diagnosticsPath: string;
  discoveryRoots: string[];
  configuredDiscoveryRoots: string[];
  /** Optional while older packaged cores still expose only enabledEngines. */
  enabledProviders?: RatsProviderSelection[];
  enabledEngines?: RatsEngineSelection[];
  supportedProviders: RatsProviderRecord[];
  /** User-declared providers only. Optional while an older packaged core is in use. */
  customProviders?: RatsCustomProviderDefinition[];
  customProviderSchema?: string;
  customProviderLimit?: number;
  services: RatsServiceRecord[];
  scanDurationMs: number;
  rejectedDescriptorCount: number;
  diagnostics: RatsDiagnosticEntry[];
  updatedAt: string;
}

export interface CoreInfo {
  implementation?: "rust" | "python";
  version: string;
  interface_version: string;
  release_status: string;
}

export interface WorkspaceState {
  project_root: string;
  project_name: string;
  project_data_dir: string;
  config_path: string;
  mode: string;
  active_source: string;
  active_model: ActiveModel | null;
  index_ready: boolean;
  context_engine?: {
    ready: boolean;
    indexing: boolean;
    files: number;
    symbols: number;
    progress: number;
    label: string;
    automatic_retrieval: boolean;
    revision?:number;
    semantic?:SemanticResourcesState;
    watcher?:ContextWatchState;
    semantic_index_error?:string;
    semantic_index?:{generation:number;revision:number;resource_digest:string;vectors:number;contract_version:number}|null;
  };
}

export interface ActiveModel {
  id: string;
  /** Native may report null for models without a profile; older replies omit this key. */
  profile_id?: string | null;
  display_name: string;
  provider: string;
}

export interface ReasoningOption {
  id: string;
  label: string;
  description?: string;
}

export interface ReasoningCapability {
  control: "none" | "effort" | "toggle" | "fixed" | "provider-managed" | string;
  options: ReasoningOption[];
  value: string;
}

export interface ModelRecord {
  selectable?: boolean;
  unavailable_reason?: string;
  id: string;
  profile_id?: string;
  model?: string;
  display_name: string;
  description: string;
  transport?: string;
  context_length?: number | null;
  max_output_tokens?: number | null;
  vision: boolean;
  tool_calling: boolean;
  /** Provider catalog claim for display only, not an effective capability or verification. */
  tool_calling_declaration?: { source: "provider_catalog"; supported: boolean };
  thinking: boolean;
  base_url?: string;
  configured?: boolean;
  reasoning: ReasoningCapability;
  /** `standard` models only: request path override. */
  endpoint?: string;
  /** `standard` models only: whether a key is available, including from the environment (never its value). */
  api_key_configured?: boolean;
  api_key_env?: string;
  api_key_source?: "config" | "env" | "none";
  /** `standard` models only: extra request headers. */
  custom_headers?: Record<string, string>;
}

export interface ConfigField {
  key: string;
  label: string;
  kind: "text" | "secret" | "url" | "path" | "choice" | "bool" | "int" | "float";
  choices?: string[];
  labels?: Record<string, string>;
  optional?: boolean;
  multiline?: boolean;
  min?: number;
  max?: number;
}

export interface CustomProviderFormat {
  id: string;
  label: string;
  description: string;
}

export interface CustomProviderRecord {
  id: string;
  name: string;
  base_url: string;
  models_url: string;
  format: string;
  format_label: string;
  enabled: boolean;
  active: boolean;
  /** Masked for display; the raw key never leaves the core. */
  api_key_masked: string;
  api_key_configured: boolean;
  api_key_source: "config" | "env" | "none";
  api_key_env?: string;
  selected_model_id: string;
  selected_model_display_name: string;
  max_context_tokens: number;
  max_tokens: number;
  supports_vision: boolean;
  /** Thinking mode is on by default for custom providers. */
  thinking: boolean;
  reasoning_effort?: string;
  /** Context limits the user has confirmed, keyed by lowercased model id. */
  model_context_limits: Record<string, number>;
  models_synced_at: number;
  models: CustomProviderModel[];
  /** Present when the record saved but its catalog call failed. */
  sync_error?: string;
}

export interface CustomProviderModel extends ModelRecord {
  /** Tokens the user confirmed for this model, or 0 when never asked. */
  context_limit: number;
  /** True until the user has confirmed this model's context limit once. */
  needs_context_limit: boolean;
  /** What to prefill when asking for the limit. */
  suggested_context_limit: number;
}

export type ProviderProbeStatus =
  | "online"
  | "empty"
  | "unauthorized"
  | "throttled"
  | "offline"
  | "error"
  | "unconfigured"
  | "not-probed";

export interface ProviderProbe {
  key: string;
  name: string;
  kind: "builtin" | "custom";
  source: string;
  provider_id: string;
  format_label: string;
  base_url: string;
  key_state: string;
  key_hint: string;
  active: boolean;
  enabled: boolean;
  probeable: boolean;
  probe_note: string;
  status: ProviderProbeStatus;
  latency_ms: number | null;
  model_count: number;
  detail: string;
  probe: string;
}

export interface ModelSource {
  id: string;
  display_name: string;
  active: boolean;
  selected_model_id: string;
  selected_profile_id?: string | null;
  selected_reasoning?: ReasoningCapability;
  models: ModelRecord[];
  config_fields?: ConfigField[];
  config?: {
    values: Record<string, unknown>;
    configured_secrets: Record<string, boolean>;
  };
  catalog_live?: boolean;
  catalog_stale?: boolean;
  catalog_status?: "live" | "stale" | "unavailable";
  catalog_fetched_at?: string | null;
  catalog_error?: string | null;
  modalities?: {
    live: boolean;
    llm: number;
    tti: number;
    ttv: number;
  };
  custom_providers?: CustomProviderRecord[];
  custom_provider_formats?: CustomProviderFormat[];
  /**
   * Set on the per-provider entries the picker synthesizes from
   * `custom_providers`; never sent by the core. See `model-sources.ts`.
   */
  custom_provider_id?: string;
}

export interface ModelSourcesState {
  active_source: string;
  active_model: ActiveModel | null;
  sources: ModelSource[];
}

export type ModelSelectionUpdate =
  | { model: ModelRecord; config?: ModelSource['config']; provider?: undefined }
  | { model: CustomProviderModel; provider: Pick<CustomProviderRecord,
      'id' | 'enabled' | 'selected_model_id' | 'selected_model_display_name' | 'max_context_tokens' |
      'max_tokens' | 'supports_vision' | 'thinking' | 'reasoning_effort'> };

/** One text-to-image model within a source's catalog (see desktop_catalog.py). */
export interface ImageModelRecord {
  /** Origin of the returned catalogue metadata; not a generation test. */
  metadata_source?: "provider_catalog" | "configured_default";
  /** Native media catalogue entries are not capability-tested. */
  capability_verified?: false;
  id: string;
  display_name: string;
  description: string;
  supports_edit: boolean;
  input_modalities: string[];
  output_modalities: string[];
  supported_sizes: string[];
  default_size: string;
  /** Local ComfyUI models only: whether the checkpoint file exists on disk. */
  exists: boolean;
}

export interface ImageModelSource {
  /** Persisted catalogue connection key matches; does not establish live availability. */
  catalog_current?: boolean;
  id: string;
  display_name: string;
  active: boolean;
  enabled: boolean;
  selected_model_id: string;
  api_key_available: boolean;
  requires_api_key: boolean;
  configured_count: number;
  models: ImageModelRecord[];
}

export interface ActiveImageModel {
  id: string;
  display_name: string;
  source: string;
  supports_edit: boolean;
}

export interface ImageModelSourcesState {
  /** Existing field/code migration notices. Older catalogues may omit them. */
  diagnostics?: { field: string; code: string }[];
  active_source: string;
  active_model: ActiveImageModel | null;
  sources: ImageModelSource[];
}

export interface SessionInfo {
  id: string;
  name: string;
  created_at: string;
  updated_at: string;
  message_count: number;
}

export interface ToolRecord {
  name: string;
  description: string;
  kind: "built-in" | "mcp" | "runtime-plugin" | string;
  category: string;
  aliases: string[];
  tags: string[];
  traits: string[];
  required: string[];
  properties: string[];
  supported_modes: string[];
}

export interface SessionListState {
  current_session_id: string;
  unread_session_ids?: string[];
  archive_states?: Record<string,boolean>;
  owners?: Record<string,{assistant_id?:'aio';workspace?:string}>;
  items: SessionInfo[];
}

export interface SessionMessage {
  role: "system" | "user" | "assistant" | "tool" | string;
  content: unknown;
  name?: string;
  tool_call_id?: string;
  reasoning_content?: string;
  thinking?: unknown;
  reasoning?: unknown;
  analysis?: unknown;
  tool_calls?: Array<{
    id?: string;
    type?: string;
    function?: { name?: string; arguments?: string | Record<string, unknown> };
  }>;
}

/** One retained interrupted run/kind stream, not a completed message. */
export interface InterruptedSessionStream {
  session_id: string;
  run_id: string;
  kind: string;
  content: string;
  /** Raw stored timestamp of the last retained fragment. */
  updated_at: string;
  interrupted: true;
}

export interface SessionState {
  revision?: string | number;
  total?: number;
  before?: number | null;
  config_error?: string;
  /** Older JSON-backed session replies can omit this list. */
  interrupted_streams?: InterruptedSessionStream[];
  pending_steering?: Array<{ id: string; run_id: string; text: string; run_state: string }>;
  id: string;
  name: string;
  created_at: string;
  updated_at: string;
  messages: SessionMessage[];
  metadata: Record<string, unknown>;
}

export interface SettingItem {
  name: string;
  key: string;
  kind: string;
  section?: string;
  experimental?: boolean;
  choices?: Array<string | number>;
  labels?: Record<string, string>;
  descriptions?: Record<string, string>;
  description: string;
  command?: string;
  value: unknown;
  min?: number;
  max?: number;
  step?: number;
  trusted?: boolean;
}

export interface SettingsState {
  items: SettingItem[];
  config_path: string;
  workspace_mode: boolean;
  media?: MediaConfigurationState;
}

/** Public projection from continuation06 media_settings::inspect; never contains a key value. */
export type MediaSection = "text_to_image" | "text_to_video";
export interface MediaConnectionState {
  enabled: boolean;
  api_format: "openai" | "agnes";
  base_url: string;
  default_model: string;
  api_key_env: string;
  has_api_key: boolean;
}
export interface MediaConfigurationState {
  text_to_image: MediaConnectionState;
  text_to_video: MediaConnectionState;
  diagnostics: Record<string, unknown>[];
  migration: { required: boolean; config_digest: string };
}

export interface PluginRecord extends Partial<Pick<NativePluginRecord,'description'|'active_sha256'|'approval_profile_sha256'|'hooks_enabled'|'auto_update'|'previous_sha256'|'source'|'candidates'>> {
  id: string;
  name: string;
  family: string;
  version: string;
  status: string;
  status_label: string;
  enabled: boolean;
  trusted: boolean;
  protocol_status: string;
  protocol_label: string;
  tool_count: number;
  command_count: number;
  skill_count: number;
  entry_path: string;
  install_dir: string;
}

export interface PluginsState {
  revision?: number;
  summary: Record<string, unknown>;
  records: PluginRecord[];
}

export interface SkillDetail extends SkillRecord {
  body: string;
  metadata: Record<string, unknown>;
}

export interface CommandRecord {
  /** Native help inventory fields, not Desktop execution permission; older receipts may omit them. */
  available?: boolean;
  status?: "native" | "migration_pending";
  surface?: "terminal" | "cli";
  id: string;
  command: string;
  section: string;
  summary: string;
  detail: string;
  overview: string;
  examples?: string[];
  aliases?: string[];
}

export interface CommandsState {
  /** Reported catalog state; availability does not mean all legacy topics have migrated. */
  available?: boolean;
  status?: "partial";
  mode?: string | null;
  /** Counts apply to frozen legacy topics, not additional native catalog entries. */
  legacy_topics?: { total: number; native: number; migration_pending: number };
  sections: string[];
  items: CommandRecord[];
}

export interface CheckpointRecord {
  id: string;
  session_id: string;
  description: string;
  created_at: string;
  message_count: number;
  file_checkpoints: string[];
}

export interface OperationRecord {
  id: string;
  operation_type: string;
  timestamp: string;
  description: string;
  file_operation?: { file_path?: string; operation?: string } | null;
  tool_call?: { tool_name?: string; success?: boolean } | null;
}

export interface FileChange {
  path: string;
  operation: string;
  timestamp: string;
  diff: string;
  additions: number;
  deletions: number;
  unavailable: boolean;
  truncated: boolean;
}

export interface RecoveryState {
  legacy?: {
    session_id: string;
    recoverable: false;
    truncated: boolean;
    checkpoints: {
      id: string;
      created_at: string;
      message_count: number;
      recoverable: false;
      diagnostics: string[];
      source_sha256: { meta: string; messages: string | null };
    }[];
  };
  available?: boolean;
  session_id?: string;
  revision?: number;
  diagnostic?: { code?: string; [key: string]: unknown };
  journals?: { id: string; checkpoint_id: string; status: string; paths: string[]; error_count: number }[];
  summary: Record<string, unknown>;
  checkpoints: CheckpointRecord[];
  operations: OperationRecord[];
}

export interface DesktopState {
  capabilities?: { actions: string[] };
  protocol_version: number;
  core: CoreInfo;
  workspace: WorkspaceState;
  models: ModelSourcesState;
  settings: SettingsState;
  sessions: SessionListState;
  plugins: PluginsState;
  skills: SkillsState;
  commands: CommandsState;
  recovery: RecoveryState;
}

export interface PromptResult {
  success: boolean;
  state?: string;
  prompt: string;
  output_text: string;
  thinking_text: string;
  error: string;
  mode: string;
  model_display_name: string;
  provider_label: string;
  session_id: string;
  session_name: string;
  /** Native run identity; older replies may omit it. */
  run_id?: string;
  duration_seconds: number;
  ui_events: Array<Record<string, unknown>>;
  activity_events: Array<Record<string, unknown>>;
}

export type TurnSegment =
  | { kind: "assistant" | "reasoning"; text: string }
  | { kind: "activity"; events: Array<Record<string, unknown>> }
  | { kind: "view"; view: ViewSegment };

/** Opaque handle to one stored interactive view revision. Never carries HTML or
 *  a filesystem path -- the bytes live in the kernel's restricted ViewStore and
 *  are only ever fetched through the authoritative `getView` core action. */
export interface ViewRef {
  sessionId: string;
  viewId: string;
  revision: number;
}

/** A view's place on the turn timeline. `summary`/`title` are the degradation
 *  text shown before (or instead of) the live view; `status` flips to "error"
 *  when the kernel reported a `view_error` or the host could not resolve it. */
export interface ViewSegment extends ViewRef {
  title: string;
  summary: string;
  status: "ready" | "error";
  error?: string;
  replacesViewId?: string;
  createdAt?: string;
  schemaVersion?: number;
}

/** One persisted display-state revision for a view, as the kernel's ViewStore
 *  keeps it. Opaque to the host: the renderer owns its shape. */
export interface ViewStateEnvelope {
  revision: number;
  state: Record<string, unknown>;
  updated_at: string;
}

/** What the renderer receives for a resolved view: the model-safe reference plus
 *  the opaque `reverie-view:` url the host bound and the policy it was bound
 *  under. It NEVER carries a filesystem path -- the main process strips the
 *  authoritative directory/entry/viewsRoot before this crosses the IPC boundary
 *  (see electron/view-resolve.ts). */
export interface ResolvedViewRef extends ViewRef {
  /** Private host-to-frame hydration; never part of a ViewRef or model transcript. */
  mcpApp?: { toolInput: Record<string, unknown>; toolResult: Record<string, unknown> } | null;
  interactionId?: string;
  callableTools?: string[];
  toolCalls?: { callId: string; status: string }[];
  title: string;
  summary: string;
  mimeType: string;
  policyId: string;
  url: string;
  schemaVersion?: number;
  createdAt?: string;
  replacesViewId?: string | null;
  state: ViewStateEnvelope | null;
}

export interface LiveTurn {
  stopped?: boolean;
  historyMessageCount?: number;
  userText: string;
  attachments?: Array<{ name: string; relativePath: string; size: number }>;
  assistantText: string;
  reasoningText: string;
  events: Array<Record<string, unknown>>;
  error: string;
  startedAt?: number;
  segments?: TurnSegment[];
  resumed?: boolean;
}

export interface TaskListEntry {
  id: string;
  name: string;
  state: string;
  indent: number;
}

/** One category of the next request's token budget (system prompt, history, etc.). */
export interface TokenFilters { start?: string; end?: string; project?: string; session?: string; model?: string }
export interface TokenPrice { currency: "USD" | "CNY"; input: number; cached_input: number; output: number; per_tokens?: number; updated_at?: string }
export interface TokenTotals {
  calls: number;
  input_tokens: number;
  uncached_input_tokens: number;
  cached_input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  api_calls: number;
  /** Native report: subset of API-reported calls, not an additional count. */
  mcp_sampling_calls?: number;
  mixed_calls: number;
  local_calls: number;
  historical_calls: number;
  unknown_cache_calls: number;
  /** Known provider-reported reasoning subtotal, already included in output_tokens. */
  reasoning_tokens?: number;
  /** Native coverage: requests without reported reasoning telemetry; absent on older receipts. */
  unknown_reasoning_calls?: number;
  /** Number of included Anthropic requests, independent of cache telemetry. */
  anthropic_calls?: number;
  /** Anthropic-only known cache-creation input subtotal, already included in input_tokens. */
  anthropic_cache_creation_tokens?: number;
  /** Included Anthropic requests with unreported cache creation; other protocols are not counted. */
  unknown_anthropic_cache_creation_calls?: number;
  unpriced_calls: number;
  costs: Record<string, number>;
  total_sources?: Partial<Record<"api" | "derived" | "unknown", number>>;
}
export interface TokenModelTotals extends TokenTotals { model_key: string; model: string; name: string; provider: string; price: TokenPrice | null }
export interface TokenDailyTotals extends TokenTotals { date: string }
export interface TokenModelOption { id: string; name: string; provider: string }
export interface TokenStatisticsData {
  filters: TokenFilters;
  totals: TokenTotals;
  models: TokenModelTotals[];
  daily: TokenDailyTotals[];
  /** Stored prices only. A model with no saved price has no key in this map. */
  prices: Partial<Record<string, TokenPrice>>;
  options: {
    projects: Array<{ id: string; name: string; path: string }>;
    sessions: Array<{ id: string; session_id: string; name: string; project_id: string; project_name: string }>;
    models: TokenModelOption[];
  };
  excluded_historical_calls: number;
  warnings: string[];
  timezone: "UTC";
}

export interface ContextUsageSegment {
  key: string;
  tokens: number;
  messages: number;
  share: number;
}

/** Live context-window accounting for the active session, from the agent's own
 *  next-request payload. Mirrors ReverieAgent.describe_context_usage(). */
export interface ContextUsage {
  usage_source?: "api" | "mixed";
  api_baseline?: { tokens: number; estimated_tokens: number; api_tokens?: number; history_hashes?: string[]; system_hash?: string };
  tokenizer: { name: string; label: string; exact: boolean; detail: string };
  total_tokens: number;
  max_tokens: number;
  remaining_tokens: number;
  percentage: number;
  overhead_tokens: number;
  segments: ContextUsageSegment[];
  estimated_segments?: ContextUsageSegment[];
  system_hash?: string;
  heaviest_message?: { role: string; index: number; tokens: number; preview: string };
  reasoning_tokens: number;
  payload_message_count: number;
  history_message_count: number;
  history_limit: number;
  compaction_tokens: number;
  rotation_tokens: number;
}

export interface DesktopPaths {
  pluginStartupEvents?: Record<string,unknown>[];
  desktopExecutable?: string;
  desktopBuild?: {version:string;id:string;builtAt:string;platform:string;arch:string;source_sha?:string|null;source_dirty?:boolean|null} | null;
  projectRoot: string;
  kernelPath: string;
  coreAppRoot: string;
  runtimeRoot: string;
}
