use crate::{
    Kernel, Result, models, modes,
    provider::{ProviderClient, ToolCall},
};
use reverie_platform::ToolResult;
use reverie_protocol::{PromptResult, Reply, Request};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod extensions;
pub use extensions::PendingExtension;
mod catalog;
mod custom_catalog;
mod model_catalog;
mod provider_probe;
pub use catalog::{tool_catalog, tool_catalog_for};
pub use custom_catalog::PendingCustomOperation;
pub use model_catalog::PendingModelRefresh;
mod aio;
pub use aio::PendingAioDecision;
mod approval;
mod atlas;
mod attachments;
mod browser;
mod computer;
mod context;
pub(crate) mod history;
mod language;
mod mcp_apps;
mod mcp_callbacks;
mod mcp_content;
mod media;
mod media_catalog;
pub use media_catalog::PendingMediaRefresh;
mod child_runtime;
mod component_policy;
mod memory;
mod memory_management;
mod memory_projection;
mod model_context;
mod output;
mod pending;
mod plugin_agents;
mod plugin_commands;
mod plugin_tool;
pub use plugin_tool::PendingPluginCall;
mod questions;
mod rats;
pub(crate) mod recovery;
mod recovery_control;
mod recovery_write;
mod retrieval;
mod steering;
mod subagent_queries;
mod thinking_tool;
mod view_execution;
mod views;
pub use view_execution::{PendingSessionViews, PendingViewCall, PendingViewState};
#[cfg(test)]
mod tests;
pub use context::PendingCompaction;
pub(crate) use context::frequency_usage as describe_compaction_policy;
pub(crate) use context::usage as describe_context_usage;

pub type EventSink = Arc<dyn Fn(Value) + Send + Sync>;

fn lock<T>(value: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    value
        .lock()
        .map_err(|_| "Kernel state lock was poisoned.".into())
}

struct Waiter {
    sender: oneshot::Sender<Value>,
    options: Option<Vec<(String, String)>>,
    once_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PausePhase {
    Running,
    Waiting,
    Paused,
}

pub struct RunControl {
    pub cancel: CancellationToken,
    commit_gate: Arc<Mutex<()>>,
    output: output::OutputFence,
    pause_phase: Mutex<PausePhase>,
    pause_changed: tokio::sync::Notify,
    pub session_id: String,
    pub project_root: PathBuf,
    assistant: bool,
    approvals: Mutex<HashMap<String, Waiter>>,
    approval_ready: tokio::sync::Notify,
    questions: Mutex<HashMap<String, Waiter>>,
    shutdown_question: AtomicBool,
    pause_for_resume: AtomicBool,
}

impl RunControl {
    fn for_run(run: &Run) -> Arc<Self> {
        Arc::new(Self {
            cancel: CancellationToken::new(),
            commit_gate: Default::default(),
            output: Default::default(),
            pause_phase: Mutex::new(PausePhase::Running),
            pause_changed: Default::default(),
            session_id: run.session.clone(),
            project_root: run.root.clone(),
            assistant: run.assistant,
            approval_ready: Default::default(),
            approvals: Mutex::new(HashMap::new()),
            questions: Mutex::new(HashMap::new()),
            shutdown_question: Default::default(),
            pause_for_resume: Default::default(),
        })
    }

    fn request_cancel(&self) -> Result<()> {
        self.request_cancel_with_resume(false)
    }

    fn request_cancel_with_resume(&self, retain: bool) -> Result<()> {
        let _commit = lock(&self.commit_gate)?;
        if !self.cancel.is_cancelled() {
            self.shutdown_question.store(false, Ordering::SeqCst);
            self.pause_for_resume.store(retain, Ordering::SeqCst);
            self.output.cancel(&self.cancel)?;
            self.pause_changed.notify_one();
        }
        Ok(())
    }

    fn request_shutdown(&self) -> Result<()> {
        let _commit = lock(&self.commit_gate)?;
        if !self.cancel.is_cancelled() {
            self.shutdown_question
                .store(!lock(&self.questions)?.is_empty(), Ordering::SeqCst);
            self.output.cancel(&self.cancel)?;
            self.pause_changed.notify_one();
        }
        Ok(())
    }

    fn request_pause(&self) -> Result<(&'static str, bool)> {
        let _commit = lock(&self.commit_gate)?;
        let mut phase = lock(&self.pause_phase)?;
        match *phase {
            PausePhase::Running => {
                *phase = PausePhase::Waiting;
                self.pause_changed.notify_one();
                Ok(("waiting_pause", true))
            }
            PausePhase::Waiting => Ok(("waiting_pause", false)),
            PausePhase::Paused => Ok(("paused", false)),
        }
    }

    fn request_continue(&self) -> Result<bool> {
        let _commit = lock(&self.commit_gate)?;
        let mut phase = lock(&self.pause_phase)?;
        let changed = *phase != PausePhase::Running;
        *phase = PausePhase::Running;
        if changed {
            self.pause_changed.notify_one();
        }
        Ok(changed)
    }

    async fn pause_at_boundary(
        &self,
        mut on_state: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<()> {
        let mut announced_paused = false;
        loop {
            if self.cancel.is_cancelled() {
                return Err("Run cancelled while paused.".into());
            }
            let changed = self.pause_changed.notified();
            let phase = {
                let mut phase = lock(&self.pause_phase)?;
                if *phase == PausePhase::Waiting {
                    *phase = PausePhase::Paused;
                }
                *phase
            };
            match phase {
                PausePhase::Running => {
                    if announced_paused {
                        on_state("running")?;
                    }
                    return Ok(());
                }
                PausePhase::Waiting => unreachable!("waiting phase is converted at the boundary"),
                PausePhase::Paused => {
                    if !announced_paused {
                        on_state("paused")?;
                        announced_paused = true;
                    }
                }
            }
            tokio::select! {
                _ = self.cancel.cancelled() => return Err("Run cancelled while paused.".into()),
                _ = changed => {}
            }
        }
    }
}

struct Run {
    acceptance_review: bool,
    steering: Option<Arc<steering::Inbox>>,
    steering_message_ids: std::collections::HashSet<String>,
    child: Option<crate::subagents::ChildPolicy>,
    plugin_agent: Option<Arc<plugin_agents::CapturedAgent>>,
    plugin_agents: tokio::sync::OnceCell<Arc<plugin_agents::CapturedAgents>>,
    subagents: tokio::sync::OnceCell<Arc<crate::subagents::SubagentManager>>,
    execution_slot: Mutex<Option<crate::subagents::ExecutionLease>>,
    session: String,
    session_name: String,
    id: String,
    root: PathBuf,
    execution_root: PathBuf,
    data: PathBuf,
    grants: Mutex<Option<crate::permissions::Grants>>,
    app: PathBuf,
    model: Value,
    config: Value,
    messages: Vec<Value>,
    prompt: String,
    no_index: bool,
    history_count: usize,
    rules: String,
    store: Arc<Mutex<crate::session::SessionStore>>,
    recovery: recovery::RecoveryRun,
    context: Option<Arc<Mutex<reverie_context::ContextEngine>>>,
    context_key: PathBuf,
    monitor_configuration: PathBuf,
    skills: Mutex<Arc<crate::skills::SkillCatalog>>,
    skill_pins: crate::skills::SkillPins,
    writer_project: Mutex<Option<Value>>,
    wstyle_snapshot: Mutex<Value>,
    assistant: bool,
    desktop_allowed: bool,
    plugins: Vec<Arc<crate::plugins::PluginLease>>,
    plugin_command: Option<plugin_commands::Invocation>,
    mcp_servers: Vec<crate::mcp::ServerConfig>,
    mcp_diagnostics: Vec<Value>,
    mcp_discovery_timeout_ms: u64,
    mcp: Mutex<Option<Arc<crate::mcp::McpSnapshot>>>,
    rats_definitions: Mutex<Option<(u64, bool, Vec<Value>)>>,
    mcp_app_tools: Mutex<HashMap<String, crate::mcp::McpCallLease>>,
    mcp_content: Mutex<HashMap<String, Vec<Value>>>,
    context_outputs: Mutex<model_context::Outputs>,
    local_browser: tokio::sync::OnceCell<browser::Component>,
    desktop: computer::RunDesktop,
    semantic: Option<Arc<crate::semantic_resources::ModelVersion>>,
    semantic_error: Option<String>,
    reasoning: String,
    thinking_guard: thinking_tool::Guard,
    activities: Vec<Value>,
    context_operations: Mutex<VecDeque<context::DeferredContext>>,
    resume_question: Option<questions::InterruptedQuestion>,
    memory_user: Option<String>,
    memory_seen: Mutex<std::collections::HashSet<String>>,
    memory_code: Vec<Value>,
    language_sink: Mutex<Option<EventSink>>,
    view_events: Mutex<HashMap<String, Value>>,
}

impl Run {
    fn command_cwd(&self, args: &Value) -> PathBuf {
        let cwd = std::path::Path::new(args["cwd"].as_str().unwrap_or("."));
        let relative = if self.root != self.execution_root {
            cwd.strip_prefix(&self.root).unwrap_or(cwd)
        } else {
            cwd
        };
        self.execution_root.join(relative)
    }

    async fn pause_at_tool_boundary(
        &self,
        control: &RunControl,
        emit: &impl Fn(Value),
    ) -> Result<()> {
        control
            .pause_at_boundary(|state| {
                lock(&self.store)?.set_running_state(&self.session, &self.id, state)?;
                emit(json!({"type":"run.control","state":state}));
                Ok(())
            })
            .await
            .map_err(|error| {
                if control.cancel.is_cancelled() {
                    "Run cancelled before tool execution.".into()
                } else {
                    error
                }
            })
    }
}

pub struct PendingRun {
    run: Run,
    control: Arc<RunControl>,
}

#[derive(Clone)]
pub struct KernelHost {
    child_managers: Arc<Mutex<HashMap<String, child_runtime::ManagerEntry>>>,
    execution_slots: crate::subagents::ExecutionSlots,
    pub(crate) kernel: Arc<Mutex<Kernel>>,
    active: Arc<Mutex<HashMap<String, Arc<RunControl>>>>,
    steering: Arc<Mutex<HashMap<String, Arc<steering::Inbox>>>>,
    clients: Arc<Mutex<HashMap<String, Arc<ProviderClient>>>>,
    market_jobs: Arc<Mutex<HashMap<String, CancellationToken>>>,
    plugin_jobs: Arc<Mutex<HashMap<String, CancellationToken>>>,
    startup_projects: Arc<Mutex<std::collections::HashSet<PathBuf>>>,
    mcp: Arc<crate::mcp::McpRuntime>,
    mcp_callbacks: Arc<mcp_callbacks::Callbacks>,
    media: Arc<tokio::sync::OnceCell<crate::media_generation::MediaClient>>,
    lsp: Arc<crate::lsp::LspRuntime>,
    browsers: Arc<browser::Browsers>,
    browser_component: Option<PathBuf>,
    connectors: Arc<Mutex<Option<Arc<crate::connectors::ConnectorManager>>>>,
    aio: Arc<Mutex<Option<modes::aio::AioStore>>>,
    aio_last_decision: Arc<Mutex<Option<Instant>>>,
    pub(crate) context_jobs: Arc<Mutex<HashMap<String, Arc<crate::context_jobs::ContextControl>>>>,
    pub(crate) context_cancel: CancellationToken,
    rats: Arc<crate::rats::RatsRuntime>,
    rats_shutdown: CancellationToken,
}

impl Kernel {
    pub(crate) fn dispatch_rats_action(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        rats::handle_action(&self.rats, action, payload, &|| false)
    }
}

impl KernelHost {
    pub fn new(kernel: Kernel) -> Self {
        let rats = kernel.rats.clone();
        Self {
            rats,
            kernel: Arc::new(Mutex::new(kernel)),
            child_managers: Arc::new(Mutex::new(HashMap::new())),
            execution_slots: crate::subagents::ExecutionSlots::new(),
            active: Arc::new(Mutex::new(HashMap::new())),
            steering: Arc::new(Mutex::new(HashMap::new())),
            clients: Arc::new(Mutex::new(HashMap::new())),
            market_jobs: Arc::new(Mutex::new(HashMap::new())),
            plugin_jobs: Arc::new(Mutex::new(HashMap::new())),
            startup_projects: Arc::new(Mutex::new(std::collections::HashSet::new())),
            mcp: Arc::new(crate::mcp::McpRuntime::new()),
            mcp_callbacks: Arc::new(Default::default()),
            media: Arc::new(Default::default()),
            lsp: Arc::new(crate::lsp::LspRuntime::new()),
            browsers: Arc::new(browser::Browsers::default()),
            browser_component: None,
            connectors: Arc::new(Mutex::new(None)),
            aio: Arc::new(Mutex::new(None)),
            aio_last_decision: Arc::new(Mutex::new(None)),
            context_jobs: Arc::new(Mutex::new(HashMap::new())),
            context_cancel: CancellationToken::new(),
            rats_shutdown: CancellationToken::new(),
        }
    }

    pub fn cancel_all(&self) {
        self.stop_all(false);
    }

    pub fn shutdown(&self) {
        self.stop_all(true);
    }

    fn stop_all(&self, shutdown: bool) {
        if shutdown {
            self.rats_shutdown.cancel();
        }
        self.browsers.close();
        self.context_cancel.cancel();
        self.mcp.cancel_all();
        self.lsp.cancel_all();
        if let Ok(connectors) = self.connectors.lock()
            && let Some(connectors) = connectors.as_ref()
        {
            connectors.cancel_all();
        }
        if let Ok(active) = self.active.lock() {
            for control in active.values() {
                let _ = if shutdown {
                    control.request_shutdown()
                } else {
                    control.request_cancel()
                };
            }
        }
        if let Ok(jobs) = self.context_jobs.lock() {
            for job in jobs.values() {
                job.cancel.cancel();
            }
        }
    }

    pub fn project_root(&self) -> Result<PathBuf> {
        Ok(lock(&self.kernel)?.project_root.clone())
    }

    pub async fn dispatch(&self, request: Request, sink: EventSink) -> Reply {
        if rats::is_action(&request.action) {
            return match rats::dispatch_action(
                self.rats.clone(),
                request.action,
                request.payload,
                self.rats_shutdown.clone(),
            )
            .await
            {
                Ok((kind, fields)) => Reply::new(
                    Some(request.id),
                    kind,
                    fields.as_object().cloned().unwrap_or_default(),
                ),
                Err(error) => Reply::error(request.id, error),
            };
        }
        if Self::is_deferred_connector_action(&request.action) {
            return Reply::error(
                request.id,
                "Connector integration is deferred until after 3.0.",
            );
        }
        if Self::is_custom_action(&request.action) {
            return match self.begin_custom_operation(&request.action, &request.payload) {
                Ok(pending) => pending.complete(request.id).await,
                Err(error) => Reply::error(request.id, error),
            };
        }
        if Self::is_extension_async_action(&request.action) {
            return match self.begin_plugin_operation(&request.action, &request.payload) {
                Ok(pending) => {
                    Box::pin(self.complete_plugin_operation(request.id, pending, sink)).await
                }
                Err(error) => Reply::error(request.id, error),
            };
        }
        if Self::is_context_action(&request.action) {
            return match self.begin_context_job(&request.action, &request.payload) {
                Ok(job) => Box::pin(self.complete_context_job(request.id, job, sink)).await,
                Err(error) => Reply::error(request.id, error),
            };
        }
        let id = request.id.clone();
        let result = match request.action.as_str() {
            "rollbackCheckpoint" => {
                return self
                    .rollback_checkpoint(request.id, &request.payload, sink)
                    .await;
            }
            action @ ("forkSession" | "rewindSession" | "deleteSession" | "deleteSessions") => {
                return match self.begin_session_views(action, &request.payload) {
                    Ok(pending) => self.complete_session_views(id, pending).await,
                    Err(error) => Reply::error(id, error),
                };
            }
            action @ ("getView" | "setViewState" | "updateViewModelContext") => {
                return match self.begin_view_state(action, &request.payload) {
                    Ok(pending) => self.complete_view_state(id, pending).await,
                    Err(error) => Reply::error(id, error),
                };
            }
            action @ ("getLspStatus" | "setLspTrust" | "setLspEnabled") => {
                self.language_action(action, &request.payload, sink).await
            }
            action @ ("refreshImageModelSources" | "refreshVideoModelSources") => {
                match self.begin_media_refresh(action, &request.payload) {
                    Ok(pending) => return pending.complete(id).await,
                    Err(error) => return Reply::error(id, error),
                }
            }
            "stopMediaModelRefresh" => self.stop_media_refresh(&request.payload),
            "probeProviders" => self.probe_providers(&request.payload).await,
            "refreshModelSources" => match self.begin_model_refresh(&request.payload) {
                Ok(pending) => return pending.complete(id).await,
                Err(e) => return Reply::error(id, e),
            },
            action @ ("registerBrowserHost"
            | "unregisterBrowserHost"
            | "completeBrowserRequest"
            | "invalidateBrowserTab") => self.browsers.control(action, &request.payload, sink),
            "refreshMarket" => {
                let refresh = self.refresh_market(&request.payload).await;
                refresh.map(|value| ("market.entries", value))
            }
            "stopMarketRefresh" => (|| -> Result<_> {
                let name = request.payload["market_id"]
                    .as_str()
                    .ok_or("market_id is required.")?;
                let jobs = lock(&self.market_jobs)?;
                let job = jobs
                    .get(name)
                    .ok_or("Marketplace refresh is no longer active.")?;
                job.cancel();
                Ok(("market.control", json!({"market_id":name,"cancelled":true})))
            })(),
            "stopPluginOperation" => self.stop_plugin_operation(&request.payload),
            "cancelConnectorAuthorization" => (|| -> Result<_> {
                let id = request.payload["authorization_id"]
                    .as_str()
                    .ok_or("authorization_id is required.")?;
                self.connector_manager()?.cancel_authorization(id)?;
                Ok((
                    "connector.control",
                    json!({"authorization_id":id,"cancelled":true}),
                ))
            })(),
            "shutdown" => {
                self.shutdown();
                self.close_extensions().await;
                return lock(&self.kernel)
                    .map(|mut kernel| kernel.dispatch(request))
                    .unwrap_or_else(|error| Reply::error(id, error));
            }
            "previewProjectDataDeletion" => (|| -> Result<_> {
                let (kind, mut preview) =
                    lock(&self.kernel)?.preview_project_data_deletion(&request.payload)?;
                let target = preview["project_root"]
                    .as_str()
                    .ok_or("Missing reviewed project path.")?;
                let active_runs = lock(&self.active)?
                    .values()
                    .filter(|run| run.project_root == std::path::Path::new(target))
                    .count();
                preview["active_runs"] = json!(active_runs);
                Ok((kind, preview))
            })(),
            "getSemanticResources" => self.semantic_inventory(),
            "getSubagents" | "getSubagentRunLog" => {
                self.subagent_query(&request.action, &request.payload)
            }
            "getMemoryManagement" => self
                .memory_management_read(&request.payload)
                .await
                .map(|value| ("memory.management", value)),
            "correctMemory" | "deleteMemory" | "importLegacyMemory" => self
                .memory_management_change(&request.action, &request.payload)
                .await
                .map(|value| ("memory.mutation", value)),
            "previewLegacyMemoryImport" => self
                .memory_management_change(&request.action, &request.payload)
                .await
                .map(|value| ("memory.import-plan", value)),
            "stopContextOperation" => self.stop_context_job(&request.payload),
            "runPrompt" => match self.begin_prompt(&request.payload) {
                Ok(pending) => return Box::pin(self.complete_prompt(id, pending, sink)).await,
                Err(error) => return Reply::error(id, error),
            },
            "callPluginTool" => match self.begin_plugin_call(&request.payload) {
                Ok(pending) => return Box::pin(self.complete_plugin_call(id, pending, sink)).await,
                Err(error) => return Reply::error(id, error),
            },
            "callViewTool" => match self.begin_view_call(&request.payload) {
                Ok(pending) => return Box::pin(self.complete_view_call(id, pending, sink)).await,
                Err(error) => return Reply::error(id, error),
            },
            "resumePrompt" => match self.begin_resume(&request.payload) {
                Ok(pending) => return Box::pin(self.complete_prompt(id, pending, sink)).await,
                Err(error) => return Reply::error(id, error),
            },
            "compactContext" => match self.begin_compaction(&request.payload) {
                Ok(pending) => return Box::pin(self.complete_compaction(id, pending, sink)).await,
                Err(error) => return Reply::error(id, error),
            },
            "stopPrompt" => self.stop(&request.payload),
            "steerPrompt" => self.steer(&request.payload),
            "pausePrompt" => self.control_prompt(&request.payload, true, &sink),
            "continuePrompt" => self.control_prompt(&request.payload, false, &sink),
            "resolveApproval" => self.resolve(&request.payload, false),
            "resolveUserInput" => self.resolve(&request.payload, true),
            "recoverConversationRuns" => {
                let active = match lock(&self.active) {
                    Ok(active) => active,
                    Err(error) => return Reply::error(id, error),
                };
                let mut kernel = match lock(&self.kernel) {
                    Ok(kernel) => kernel,
                    Err(error) => return Reply::error(id, error),
                };
                let recovered = (|| -> Result<Value> {
                    kernel.configure_assistant(&request.payload)?;
                    if let Some(root) = request.payload["projectRoot"].as_str() {
                        kernel.configure_project(root)?;
                    }
                    let active = active
                        .iter()
                        .filter(|(_, control)| {
                            control.assistant == kernel.assistant_mode
                                && (kernel.assistant_mode
                                    || control.project_root == kernel.project_root)
                        })
                        .map(|(run_id, _)| run_id.clone())
                        .collect::<Vec<_>>();
                    Ok(json!({"runs":kernel.session_store()?.recover_runs(&active)?}))
                })();
                recovered.map(|value| ("conversation.runs", value))
            }
            "wstyleCommand" => match Box::pin(self.wstyle_command(&request.payload, sink)).await {
                Ok(result) => Ok(("wstyle.result", result)),
                Err(error) => Ok((
                    "wstyle.result",
                    json!({"success":false,"output":"","error":error.to_string(),"data":{},"session_id":request.payload["sessionId"].as_str().unwrap_or("")}),
                )),
            },
            "aioDecision" => match self.begin_aio_decision(&request.payload) {
                Ok(pending) => {
                    return Box::pin(self.complete_aio_decision(request.id, pending, sink)).await;
                }
                Err(error) => return Reply::error(request.id, error),
            },
            action if Self::is_aio_action(action) => self.aio_action(action, &request.payload),
            "exportSession" => {
                lock(&self.kernel).and_then(|kernel| kernel.handle_session_export(&request.payload))
            }
            _ => match lock(&self.kernel) {
                Ok(mut kernel) => {
                    let action = request.action.clone();
                    let mut reply = kernel.dispatch(request);
                    if reply.kind != "error" && action != "shutdown" {
                        if let Err(error) = kernel.sync_current_monitor(&self.context_cancel, sink)
                        {
                            reply
                                .fields
                                .insert("watcher_error".into(), json!(error.to_string()));
                        }
                        let watcher = kernel
                            .monitors
                            .get(&kernel.project_data_dir)
                            .map(|monitor| monitor.status());
                        if let Some(watcher) = watcher {
                            if let Some(target) = reply.fields.get_mut("context_engine") {
                                if action == "getContextStatus" {
                                    // sync_current_monitor can start a new observer. Refresh the
                                    // entire sample rather than grafting newer progress onto it.
                                    if target.get("watcher") != Some(&watcher) {
                                        *target = kernel.context_status();
                                    }
                                } else {
                                    target["watcher"] = watcher.clone();
                                }
                            }
                            if let Some(target) = reply
                                .fields
                                .get_mut("workspace")
                                .and_then(|workspace| workspace.get_mut("context_engine"))
                            {
                                target["watcher"] = watcher.clone();
                            }
                            if let Some(target) = reply
                                .fields
                                .get_mut("state")
                                .and_then(|state| state.get_mut("workspace"))
                                .and_then(|workspace| workspace.get_mut("context_engine"))
                            {
                                target["watcher"] = watcher;
                            }
                        }
                    }
                    return reply;
                }
                Err(error) => return Reply::error(id, error),
            },
        };
        match result {
            Ok((kind, fields)) => Reply::new(
                Some(id),
                kind,
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(id, error),
        }
    }

    pub fn is_deferred_connector_action(action: &str) -> bool {
        matches!(
            action,
            "listConnectors"
                | "discoverConnector"
                | "authorizeConnector"
                | "completeConnectorAuthorization"
                | "cancelConnectorAuthorization"
                | "revokeConnector"
                | "setConnectorApiKey"
                | "clearConnectorCredentials"
        )
    }

    async fn refresh_market(&self, payload: &Value) -> Result<Value> {
        let pending = self.begin_market_refresh(payload)?;
        self.finish_market_refresh(pending).await
    }

    pub fn begin_market_refresh(
        &self,
        payload: &Value,
    ) -> Result<(PathBuf, reverie_protocol::MarketRequest, CancellationToken)> {
        let request: reverie_protocol::MarketRequest = serde_json::from_value(payload.clone())?;
        let app = lock(&self.kernel)?.app_root.clone();
        let token = self.context_cancel.child_token();
        {
            let mut jobs = lock(&self.market_jobs)?;
            if jobs.contains_key(&request.market_id) {
                return Err("This marketplace is already refreshing.".into());
            }
            jobs.insert(request.market_id.clone(), token.clone());
        }
        Ok((app, request, token))
    }

    async fn finish_market_refresh(
        &self,
        (app, request, token): (PathBuf, reverie_protocol::MarketRequest, CancellationToken),
    ) -> Result<Value> {
        let id = request.market_id.clone();
        let result = crate::markets::refresh(&app, request, &token).await;
        lock(&self.market_jobs)?.remove(&id);
        result
    }

    pub async fn complete_market_refresh(
        &self,
        id: Value,
        pending: (PathBuf, reverie_protocol::MarketRequest, CancellationToken),
    ) -> Reply {
        match self.finish_market_refresh(pending).await {
            Ok(value) => Reply::new(
                Some(id),
                "market.entries",
                value.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(id, error),
        }
    }

    fn stop(&self, payload: &Value) -> Result<(&'static str, Value)> {
        if payload
            .get("assistantId")
            .is_some_and(|value| !value.is_null() && value != "aio")
        {
            return Err("Unknown assistant scope.".into());
        }
        let assistant = payload["assistantId"] == "aio";
        let run = payload["runId"].as_str();
        let session = payload["sessionId"].as_str();
        if run.is_none() && session.is_none() {
            return Err("Stopping a prompt requires a run or conversation identity.".into());
        }
        let project = payload["projectRoot"]
            .as_str()
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?;
        let selected = lock(&self.active)?
            .iter()
            .find(|(id, control)| {
                run.is_none_or(|run| run == id.as_str())
                    && session.is_none_or(|session| session == control.session_id)
                    && project
                        .as_ref()
                        .is_none_or(|project| project == &control.project_root)
                    && control.assistant == assistant
            })
            .map(|(id, control)| (id.clone(), control.clone()));
        let (id, control) = selected.ok_or("The selected run is no longer active.")?;
        // Desktop's ordinary Pause closes the active request but preserves a
        // resumable interrupted turn. Explicit stop and AiO keep their contract.
        let retain = !assistant && payload["retainForResume"] == true;
        control.request_cancel_with_resume(retain)?;
        control.output.drain()?;
        Ok((
            "run.control",
            json!({"state":"stopping","run_id":id,"session_id":control.session_id,"project_root":control.project_root}),
        ))
    }

    fn control_prompt(
        &self,
        payload: &Value,
        pause: bool,
        sink: &EventSink,
    ) -> Result<(&'static str, Value)> {
        if payload
            .get("assistantId")
            .is_some_and(|value| !value.is_null() && value != "aio")
        {
            return Err("Unknown assistant scope.".into());
        }
        let run = payload["runId"].as_str();
        let session = payload["sessionId"].as_str();
        if run.is_none() && session.is_none() {
            return Err("Controlling a prompt requires a run or conversation identity.".into());
        }
        let project = payload["projectRoot"]
            .as_str()
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?;
        let assistant = payload["assistantId"] == "aio";
        let active = lock(&self.active)?;
        for (id, control) in active.iter() {
            if run.is_none_or(|run| run == id)
                && session.is_none_or(|session| session == control.session_id)
                && project
                    .as_ref()
                    .is_none_or(|project| project == &control.project_root)
                && control.assistant == assistant
            {
                let (state, changed) = if pause {
                    control.request_pause()?
                } else {
                    ("running", control.request_continue()?)
                };
                let response = json!({"state":state,"run_id":id,"session_id":control.session_id,"project_root":control.project_root});
                if changed {
                    let mut event = response.clone();
                    event["type"] = json!("run.control");
                    if control.assistant {
                        event["assistant_id"] = json!("aio");
                    }
                    sink(event);
                }
                return Ok(("run.control", response));
            }
        }
        Err("The selected run is no longer active.".into())
    }

    fn resolve(&self, payload: &Value, question: bool) -> Result<(&'static str, Value)> {
        let assistant = payload
            .get("assistantId")
            .map(|value| {
                if value.is_null() {
                    Ok(false)
                } else if value == "aio" {
                    Ok(true)
                } else {
                    Err("Unknown assistant scope.")
                }
            })
            .transpose()?;
        let key = if question { "questionId" } else { "approvalId" };
        let id = payload[key]
            .as_str()
            .ok_or("Decision identity is required.")?;
        if question {
            if payload["cancelled"] != true
                && payload["selectedOptionId"].is_null()
                && payload["answer"]
                    .as_str()
                    .is_none_or(|answer| answer.trim().is_empty())
            {
                return Err("Explicit user answer is required.".into());
            }
        } else {
            if !payload["decision"].as_str().is_some_and(|decision| {
                ["once", "session", "project", "global", "deny", "message"].contains(&decision)
            }) {
                return Err("Invalid approval decision.".into());
            }
            if payload["decision"] == "message"
                && payload["message"]
                    .as_str()
                    .is_none_or(|message| message.trim().is_empty())
            {
                return Err("A message decision requires the user's text.".into());
            }
        }
        let project = payload["projectRoot"]
            .as_str()
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?;
        for (run_id, control) in lock(&self.active)?.iter() {
            let _commit = lock(&control.commit_gate)?;
            if payload["sessionId"]
                .as_str()
                .is_some_and(|session| session != control.session_id)
            {
                continue;
            }
            if project
                .as_ref()
                .is_some_and(|project| project != &control.project_root)
                || payload["runId"].as_str().is_some_and(|run| run != run_id)
                || assistant.is_some_and(|assistant| assistant != control.assistant)
                || control.cancel.is_cancelled()
            {
                continue;
            }
            let waiting = if question {
                &control.questions
            } else {
                &control.approvals
            };
            let mut waiting = lock(waiting)?;
            if let Some(waiter) = waiting.get(id) {
                if !question
                    && waiter.once_only
                    && matches!(
                        payload["decision"].as_str(),
                        Some("session" | "project" | "global")
                    )
                {
                    return Err("This approval cannot be saved; allow once or deny.".into());
                }
                let mut decision = payload.clone();
                if question
                    && payload["cancelled"] != true
                    && let Some(selected) = payload
                        .get("selectedOptionId")
                        .filter(|value| !value.is_null())
                {
                    let selected = selected
                        .as_str()
                        .ok_or("selectedOptionId must be a string.")?;
                    let (option, label) = waiter
                        .options
                        .as_ref()
                        .and_then(|options| options.iter().find(|(option, _)| option == selected))
                        .ok_or("Selected option does not belong to this pending question.")?;
                    if let Some(answer) = payload.get("answer").filter(|value| !value.is_null())
                        && answer.as_str() != Some(label)
                    {
                        return Err("Selected option and answer text disagree.".into());
                    }
                    decision["selectedOptionId"] = json!(option);
                    decision["answer"] = json!(label);
                }
                let waiter = waiting.remove(id).unwrap();
                waiter
                    .sender
                    .send(decision)
                    .map_err(|_| "Decision request is no longer active.")?;
                if !question {
                    control.approval_ready.notify_one();
                }
                return Ok((
                    if question {
                        "user.resolved"
                    } else {
                        "approval.resolved"
                    },
                    json!({if question{"question_id"}else{"approval_id"}:id,"decision":payload["decision"]}),
                ));
            }
        }
        Err("Decision identity is unknown or no longer pending.".into())
    }

    pub fn is_mode_async_action(action: &str) -> bool {
        matches!(action, "wstyleCommand" | "aioDecision")
    }

    async fn text_model(
        &self,
        model: &Value,
        configuration: &Value,
        messages: &[Value],
        cancel: &CancellationToken,
        emit: &impl Fn(Value),
        require_complete: bool,
    ) -> Result<String> {
        let proxy = configuration["api_proxy"].as_str().unwrap_or("").to_owned();
        let client = {
            let mut clients = lock(&self.clients)?;
            if !clients.contains_key(&proxy) {
                clients.insert(proxy.clone(), Arc::new(ProviderClient::new(Some(&proxy))?));
            }
            clients[&proxy].clone()
        };
        let mut configuration = configuration.clone();
        configuration["stream_responses"] = json!(false);
        let result = client
            .chat(model, &configuration, messages, &[], cancel, emit)
            .await?;
        if !result.tool_calls.is_empty() {
            return Err(
                "This model decision/review has no execution tools; no calls were dispatched."
                    .into(),
            );
        }
        if require_complete
            && !matches!(
                result.finish_reason.as_deref(),
                Some("stop" | "end_turn" | "stop_sequence")
            )
        {
            return Err("WStyle editorial output did not finish completely; truncated or unknown termination cannot be accepted.".into());
        }
        Ok(result.content)
    }

    async fn wstyle_command(&self, payload: &Value, sink: EventSink) -> Result<Value> {
        let (app, root, session, offline_configuration, defaults, snapshot, mut selected) = {
            let active = lock(&self.active)?;
            let mut kernel = lock(&self.kernel)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
            let session = payload["sessionId"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| kernel.view_session.clone())
                .unwrap_or_default();
            if active.values().any(|control| {
                control.project_root == kernel.project_root
                    && (session.is_empty() || control.session_id == session)
            }) {
                return Err(
                    "Stop the active conversation run before executing a WStyle command.".into(),
                );
            }
            let defaults = kernel.scoped_effective()?;
            let page = if session.is_empty() {
                None
            } else {
                Some(kernel.session_store()?.page(&session, None, 1)?)
            };
            let snapshot = page
                .as_ref()
                .and_then(|page| page.metadata.get("runtime_config"))
                .cloned();
            let mut configuration = defaults.clone();
            if let Some(snapshot) = &snapshot {
                for key in ["mode", "max_context_tokens"] {
                    if let Some(value) = snapshot["settings"].get(key) {
                        configuration[key] = value.clone();
                    }
                }
            }
            if modes::normalize(configuration["mode"].as_str().unwrap_or("reverie"))? != "writer" {
                return Err("/wstyle is available only in Writer mode.".into());
            }
            let selected = page
                .as_ref()
                .and_then(|page| page.metadata.get("writer_project"))
                .cloned()
                .or(modes::infer_writer_binding(&kernel.project_root)?);
            (
                kernel.app_root.clone(),
                kernel.project_root.clone(),
                session,
                configuration,
                defaults,
                snapshot,
                selected,
            )
        };
        let command = modes::wstyle::command(payload["args"].as_str().unwrap_or(""))?;
        modes::wstyle::select_binding(&root, &mut selected, &command)?;
        let result = if let Some(result) = modes::wstyle::offline(
            &app,
            &root,
            &offline_configuration,
            selected.as_ref(),
            &command,
        )? {
            result
        } else {
            let configuration = if let Some(snapshot) = snapshot {
                models::resolve(&defaults, &snapshot)?
            } else {
                defaults
            };
            let model = models::active_for_execution(&configuration)?
                .ok_or("Select an available model before WStyle review/extraction.")?;
            let request =
                modes::wstyle::model_request(&app, &root, &configuration, &mut selected, &command)?;
            let (model, configuration) =
                match modes::wstyle::model_limits(&request, &model, &configuration) {
                    Ok(bounded) => bounded,
                    Err(error) => {
                        modes::wstyle::failure(&request, &error.to_string())?;
                        return Err(format!(
                            "WStyle failed: {error}. Sources and diagnostics: {}",
                            request.folder.display()
                        )
                        .into());
                    }
                };
            let id = format!("wstyle-{}", Uuid::new_v4().simple());
            let control = Arc::new(RunControl {
                cancel: self.context_cancel.child_token(),
                commit_gate: Default::default(),
                output: Default::default(),
                pause_phase: Mutex::new(PausePhase::Running),
                pause_changed: Default::default(),
                session_id: session.clone(),
                project_root: root.clone(),
                assistant: false,
                approval_ready: Default::default(),
                approvals: Mutex::new(HashMap::new()),
                questions: Mutex::new(HashMap::new()),
                shutdown_question: Default::default(),
                pause_for_resume: Default::default(),
            });
            {
                let mut active = lock(&self.active)?;
                if active.values().any(|control| {
                    control.project_root == root
                        && (session.is_empty() || control.session_id == session)
                }) {
                    return Err(
                        "Stop the active conversation run before executing a WStyle command."
                            .into(),
                    );
                }
                active.insert(id.clone(), control.clone());
            }
            let emit = |mut event: Value| {
                event["project_root"] = json!(root);
                event["session_id"] = json!(session);
                event["run_id"] = json!(id);
                sink(event);
            };
            emit(
                json!({"type":"wstyle.started","action":command.action,"diagnostics_path":request.folder}),
            );
            let messages = vec![
                json!({"role":"system","content":request.system}),
                json!({"role":"user","content":serde_json::to_string(&request.user)?}),
            ];
            let execution = self
                .text_model(
                    &model,
                    &configuration,
                    &messages,
                    &control.cancel,
                    &emit,
                    true,
                )
                .await;
            lock(&self.active)?.remove(&id);
            let result = match execution {
                Ok(raw) if !control.cancel.is_cancelled() => {
                    modes::wstyle::model_result(&request, &raw, &model)
                }
                Ok(_) => Err(
                    "WStyle operation was cancelled; source and diagnostics were preserved.".into(),
                ),
                Err(error) => Err(error),
            };
            let result = match result {
                Ok(result) => result,
                Err(error) => {
                    modes::wstyle::failure(&request, &error.to_string())?;
                    return Err(format!(
                        "WStyle failed: {error}. Sources and diagnostics: {}",
                        request.folder.display()
                    )
                    .into());
                }
            };
            emit(json!({"type":"wstyle.finished","action":command.action,"success":true}));
            result
        };
        if !session.is_empty()
            && let Some(binding) = selected
        {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_project(root.to_str().ok_or("Project root is not UTF-8.")?)?;
            let store = kernel.session_store()?;
            let page = store.page(&session, None, 1)?;
            if page.metadata.get("writer_project") != Some(&binding) {
                store.update_metadata(
                    &session,
                    Map::from_iter([("writer_project".into(), binding)]),
                    page.revision,
                )?;
            }
        }
        Ok(
            json!({"success":result["success"],"output":result["output"],"error":"","data":result["data"],"session_id":session}),
        )
    }

    fn prepare(
        &self,
        payload: &Value,
        id: String,
        resumed: Option<&context::ResumedUser>,
    ) -> Result<Run> {
        self.prepare_kind(payload, id, resumed, false, None)
    }

    fn prepare_kind(
        &self,
        payload: &Value,
        id: String,
        resumed: Option<&context::ResumedUser>,
        component: bool,
        child: Option<&crate::subagents::ChildRequest>,
    ) -> Result<Run> {
        if payload.get(crate::session::NATIVE_STARTED_ROOT).is_some() {
            return Err("Caller metadata cannot establish a native started root.".into());
        }
        let prompt = if component {
            String::new()
        } else if let Some(saved) = resumed {
            saved.prompt.clone()
        } else {
            let text = payload.get("prompt").or_else(|| payload.get("message"));
            let prompt = match text {
                None | Some(Value::Null) => "",
                Some(Value::String(text)) => text,
                _ => return Err("Prompt must be text.".into()),
            };
            if prompt.trim().is_empty()
                && payload["attachments"]
                    .as_array()
                    .is_none_or(|items| items.is_empty())
            {
                return Err("Prompt must contain text or attachments.".into());
            }
            prompt.to_owned()
        };
        let mut kernel = lock(&self.kernel)?;
        let plugin_tool = component && payload["source"] == "runtime-plugin";
        if plugin_tool {
            if kernel.assistant_mode
                || payload["projectRoot"] != json!(kernel.project_root)
                || kernel.session_store()?.selected()?.as_deref() != payload["sessionId"].as_str()
            {
                return Err("Runtime plugin owner changed before preparation.".into());
            }
        } else {
            kernel.configure_assistant(payload)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
        }
        if payload["freshSession"] == true && (resumed.is_some() || kernel.assistant_mode) {
            return Err("Fresh sessions cannot resume saved requests or AiO conversations.".into());
        }
        let defaults = kernel.scoped_effective()?;
        let source = payload["sessionId"].as_str().filter(|id| !id.is_empty());
        let session = match source {
            _ if child.is_some() => {
                let metadata = Map::from_iter([
                    (
                        "runtime_config".into(),
                        models::without_secrets(&payload["configuration"]),
                    ),
                    ("pinned_skills".into(), json!([])),
                    ("pinned_skill_bindings".into(), json!({})),
                ]);
                kernel.session_store()?.create_unselected(metadata)?.id
            }
            Some(source) if payload["freshSession"] != true => source.to_owned(),
            _ => {
                kernel
                    .create_session(
                        None,
                        source,
                        payload
                            .get("configuration")
                            .filter(|value| !value.is_null()),
                    )?
                    .id
            }
        };
        let mut page = kernel.session_store()?.page(&session, None, 1)?;
        if child.is_none() && page.metadata.get("native_subagent").is_some() {
            return Err(
                "Subagent conversations may only execute through their original native parent."
                    .into(),
            );
        }
        let aio_task = if kernel.assistant_mode && child.is_none() {
            aio::task_authority(kernel.session_store()?, &session, &page.metadata)?
        } else {
            None
        };
        let snapshot = aio_task
            .as_ref()
            .map(|task| task["configuration"].clone())
            .or_else(|| payload.get("configuration").cloned())
            .or_else(|| page.metadata.get("runtime_config").cloned())
            .unwrap_or_else(|| models::capture(&defaults));
        let mut config = models::resolve(&defaults, &snapshot)?;
        if child.is_some_and(|request| request.policy.read_only) {
            config["security"]["permission_level"] = json!("read_only");
        }
        if aio_task
            .as_ref()
            .is_some_and(|task| task["runType"] == "review")
        {
            if !config["security"].is_object() {
                config["security"] = json!({});
            }
            config["security"]["permission_level"] = json!("read_only");
        }
        if let Some(mode) = payload["mode"].as_str().filter(|mode| !mode.is_empty()) {
            if aio_task.is_some() && config["mode"] != mode {
                return Err("AiO task mode is bound to its captured configuration.".into());
            }
            config["mode"] = json!(mode);
        }
        if let Some(stream) = payload["stream"].as_bool() {
            config["stream_responses"] = json!(stream);
        }
        let mode = modes::normalize(config["mode"].as_str().unwrap_or("reverie"))?;
        config["mode"] = json!(mode);
        let model = if plugin_tool {
            // This operation only dispatches an approved RC command, never a model request.
            Value::Null
        } else {
            models::active_for_execution(&config)?.ok_or_else(|| {
                match config["active_model_source"].as_str() {
                    Some("modelscope") => crate::modelscope::unavailable(&config["modelscope"]),
                    Some("nvidia") => crate::nvidia::unavailable(&config["nvidia"]),
                    Some("opencode") => crate::opencode::unavailable(&config["opencode"]),
                    _ => "Select a configured model before running a prompt.",
                }
            })?
        };
        let root = kernel.project_root.clone();
        config["request_context"] = crate::request_identity::context(
            Some(&session),
            &root,
            crate::request_identity::parent_session(&page.metadata),
        );
        let execution_root = match payload["executionRoot"].as_str() {
            Some(root) => crate::config::canonical_project(std::path::Path::new(root))?,
            None => root.clone(),
        };
        let mut verified_review = None;
        if let Some(task) = &aio_task {
            let bound = crate::config::canonical_project(std::path::Path::new(
                task["workspace"]
                    .as_str()
                    .ok_or("AiO task workspace is missing.")?,
            ))?;
            if root == bound && !component && id.ends_with("-review") {
                let app = kernel.app_root.clone();
                let verify = if resumed.is_some() {
                    aio::verify_resumed_acceptance
                } else {
                    aio::verify_fresh_acceptance
                };
                verified_review = verify(
                    aio::AcceptanceScope {
                        store: kernel.session_store()?,
                        app_root: &app,
                        session: &session,
                        run_id: &id,
                        project: &bound,
                        execution: &execution_root,
                        task,
                    },
                    payload,
                )?;
                if verified_review.is_none() {
                    return Err("AiO acceptance review does not match its started worker.".into());
                }
                if !config["security"].is_object() {
                    config["security"] = json!({});
                }
                config["security"]["permission_level"] = json!("read_only");
                config["security"]["permission_mode"] = json!("normal");
            }
            if root != bound
                || (execution_root != bound
                    && verified_review.is_none()
                    && !aio::is_bound_task_checkout(
                        kernel.session_store()?,
                        &session,
                        &id,
                        &bound,
                        &execution_root,
                    )?)
            {
                return Err("AiO task execution root does not match its saved workspace.".into());
            }
        }
        let mode_guidance = modes::guidance(mode, &execution_root, &config)?;
        let mut skill_pins = kernel.skill_pins(Some(&session))?;
        let skills = kernel.skill_catalog_at(
            &execution_root,
            config["mode"].as_str().unwrap_or("reverie"),
            true,
        )?;
        let assistant = kernel.assistant_mode;
        let data = if assistant {
            modes::aio::data_directory(&kernel.app_root)
        } else {
            kernel.project_data_dir.clone()
        };
        let mut store = if assistant {
            crate::session::SessionStore::open_assistant(&data)?
        } else {
            crate::session::SessionStore::open(&data, &root)?
        };
        let writer_project = if mode == "writer" {
            page.metadata
                .get("writer_project")
                .cloned()
                .or(modes::infer_writer_binding(&execution_root)?)
        } else {
            None
        };
        let mut resumed_source = resumed.map(|saved| saved.source.clone());
        if mode == "writer"
            && let Some(binding) = writer_project.as_ref()
            && page.metadata.get("writer_project") != Some(binding)
        {
            if let Some(source) = resumed_source.as_ref() {
                resumed_source = Some(store.bind_resumed_writer(source, binding)?.source);
            } else {
                store.update_metadata(
                    &session,
                    Map::from_iter([("writer_project".into(), binding.clone())]),
                    page.revision,
                )?;
            }
            page = store.page(&session, None, 1)?;
        }
        if let Some(child) = child {
            if root.canonicalize()? != child.owner.project_root
                || data.canonicalize()? != child.owner.data_root
                || page.total != 0
            {
                return Err(
                    "Native Subagent owner or isolated conversation identity does not match."
                        .into(),
                );
            }
            store.update_metadata(
                &session,
                Map::from_iter([(
                    "native_subagent".into(),
                    json!({"owner":child.owner,"run_id":child.run_id,"task_id":child.task_id}),
                )]),
                page.revision,
            )?;
            page = store.page(&session, None, 1)?;
        }
        let mut messages = store.history(&session)?;
        let resume_question = if resumed.is_some() {
            questions::interrupted(&messages)?
        } else {
            None
        };
        let history_count = messages.len();
        let no_index = child.is_some()
            || verified_review.is_some()
            || payload["noIndex"].as_bool().unwrap_or(false);
        let context_key = kernel.context_key_for(&execution_root)?;
        let context = if !no_index && config["auto_index"].as_bool().unwrap_or(true) {
            Some(kernel.shared_context_for(&execution_root)?)
        } else {
            None
        };
        let (semantic, semantic_error) = match kernel.semantic.capture() {
            Ok(version) => (version, None),
            Err(error) => (None, Some(error.to_string())),
        };
        let user = if component {
            Value::Null
        } else if let Some(saved) = resumed {
            saved.message.clone()
        } else {
            let mut prepared = attachments::prepare_with_roots(
                &root,
                &execution_root,
                &prompt,
                &payload["attachments"],
                &config,
                &model,
            )?;
            attachments::bind_source_ids(&mut prepared.content);
            let mut user = json!({"role":"user","content":prepared.content});
            if user["content"] != prompt || !prepared.attachments.is_empty() {
                user["raw_prompt"] = json!(prompt);
            }
            if !prepared.attachments.is_empty() {
                user["attachments"] = json!(prepared.attachments);
            }
            user
        };
        let mut saved_request = models::without_secrets(payload);
        saved_request["projectRoot"] = json!(root);
        saved_request["executionRoot"] = json!(execution_root);
        saved_request["freshSession"] = json!(false);
        saved_request["sessionId"] = json!(session);
        if let Some(task) = &aio_task {
            // The resumed verifier must retain the exact earlier wrapper request.
            // Its read-only authority is derived above rather than copied from the caller.
            if resumed.is_none() || verified_review.is_none() {
                saved_request["actor"] = task["actor"].clone();
                saved_request["executor_role"] = task["actor"].clone();
            }
            saved_request["runType"] = if verified_review.is_some() {
                json!("review")
            } else {
                task["runType"].clone()
            };
            saved_request["acceptance"] = task["acceptance"].clone();
        }
        if let Some(child) = child {
            saved_request["native_subagent"] = json!({"owner":child.owner,"subagent_run_id":child.run_id,"task_id":child.task_id,"policy":child.policy});
        }
        if let Some(cards) = user.get("attachments") {
            saved_request["attachments"] = cards.clone();
        }
        let desktop_allowed = child.is_none()
            && verified_review.is_none()
            && computer::session_allowed(assistant, &session, &page.metadata, mode, &root);
        let plugins = if verified_review.is_some() {
            Vec::new()
        } else {
            skills.plugin_leases()
        };
        let mut plugin_command = if let Some(saved) = resumed {
            plugin_commands::restore(
                &store,
                saved,
                &plugins,
                (&kernel.app_root, &root),
                mode,
                &config,
                desktop_allowed,
            )?
        } else {
            plugin_commands::prepare(&plugins, &prompt, mode, &config, desktop_allowed)?
        };
        let (mut mcp_configuration, mcp_discovery_timeout_ms) =
            extensions::mcp_configuration(&kernel.app_root, &config, &plugins)?;
        if child.is_some() || verified_review.is_some() {
            mcp_configuration.servers.clear();
        }
        let recovery = recovery::RecoveryRun::prepare_host(
            &kernel.app_root,
            &store,
            &session,
            &id,
            &execution_root,
            &saved_request,
        )?;
        if let Some(identity) = &verified_review {
            recovery.check_root_identity(identity)?;
        }
        saved_request = recovery.request_with_checkpoint(&saved_request)?;
        // prepare_host has verified this deferred queue's original execution directory.
        // A retained task can have a new run ID on resume, but must still link to this repo.
        if root != execution_root
            && skill_pins.has_workspace_pin()
            && saved_request.get(recovery::DEFERRED_KEY).is_some()
            && let Some(repo) = root.ancestors().find(|path| path.join(".git").exists())
            && let Some(tree) = execution_root
                .ancestors()
                .find(|path| path.join(".git").exists())
            && root.strip_prefix(repo)? == execution_root.strip_prefix(tree)?
            && let Some(task) = tree
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("task-"))
            && (task == id || resumed.is_some())
            && aio::is_linked_task_checkout(repo, tree, task)
        {
            let source = crate::skills::SkillCatalog::discover(&root, &kernel.app_root, mode)?;
            skill_pins.bind_checkout(&source, &repo.canonicalize()?, &tree.canonicalize()?);
        }
        if component {
            store.begin_tool_run(
                &session,
                &id,
                &models::without_secrets(&snapshot),
                page.revision,
                &saved_request,
            )?;
        } else if let Some(saved) = resumed {
            store.begin_resumed_run(
                resumed_source.as_ref().unwrap(),
                saved.sequence,
                &id,
                &models::without_secrets(&snapshot),
                &saved_request,
                &user,
            )?;
        } else {
            store.begin_run(
                &session,
                &id,
                &models::without_secrets(&snapshot),
                page.revision,
                &saved_request,
                &user,
            )?;
        }
        if let Err(error) = recovery.bind(&store) {
            let persistence =
                store.finish_run(&session, &id, "failed", &json!({"error":error.to_string()}));
            return Err(match persistence {
                Ok(()) => format!("Recovery binding failed after the task was saved: {error}"),
                Err(failure) => format!("Recovery binding failed after the task was saved: {error}; task terminal persistence also failed: {failure}"),
            }.into());
        }
        kernel
            .queued_recovery
            .remove(&(recovery.owner.database.clone(), id.clone()));
        if let Some(command) = plugin_command.as_mut() {
            let binding = (|| -> Result<()> {
                let snapshot = store.context_snapshot(&session)?;
                let sequence = if let Some(saved) = resumed {
                    saved.sequence
                } else if payload["promptAlreadySaved"] == true {
                    snapshot
                        .active
                        .iter()
                        .rev()
                        .find(|entry| entry.message["role"] == "user")
                        .ok_or("The saved AiO command has no original user row.")?
                        .sequence
                } else {
                    page.total
                };
                command.bind_source(&snapshot, sequence, &prompt, &kernel.app_root, &root)?;
                let retained = command.retained_binding()?;
                let record = snapshot
                    .records
                    .iter()
                    .find(|row| row.sequence == sequence)
                    .ok_or("The command source record is unavailable.")?;
                store.save_plugin_command(&snapshot.source, record, &id, &retained)
            })();
            if let Err(error) = binding {
                let terminal =
                    store.finish_run(&session, &id, "failed", &json!({"error":error.to_string()}));
                return Err(match terminal { Ok(()) => error, Err(failure) => format!("Command source binding failed: {error}; task terminal persistence also failed: {failure}").into() });
            }
        }
        let memory_user = if assistant || component || child.is_some() {
            None
        } else {
            store
                .context_snapshot(&session)?
                .records
                .iter()
                .rev()
                .find_map(|record| {
                    serde_json::from_str::<Value>(&record.payload)
                        .ok()
                        .filter(|message| message["role"] == "user")
                        .map(|_| record.id.clone())
                })
        };
        if !component && resumed.is_none() && payload["promptAlreadySaved"] != true {
            messages.push(user);
        }
        Ok(Run {
            steering: None,
            steering_message_ids: Default::default(),
            acceptance_review: verified_review.is_some(),
            child: child.map(|request| request.policy.clone()),
            plugin_agent: None,
            plugin_agents: Default::default(),
            subagents: Default::default(),
            execution_slot: Mutex::new(None),
            session,
            session_name: page.name,
            id,
            root,
            execution_root,
            data,
            app: kernel.app_root.clone(),
            grants: Mutex::new(None),
            model,
            config,
            messages,
            prompt,
            no_index,
            history_count,
            rules: [
                snapshot["rules"].as_str().unwrap_or_default(),
                payload["goalContext"].as_str().unwrap_or_default(),
                mode_guidance.as_str(),
            ]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
            store: Arc::new(Mutex::new(store)),
            recovery,
            context,
            context_key,
            monitor_configuration: kernel.config.path.clone(),
            skills: Mutex::new(skills),
            skill_pins,
            writer_project: Mutex::new(writer_project),
            wstyle_snapshot: Mutex::new(json!({"cards":[],"source":"base_writer"})),
            assistant,
            desktop_allowed,
            plugins,
            plugin_command,
            mcp_servers: mcp_configuration.servers,
            mcp_diagnostics: mcp_configuration.diagnostics,
            mcp_discovery_timeout_ms,
            mcp: Mutex::new(None),
            rats_definitions: Mutex::new(None),
            mcp_app_tools: Mutex::new(HashMap::new()),
            mcp_content: Mutex::new(HashMap::new()),
            context_outputs: Mutex::new(model_context::Outputs::default()),
            local_browser: tokio::sync::OnceCell::new(),
            desktop: computer::RunDesktop::new(),
            semantic,
            semantic_error,
            reasoning: String::new(),
            thinking_guard: thinking_tool::Guard::default(),
            activities: Vec::new(),
            context_operations: Mutex::new(VecDeque::new()),
            resume_question,
            memory_user,
            memory_seen: Mutex::new(std::collections::HashSet::new()),
            memory_code: Vec::new(),
            language_sink: Mutex::new(None),
            view_events: Mutex::new(HashMap::new()),
        })
    }

    pub fn begin_prompt(&self, payload: &Value) -> Result<PendingRun> {
        self.begin_prompt_kind(payload, false)
    }

    pub fn begin_resume(&self, payload: &Value) -> Result<PendingRun> {
        self.begin_prompt_kind(payload, true)
    }

    fn begin_prompt_kind(&self, payload: &Value, resume: bool) -> Result<PendingRun> {
        let mut active = lock(&self.active)?;
        let id = payload["runId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err("Invalid run identifier.".into());
        }
        if active.contains_key(&id) {
            return Err("A run with this identity is already active.".into());
        }
        let project = payload["projectRoot"]
            .as_str()
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?
            .unwrap_or(lock(&self.kernel)?.project_root.clone());
        if payload["freshSession"] != true
            && payload["sessionId"].as_str().is_some_and(|id| {
                active.values().any(|control| {
                    control.session_id == id
                        && control.assistant == (payload["assistantId"] == "aio")
                        && (control.assistant || control.project_root == project)
                })
            })
        {
            return Err("A run is already active for this conversation.".into());
        }
        let resumed = if resume {
            Some(self.resumed_user(payload)?)
        } else {
            None
        };
        let mut request = payload.clone();
        if let Some(saved) = resumed.as_ref() {
            let bound = saved.message["raw_prompt"]
                .as_str()
                .map(|text| json!(text))
                .unwrap_or_else(|| saved.message["content"].clone());
            request["prompt"] = bound.clone();
            if request.get("message").is_some() {
                request["message"] = bound;
            }
        }
        let mut run = self.prepare(&request, id, resumed.as_ref())?;
        let control = RunControl::for_run(&run);
        if !run.assistant
            && !run.acceptance_review
            && run.plugin_command.is_none()
            && run.config["mode"].as_str().unwrap_or("reverie") == "reverie"
        {
            let inbox = Arc::new(steering::Inbox::new(&run, control.clone()));
            lock(&self.steering)?.insert(run.id.clone(), inbox.clone());
            run.steering = Some(inbox);
        }
        active.insert(run.id.clone(), control.clone());
        Ok(PendingRun { run, control })
    }

    pub async fn complete_prompt(&self, id: Value, pending: PendingRun, sink: EventSink) -> Reply {
        match self.run_prompt(pending, sink).await {
            Ok(fields) => Reply::new(
                Some(id),
                "prompt.result",
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(id, error),
        }
    }

    async fn run_prompt(&self, pending: PendingRun, sink: EventSink) -> Result<Value> {
        *lock(&pending.run.language_sink)? = Some(sink.clone());
        let PendingRun { mut run, control } = pending;
        let started = Instant::now();
        let acquired = if run.child.is_none() {
            self.execution_slots
                .acquire(&control.cancel)
                .await
                .and_then(|lease| {
                    *lock(&run.execution_slot)? = Some(lease);
                    Ok(())
                })
        } else {
            Ok(())
        };
        let emit = |mut event: Value| {
            event["project_root"] = json!(run.root);
            event["session_id"] = json!(run.session);
            event["run_id"] = json!(run.id);
            sink(event);
        };
        emit(
            json!({"type":"run.started","prompt":run.prompt,"history_message_count":run.history_count}),
        );
        let mut execution = match acquired {
            Ok(()) => Box::pin(self.execute(&mut run, &control, &sink)).await,
            Err(error) => Err(error),
        };
        if let Some(inbox) = &run.steering {
            inbox.close()?;
            lock(&self.steering)?.remove(&run.id);
        }
        if let Some(manager) = run.subagents.get() {
            if (control.cancel.is_cancelled() || execution.is_err())
                && let Err(error) = manager.cancel_all()
            {
                execution = Err(error);
            }
            drop(lock(&run.execution_slot)?.take());
            if let Err(error) = manager.wait_all().await {
                execution = Err(error);
            }
        }
        if let Some(component) = run.local_browser.take() {
            component.close().await;
        }
        let state = if execution.is_ok() {
            "completed"
        } else if control.shutdown_question.load(Ordering::SeqCst)
            || control.pause_for_resume.load(Ordering::SeqCst)
        {
            "interrupted"
        } else if control.cancel.is_cancelled() {
            "cancelled"
        } else {
            "failed"
        };
        let (output_text, error) = match execution {
            Ok(output) => (output, String::new()),
            Err(error) => (String::new(), error.to_string()),
        };
        let result = serde_json::to_value(PromptResult {
            success: state == "completed",
            prompt: run.prompt.clone(),
            output_text,
            thinking_text: run.reasoning.clone(),
            error,
            state: state.into(),
            mode: run.config["mode"].as_str().unwrap_or("reverie").into(),
            model_display_name: run.model["model_display_name"]
                .as_str()
                .or_else(|| run.model["model"].as_str())
                .unwrap_or_default()
                .into(),
            provider_label: run.model["provider"]
                .as_str()
                .unwrap_or("openai-chat")
                .into(),
            session_id: run.session.clone(),
            session_name: run.session_name.clone(),
            run_id: run.id.clone(),
            duration_seconds: started.elapsed().as_secs_f64(),
            ui_events: run.activities.clone(),
            activity_events: run.activities.clone(),
        })?;
        let finalized = if control.cancel.is_cancelled() {
            // Do not occupy the async worker needed to shut down socket I/O
            // while durable run finalization is waiting on SQLite or disk.
            let store = run.store.clone();
            let session = run.session.clone();
            let run_id = run.id.clone();
            let saved_result = result.clone();
            match tokio::task::spawn_blocking(move || {
                lock(&store)
                    .and_then(|mut store| store.finish_run(&session, &run_id, state, &saved_result))
            })
            .await
            {
                Ok(result) => result,
                Err(error) => Err(error.into()),
            }
        } else {
            lock(&run.store)
                .and_then(|mut store| store.finish_run(&run.session, &run.id, state, &result))
        };
        lock(&self.active)?.remove(&run.id);
        finalized?;
        sink(
            json!({"type":"run.finished","state":state,"project_root":run.root,"session_id":run.session,"run_id":run.id}),
        );
        let (sessions, revision) = if control.cancel.is_cancelled() {
            let store = run.store.clone();
            let session = run.session.clone();
            let run_id = run.id.clone();
            tokio::task::spawn_blocking(move || -> Result<_> {
                let store = lock(&store)?;
                Ok((store.list()?, store.run_revision(&session, &run_id)?))
            })
            .await??
        } else {
            let store = lock(&run.store)?;
            (store.list()?, store.run_revision(&run.session, &run.id)?)
        };
        Ok(
            json!({"result":result,"sessions":sessions,"recovery":{"summary":{"available":false},"operations":[],"checkpoints":[],"available":false},"run_revision":revision,"session_id":run.session,"run_id":run.id,"project_root":run.root}),
        )
    }

    async fn execute(
        &self,
        run: &mut Run,
        control: &RunControl,
        sink: &EventSink,
    ) -> Result<String> {
        let proxy = run.config["api_proxy"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let client = {
            let mut clients = lock(&self.clients)?;
            if !clients.contains_key(&proxy) {
                clients.insert(proxy.clone(), Arc::new(ProviderClient::new(Some(&proxy))?));
            }
            clients[&proxy].clone()
        };
        let stream_error = Mutex::new(None::<String>);
        let stream_store = run.store.clone();
        let event_session = run.session.clone();
        let event_run = run.id.clone();
        let event_project = run.root.clone();
        let emit = |mut event: Value| {
            let kind = match event["type"].as_str() {
                Some("assistant.delta") => Some("assistant"),
                Some("reasoning.delta") => Some("reasoning"),
                _ => None,
            };
            if let Some(kind) = kind {
                let captured = lock(&stream_store).and_then(|store| {
                    control.output.capture(&control.cancel, || {
                        store.write_stream(
                            &event_session,
                            &event_run,
                            kind,
                            event["text"].as_str().unwrap_or_default(),
                        )
                    })
                });
                let delivered = captured.and_then(|delivery| {
                    if let Some(delivery) = delivery {
                        event["project_root"] = json!(event_project);
                        event["session_id"] = json!(event_session);
                        event["run_id"] = json!(event_run);
                        delivery.deliver(&control.cancel, sink, event)?;
                    }
                    Ok(())
                });
                if let Err(error) = delivered {
                    if let Ok(mut failure) = stream_error.lock() {
                        *failure = Some(error.to_string());
                    }
                    let _ = control.request_cancel();
                }
                return;
            }
            event["project_root"] = json!(event_project);
            event["session_id"] = json!(event_session);
            event["run_id"] = json!(event_run);
            sink(event);
        };
        self.resume_question(run, control, &emit).await?;
        let (skill_guidance, loaded_skills) =
            lock(&run.skills)?.guidance_bound(&run.skill_pins, &run.prompt)?;
        if !loaded_skills.is_empty() {
            let names = loaded_skills
                .iter()
                .filter_map(|record| record["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let activity = json!({"event":"skills_loaded","type":"skills_loaded","category":"Skills","message":"Required Skills loaded for this turn","detail":names,"meta":serde_json::to_string(&loaded_skills)?,"records":loaded_skills,"status":"completed"});
            emit(json!({"type":"ui.event","event":activity}));
            run.activities.push(activity);
        }
        let mut context = String::new();
        if !run.no_index
            && let Some(engine) = &run.context
        {
            let engine = engine.clone();
            let cancel = control.cancel.clone();
            let prompt = run.prompt.clone();
            let semantic = run.semantic.clone();
            let (hits, mut retrieval) = tokio::task::spawn_blocking(move || {
                let engine = {
                    let mut engine = lock(&engine)?;
                    engine.index_with_cancel(false, &|| cancel.is_cancelled())?;
                    engine.fork()?
                };
                if cancel.is_cancelled() {
                    return Err("Run cancelled during context retrieval.".into());
                }
                crate::context_jobs::retrieve(
                    &engine,
                    semantic.as_deref(),
                    &prompt,
                    10,
                    12000,
                    "auto",
                    &|| cancel.is_cancelled(),
                )
            })
            .await??;
            if let Some(error) = run.semantic_error.as_ref() {
                retrieval["semantic_unavailable"] = json!(error);
            }
            emit(
                json!({"type":"context.retrieved","retrieval":retrieval,"evidence_count":hits.len()}),
            );
            for hit in hits {
                if !run.assistant {
                    run.memory_code.push(serde_json::to_value(&hit)?);
                    continue;
                }
                context.push_str(&format!(
                    "\n{}:{}-{} [sha256:{} revision:{}]\n{}\n",
                    hit.file_path,
                    hit.start_line,
                    hit.end_line,
                    hit.content_hash,
                    hit.revision,
                    hit.content
                ));
            }
        }
        if !run.no_index
            && let Some(engine) = run.context.as_ref()
        {
            lock(&self.kernel)?.ensure_monitor_at(
                &run.context_key,
                &run.execution_root,
                engine.clone(),
                &run.monitor_configuration,
                &self.context_cancel,
                sink.clone(),
            )?;
        }
        let system = format!(
            "You are Reverie, an assistant working in {}. Execute workspace tools in {}. Use the supplied workspace tools. Respect configured permissions, preserve files and report actual results. Ask a concise question with up to three options and a custom answer when required information is missing.\n{}\n{}\nWorkspace evidence:{}",
            run.root.display(),
            run.execution_root.display(),
            run.rules,
            skill_guidance,
            context
        );
        run.messages
            .insert(0, json!({"role":"system","content":system}));
        let mut pending = VecDeque::new();
        let mut writer_retry = None;
        let outcome = async {
        'iterations: for iteration in 0..64 {
            run.pause_at_tool_boundary(control, &emit).await?;
            if control.cancel.is_cancelled() {
                return Err("Run cancelled.".into());
            }
            if run.config["mode"] == "writer" {
                let selected = lock(&run.writer_project)?.clone();
                let (style, snapshot) = modes::writer_style(
                    &run.app,
                    &run.execution_root,
                    &run.config,
                    selected.as_ref(),
                )?;
                *lock(&run.wstyle_snapshot)? = snapshot;
                run.messages[0]["content"] = json!(format!("{system}\n{style}"));
            }
            if !pending.is_empty() {
                let must_wait = iteration == 63 || !lock(&run.context_operations)?.is_empty()
                    || context::automatic_reduction_due(run)?;
                self.advance_approvals(run, control, &mut pending, must_wait, &emit).await?;
            }
            if pending.is_empty() {
                self.flush_context_tools(run, control, sink).await?;
            }
            self.adjust_run_context(run, control, sink).await?;
            if iteration > 0 && pending.is_empty()
                && let Some(inbox) = &run.steering
            {
                for (id, message) in inbox.consume()? {
                    run.steering_message_ids.insert(id);
                    run.messages.push(message);
                }
            }
            let mut catalog = catalog::configured(run.config["mode"].as_str().unwrap_or("reverie"), &run.config);
            let (rats_generation, rats_tools) = rats::tool_definitions(&self.rats)?;
            let rats_catalog_available = run.config["mode"] != "writer" && run.child.is_none() && !run.acceptance_review
                && run.model["tool_calling"] != false && self.rats.has_connected_services()?;
            if rats_catalog_available {
                catalog.push(rats::catalog_tool_definition());
                catalog.extend(rats_tools.iter().map(rats_function_definition));
            }
            *lock(&run.rats_definitions)? = Some((rats_generation, rats_catalog_available, if rats_catalog_available { rats_tools } else { Vec::new() }));
            if run.thinking_guard.suppressed() {
                catalog.retain(|tool| tool["function"]["name"] != thinking_tool::NAME);
            }
            if run.config["mode"] != "writer" {
                catalog.extend(media::definitions(&run.config));
            }
            if run.desktop_allowed {
                catalog.extend(computer::definitions(run.config["mode"].as_str().unwrap_or("reverie"), &run.config));
            }
            if run.config["mode"] != "writer" && let Some(browser) = self.browser_definition(run)? {
                catalog.push(browser);
            }
            let (snapshot,authorization_diagnostics) = self.discover_mcp(run,control,sink.clone()).await?;
            catalog.extend(
                snapshot
                    .tools
                    .iter()
                    .filter(|tool| {
                        run.config["mode"] != "writer"
                            || tool.metadata["annotations"]["readOnlyHint"] == true
                    })
                    .map(|tool| tool.definition.clone()),
            );
            if run.model["tool_calling"] == false {
                catalog.clear();
            }
            if (iteration == 0 && (!snapshot.servers.is_empty() || !run.mcp_diagnostics.is_empty()))
                || !authorization_diagnostics.is_empty()
            {
                emit(
                    json!({"type":"mcp.status","servers":snapshot.servers,"diagnostics":run.mcp_diagnostics,"authorization_diagnostics":authorization_diagnostics}),
                );
            }
            *lock(&run.mcp)? = Some(snapshot);
            self.restrict_plugin_catalog(run, &control.cancel, &mut catalog)?;
            if run.acceptance_review && run.model["tool_calling"] != false {
                catalog = catalog::tool_catalog();
                catalog.retain(|tool| {
                    matches!(tool["function"]["name"].as_str(), Some("file_ops" | "userInput"))
                });
                for tool in &mut catalog {
                    if tool["function"]["name"] == "file_ops" {
                        tool["function"]["parameters"]["properties"]["operation"]["enum"] =
                            json!(["read", "list", "exists", "info"]);
                    }
                }
            }
            if run.child.is_some() {
                catalog.retain(|tool| matches!(tool["function"]["name"].as_str(), Some("file_ops" | "str_replace_editor" | "create_file")));
            }
            let awaiting = !pending.is_empty();
            let model_event = |event: Value| {
                if !awaiting || !matches!(event["type"].as_str(), Some("assistant.delta" | "reasoning.delta")) { emit(event); }
            };
            let desktop_messages = run.desktop_messages().await?;
            let mut desktop_messages = lock(&run.context_outputs)?.project(&desktop_messages);
            crate::skills::project_skill_history(run.config["mode"].as_str().unwrap_or_default(), &mut desktop_messages)?;
            let transport = crate::provider::transport_name(run.model["provider"].as_str().unwrap_or("openai-chat"))?;
            let mcp_messages = mcp_content::project(&desktop_messages, &*lock(&run.mcp_content)?, transport);
            let model_messages = attachments::materialize_recorded_messages(
                &run.root,
                &run.execution_root,
                &mcp_messages,
                &run.config,
                &run.model,
                Some(&*lock(&run.store)?),
            )?;
            let model_messages = if run.acceptance_review {
                model_messages
            } else {
                self.refresh_project_memory(run, control, model_messages, &catalog, &emit).await?
            };
            let mut model_messages = if run.child.is_some() || run.acceptance_review {
                model_messages
            } else {
                self.refresh_view_context(run, control, model_messages).await?
            };
            if run.config["thinking_tool"] == true && let Some(instruction) = run.thinking_guard.instruction() {
                model_messages.push(json!({"role":"system","content":instruction}));
            }
            if let Some(instruction) = writer_retry.take() {
                model_messages.push(json!({"role":"system","content":instruction}));
            }
            let usage = model_context::request_usage(&model_messages, &catalog, &run.model, &run.config)?;
            emit(json!({"type":"context.request_usage","usage":usage}));
            let turn = if awaiting {
                let (model, config, messages)=(run.model.clone(),run.config.clone(),model_messages);
                let request=client.chat(&model,&config,&messages,&catalog,&control.cancel,&model_event);
                tokio::pin!(request);
                loop {tokio::select! {biased;
                    _=control.approval_ready.notified(), if !pending.is_empty()=> {
                        let before=pending.len();
                        self.advance_approvals(run,control,&mut pending,false,&emit).await?;
                        if before != pending.len() { continue 'iterations; }
                    },
                    response=&mut request=>break response,
                }}
            } else { client
                .chat(
                    &run.model,
                    &run.config,
                    &model_messages,
                    &catalog,
                    &control.cancel,
                    &model_event,
                )
                .await };
            if let Some(error) = lock(&stream_error)?.take() {
                return Err(format!("Could not preserve streamed output: {error}").into());
            }
            let mut turn = turn?;
            if control.cancel.is_cancelled() {
                return Err("Run cancelled.".into());
            }
            if run.child.is_none() && !run.acceptance_review
                && !turn.usage.is_null()
                && lock(&run.store)?.record_chat_usage(
                    &run.session, &run.id, iteration as i64, &run.model, &turn.usage
                ).is_err()
            {
                emit(json!({"type":"token.statistics.warning","message":"Could not preserve provider usage for this request."}));
            }
            if awaiting && turn.tool_calls.is_empty() {
                // The model has finished its independent work. Collect the actual tool
                // results before asking for its final answer.
                self.advance_approvals(run, control, &mut pending, true, &emit).await?;
                continue;
            }
            let mut host_followup = None;
            if turn.tool_calls.is_empty() && run.config["mode"] == "writer"
                && matches!(turn.finish_reason.as_deref(), Some("stop" | "end_turn" | "STOP" | "completed"))
                && !writer_control_reply(&run.messages, &turn.content)
            {
                let binding = lock(&run.writer_project)?.clone();
                match modes::writer_direct_prose(&run.execution_root, binding.as_ref(), &turn.content)? {
                    modes::WriterFollowup::NotApplicable => {}
                    modes::WriterFollowup::Commit(arguments) => {
                        let id = format!("writer_followup_{}_{}", run.id, iteration);
                        host_followup = Some(json!({"kind":"writer_direct_prose","call_id":id}));
                        turn.tool_calls.insert(0, ToolCall { id, name:"serial_novel".into(), arguments:arguments.to_string() });
                    }
                    modes::WriterFollowup::Retry(instruction) => writer_retry = Some(instruction),
                }
            }
            let mut ids=std::collections::HashSet::new();
            if turn.tool_calls.values().any(|c|c.id.is_empty() || !ids.insert(&c.id)) {
                return Err("The model returned missing or duplicate tool call IDs.".into());
            }
            run.reasoning.push_str(&turn.reasoning);
            let calls=turn.tool_calls.values().map(|call|json!({"id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments}})).collect::<Vec<_>>();
            let mut assistant = json!({"role":"assistant","content":turn.content});
            if let Some(followup) = host_followup { assistant["host_followup"] = followup; }
            if !calls.is_empty() {
                assistant["tool_calls"] = json!(calls);
            }
            if !turn.reasoning.is_empty() {
                assistant["reasoning_content"] = json!(turn.reasoning);
            }
            if let Some(native) = turn.native {
                assistant["provider_content"] = native;
            }
            {
                let mut store = lock(&run.store)?;
                control.output.commit(&control.cancel, || {
                    store.append(
                        &run.session,
                        &format!("{}:assistant:{iteration}", run.id),
                        std::slice::from_ref(&assistant),
                    )?;
                    store.clear_stream(&run.session, &run.id)
                })?;
            }
            run.messages.push(assistant);
            if !turn.usage.is_null() {
                emit(json!({"type":"model.usage","usage":turn.usage}));
            }
            if turn.tool_calls.is_empty() {
                if writer_retry.is_some() { continue; }
                if let Some(inbox) = &run.steering
                    && inbox.finish_round(iteration < 63)?
                {
                    continue;
                }
                return Ok(turn.content);
            }
            let review = self
                .review_tools(run, control, &turn.tool_calls, &client)
                .await?;
            if let Some(outcome) = review.as_ref() {
                let activity = json!({"event":"permission_review","type":"permission_review","review":outcome});
                emit(json!({"type":"ui.event","event":activity}));
                run.activities.push(activity);
            }
            let summaries_only = turn.tool_calls.values().all(|call| thinking_tool::is_tool(&call.name));
            for (index, call) in turn.tool_calls {
                let ready = if call.name == "userInput" && !pending.is_empty() {
                    self.advance_approvals(run,control,&mut pending,true,&emit).await
                } else { Ok(()) };
                let event_id = format!("{}:tool:{iteration}:{index}", run.id);
                let result = match ready.and_then(|()| serde_json::from_str::<Value>(&call.arguments).map_err(|_|"Tool arguments must be valid JSON.".into())) {
                    Ok(args) => {
                        emit(json!({"type":"ui.event","event":{"event":"tool_start","type":"tool_start","tool_name":call.name,"tool_call_id":call.id,"arguments":args}}));
                        self.start_tool(run,control,&call,&args,review.as_ref(),&mut pending,&emit).await
                    }
                    Err(error) => Err(error),
                };
                let mut result=result;
                if let Ok(provisional)=&mut result && provisional.status=="pending_approval" {
                    provisional.data["approval_event"]=json!(event_id);
                }
                if let Ok(provisional)=&mut result && provisional.data["interrupted_question"].is_object() {
                    provisional.data["interrupted_question"]["event_id"]=json!(event_id);
                }
                let (tool, activity) = Self::tool_message(run, control, &call, result)?;
                if let Some(last) = pending.back_mut().filter(|p| p.event_id.is_empty()) {
                    last.event_id = event_id.clone();
                    last.message = tool.clone();
                }
                lock(&run.store)?.append(
                    &run.session,
                    &event_id,
                    std::slice::from_ref(&tool),
                )?;
                run.messages.push(tool);
                run.publish_view(&call.id, &emit)?;
                run.tool_activity(activity,&emit);
            }
            run.thinking_guard.complete_batch(summaries_only);
            if pending.is_empty() {
                self.flush_context_tools(run, control, sink).await?;
            }
        }
        Err("Run reached the supported tool-iteration limit without a final response.".into())
        }.await;
        if outcome.is_err() {
            for waiting in pending {
                lock(&control.approvals)?.remove(&waiting.approval_id());
                if !waiting.message.is_null() {
                    let result = ToolResult::not_started(
                        "Run ended before the pending approval could be executed.",
                    );
                    let (message, activity) =
                        Self::tool_message(run, control, waiting.call(), Ok(result))?;
                    lock(&run.store)?.resolve_pending_tool(
                        &run.session,
                        &waiting.event_id,
                        &waiting.message,
                        &message,
                    )?;
                    run.tool_activity(activity, &emit);
                }
            }
        }
        outcome
    }

    async fn tool(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        if control.cancel.is_cancelled() {
            return Err("Run cancelled before tool execution.".into());
        }
        if !args.is_object() {
            return Err("Tool arguments must be an object.".into());
        }
        if run.acceptance_review && !aio::acceptance_tool_allowed(&call.name, args) {
            return Err(
                "AiO acceptance review permits only workspace inspection and user questions."
                    .into(),
            );
        }
        child_runtime::authorize(run, call, args)?;
        self.verify_plugin_call(run, call, args, &|| control.cancel.is_cancelled())?;
        if call.name.starts_with("rats_") {
            return self.execute_rats_tool(run, control, call, args).await;
        }
        if thinking_tool::is_tool(&call.name) {
            thinking_tool::admit(run, args)?;
            return Ok(thinking_tool::execute(args));
        }
        if call.name == "subagent" {
            return self.subagent_tool(run, control, args).await;
        }
        if context::is_tool(&call.name) {
            return self.queue_context_tool(run, call, args);
        }
        if call.name == "userInput" {
            return self.user_question(run, control, args, emit).await;
        }
        if matches!(call.name.as_str(), "text_to_image" | "text_to_video") {
            return self.media_tool(run, control, call, args).await;
        }
        if call.name == "render_view" || crate::views::render::ALIASES.contains(&call.name.as_str())
        {
            return self.render_view(run, control, call, args).await;
        }
        if crate::memory::canonical_tool(&call.name).is_some() {
            return self.memory_tool(run, control, call, args, emit).await;
        }
        if call.name == "browser" {
            return self.browser_tool(run, control, args).await;
        }
        if computer::read_only(&call.name).is_some() {
            return run.computer_tool(&call.name, args, control).await;
        }
        let mcp_snapshot = { lock(&run.mcp)?.clone() };
        let mcp_tool = run.mcp_tool(&call.name)?;
        let mcp_read = matches!(
            call.name.as_str(),
            "mcp-catalog" | "mcp-resources-read" | "mcp-prompts-get"
        );
        let mode_tool = modes::is_read_only(&call.name, args);
        let mode_name = run.config["mode"].as_str().unwrap_or("reverie");
        if control.cancel.is_cancelled() {
            return Err("Run cancelled before tool execution.".into());
        }
        if let Some(lease) = mcp_tool {
            return self
                .execute_mcp(run, control, call, args, &lease, emit)
                .await;
        }
        if mcp_read {
            let snapshot = mcp_snapshot.ok_or("MCP discovery is not available in this task.")?;
            if call.name == "mcp-catalog" {
                let result = catalog::mcp_catalog(&snapshot, args)?;
                return Ok(ToolResult::ok(
                    serde_json::to_string_pretty(&result)?,
                    result,
                ));
            }
            let server = args["server_id"]
                .as_str()
                .ok_or("MCP server_id is required.")?;
            let target = if call.name == "mcp-resources-read" {
                args["uri"]
                    .as_str()
                    .ok_or("MCP resource URI is required.")?
            } else {
                args["name"]
                    .as_str()
                    .ok_or("MCP prompt name is required.")?
            };
            let prompt_arguments = if call.name == "mcp-prompts-get" {
                match args.get("arguments") {
                    None | Some(Value::Null) => json!({}),
                    Some(value) if value.is_object() => value.clone(),
                    _ => return Err("MCP prompt arguments must be an object.".into()),
                }
            } else {
                json!({})
            };
            snapshot
                .server_configuration(server)
                .ok_or("MCP server was not discovered for this task.")?;
            let headers = Default::default();
            let result = if call.name == "mcp-resources-read" {
                snapshot
                    .read_resource(server, target, &headers, &control.cancel)
                    .await
            } else {
                snapshot
                    .get_prompt(server, target, prompt_arguments, &headers, &control.cancel)
                    .await
            };
            return match result {
                Ok(value) => Ok(ToolResult::ok(serde_json::to_string_pretty(&value)?, value)),
                Err(error) => match error.downcast::<crate::mcp::Failure>() {
                    Ok(failure) => {
                        let mut result = ToolResult::fail(failure.message.clone());
                        result.data =
                            json!({"server_id":server,"delivery":failure.delivery.name()});
                        Ok(result)
                    }
                    Err(error) => Err(error),
                },
            };
        }
        if mode_name == "reverie-atlas"
            && call.name == "atlas_delivery_orchestrator"
            && args["action"] == "register_contract"
        {
            return self.atlas_contract(run, control, args, emit).await;
        }
        if mode_tool.is_some() {
            let name = call.name.clone();
            let arguments = args.clone();
            let root = run.execution_root.clone();
            let cancel = control.cancel.clone();
            let style = lock(&run.wstyle_snapshot)?.clone();
            let result = tokio::task::spawn_blocking(move || {
                if cancel.is_cancelled() {
                    return Err("Run cancelled before mode tool execution.".into());
                }
                modes::execute_outcome(&name, &arguments, &root, &style)
            })
            .await?;
            let result = match result? {
                Some(modes::ModeToolOutcome::Success(value)) => value,
                Some(modes::ModeToolOutcome::TypedFailure(result)) => return Ok(result),
                None => return Err("Mode tool did not return a result.".into()),
            };
            if mode_name == "writer"
                && let Some(binding) = modes::writer_binding(&run.execution_root, &result["data"])?
            {
                let mut store = lock(&run.store)?;
                let page = store.page(&run.session, None, 1)?;
                if page.metadata.get("writer_project") != Some(&binding) {
                    store.update_metadata(
                        &run.session,
                        Map::from_iter([("writer_project".into(), binding.clone())]),
                        page.revision,
                    )?;
                }
                *lock(&run.writer_project)? = Some(binding);
            }
            return Ok(ToolResult::ok(
                result["output"].as_str().unwrap_or_default().to_owned(),
                result["data"].clone(),
            ));
        }
        if ["skill_lookup", "skill_search", "skills_help"].contains(&call.name.as_str()) {
            let request: reverie_protocol::SkillLookupRequest =
                serde_json::from_value(args.clone())?;
            if request.force_refresh == Some(true) {
                *lock(&run.skills)? = Arc::new(crate::skills::SkillCatalog::discover_with_plugins(
                    &run.execution_root,
                    &run.app,
                    run.config["mode"].as_str().unwrap_or("reverie"),
                    run.plugins.clone(),
                )?);
            }
            let catalog = lock(&run.skills)?.clone();
            let details = catalog.model_lookup_bound(&request, &run.skill_pins, &run.prompt)?;
            return Ok(ToolResult::ok(
                serde_json::to_string_pretty(&details)?,
                details,
            ));
        }
        if [
            "codebase-retrieval",
            "codebase_retrieval",
            "retrieve_codebase",
            "repo_context",
        ]
        .contains(&call.name.as_str())
        {
            let query_type = args["query_type"]
                .as_str()
                .ok_or("Context query_type is required.")?;
            let budget = match args.get("max_tokens") {
                None => 12_000,
                Some(value) => usize::try_from(
                    value
                        .as_u64()
                        .ok_or("Context max_tokens must be a nonnegative integer.")?,
                )?,
            };
            if query_type == "lsp" {
                let details = self.query_language(run, control, args).await?;
                let bounded = reverie_context::bounded_output(details, budget)?;
                return Ok(ToolResult::ok(
                    bounded.output,
                    json!({"backend":"lsp","query_type":"lsp",
                    "characters":bounded.characters,"estimated_tokens":bounded.estimated_tokens,
                    "budget_truncated":bounded.truncated,"budget_exhausted":bounded.characters==0}),
                ));
            }
            if query_type == "memory" {
                if run.assistant {
                    return Err("Project memory queries require a project-bound task.".into());
                }
                let data = run.data.clone();
                let root = run.root.clone();
                let session = run.session.clone();
                let arguments = args.clone();
                let cancel = control.cancel.clone();
                let projector = memory_projection::projector(run)?;
                let details = tokio::task::spawn_blocking(move || -> Result<Value> {
                    let memory = crate::memory::MemoryOs::open_with_cancel(&data, &root, &|| {
                        cancel.is_cancelled()
                    })?
                    .with_event_projector(projector);
                    let mut details = json!({});
                    retrieval::merge_project_memory(
                        &mut details,
                        &arguments,
                        &memory,
                        &session,
                        &cancel,
                    )?;
                    // No transcript snapshot or derived history is requested here.
                    Ok(details)
                })
                .await??;
                let backend = details["backend"].clone();
                let bounded = reverie_context::bounded_output(details, budget)?;
                return Ok(ToolResult::ok(
                    bounded.output,
                    json!({"backend":backend,"query_type":"memory",
                    "characters":bounded.characters,"estimated_tokens":bounded.estimated_tokens,
                    "budget_truncated":bounded.truncated,"budget_exhausted":bounded.characters==0}),
                ));
            }
            let engine = match &run.context {
                Some(engine) => engine.clone(),
                None => {
                    lock(&self.kernel)?.shared_context_at(&run.execution_root, &run.context_key)?
                }
            };
            let arguments = args.clone();
            let cancel = control.cancel.clone();
            let semantic = run.semantic.clone();
            let memory_owner =
                (!run.assistant).then(|| (run.data.clone(), run.root.clone(), run.session.clone()));
            let projector = (!run.assistant)
                .then(|| memory_projection::projector(run))
                .transpose()?;
            let details = tokio::task::spawn_blocking(move || -> Result<Value> {
                let engine = {
                    let mut engine = lock(&engine)?;
                    engine.index_with_cancel(false, &|| cancel.is_cancelled())?;
                    engine.fork()?
                };
                if cancel.is_cancelled() {
                    return Err("Run cancelled during context lookup.".into());
                }
                let mut details = if ["task", "explore"]
                    .contains(&arguments["query_type"].as_str().unwrap_or_default())
                    && let Some(version) = semantic.as_ref()
                    && engine
                        .semantic_status_for(&version.selection.manifest_sha256)?
                        .is_some()
                {
                    let models = version.models(&|| cancel.is_cancelled())?;
                    engine.lookup_hybrid(&models, &arguments, &|| cancel.is_cancelled())?
                } else {
                    engine.lookup_with_cancel(&arguments, &|| cancel.is_cancelled())?
                };
                if ["task", "explore"]
                    .contains(&arguments["query_type"].as_str().unwrap_or_default())
                    && let Some((data, root, session)) = memory_owner
                {
                    if arguments["include_memory"] == false {
                        details["memories"] = json!([]);
                        details["memory"] = json!({"status":"not_requested"});
                    } else {
                        let memory =
                            crate::memory::MemoryOs::open_with_cancel(&data, &root, &|| {
                                cancel.is_cancelled()
                            })?
                            .with_event_projector(
                                projector
                                    .ok_or("Project memory has no trusted event projector.")?,
                            );
                        retrieval::merge_project_memory(
                            &mut details,
                            &arguments,
                            &memory,
                            &session,
                            &cancel,
                        )?;
                    }
                }
                Ok(details)
            })
            .await??;
            return lock(&run.context_outputs)?.codebase(call, details, budget);
        }
        let mut arguments = args.clone();
        if run.root != run.execution_root
            && let Some(path) = args["path"]
                .as_str()
                .and_then(|path| std::path::Path::new(path).strip_prefix(&run.root).ok())
        {
            arguments["path"] = json!(run.execution_root.join(path));
        }
        if reverie_platform::command::is_command(&call.name) {
            arguments["cwd"] = json!(run.command_cwd(args));
            return Ok(reverie_platform::command::execute(
                &arguments,
                &run.execution_root,
                &run.data,
                &control.cancel,
                &|stream, text| emit(json!({"type":"ui.event","event":{"event":"tool_progress","kind":"tool_progress","type":"tool_progress","tool_name":call.name,"tool_call_id":call.id,"stream":stream,"text":text}})),
            ).await);
        }
        if matches!(call.name.as_str(), "create_file" | "str_replace_editor") {
            let tracked = recovery_write::TrackedWrite {
                store: &run.recovery.store,
                owner: &run.recovery.owner,
                lease: &run.recovery.lease,
                run_id: &run.id,
                call_id: &call.id,
                tool: &call.name,
                arguments: &arguments,
                commit_gate: &control.commit_gate,
                cancel: &control.cancel,
            };
            if let Some(previous) = tracked.previous()? {
                return Ok(ToolResult::ok(
                    "The tracked file operation was already applied and verified; it was not repeated.",
                    json!({"recovery":{"operation_id":previous.id,"checkpoint_id":run.recovery.checkpoint_id(),"already_applied":true}}),
                ));
            }
            return Ok(reverie_platform::execute_with_observer(
                &call.name,
                &arguments,
                &run.execution_root,
                &run.data.join("tools/file-backups").join(&run.id),
                &tracked,
            ));
        }
        Ok(reverie_platform::execute(
            &call.name,
            &arguments,
            &run.execution_root,
            &run.data.join("tools/file-backups").join(&run.id),
        ))
    }
}

fn writer_control_reply(messages: &[Value], content: &str) -> bool {
    let Some(last) = messages.last().filter(|message| message["role"] == "tool") else {
        return false;
    };
    if !matches!(
        last["name"].as_str(),
        Some("serial_novel" | "novel_context_manager")
    ) {
        return false;
    }
    let result = last["content"]
        .as_str()
        .and_then(|value| serde_json::from_str::<Value>(value).ok());
    if result.as_ref().is_some_and(|result| {
        serde_json::from_str::<Value>(content).is_ok_and(|reply| &reply == result)
    }) {
        return true;
    }
    let successful = result.is_some_and(|result| result["success"] == true);
    successful
        && (content.chars().filter(|c| !c.is_whitespace()).count() < 500
            || serde_json::from_str::<Value>(content).is_ok())
}

fn rats_function_definition(tool: &Value) -> Value {
    json!({"type":"function","function":{"name":tool["name"],"description":tool["description"],"parameters":tool["parameters"]}})
}

impl KernelHost {
    async fn execute_rats_tool(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
    ) -> Result<ToolResult> {
        let captured = lock(&run.rats_definitions)?
            .clone()
            .ok_or("RATS tools were not offered in this task.")?;
        if !captured.1
            || run.config["mode"] == "writer"
            || run.child.is_some()
            || run.acceptance_review
        {
            return Err("RATS tools are unavailable in this task.".into());
        }
        let (current_generation, current) = rats::tool_definitions(&self.rats)?;
        if current_generation != captured.0 {
            return Err("RATS tool catalog generation changed; request the current catalog before calling it.".into());
        }
        let definition = if call.name == "rats_catalog" {
            if !self.rats.has_connected_services()? {
                return Err("RATS service is no longer connected.".into());
            }
            None
        } else {
            let offered = captured
                .2
                .iter()
                .find(|tool| tool["name"] == call.name)
                .ok_or("RATS tool was not offered in this task.")?;
            if !current.iter().any(|tool| tool == offered) {
                return Err(
                    "RATS tool definition changed; request the current catalog before calling it."
                        .into(),
                );
            }
            Some(offered.clone())
        };
        let runtime = self.rats.clone();
        let cancel = control.cancel.clone();
        let arguments = args.clone();
        let name = call.name.clone();
        let result = tokio::task::spawn_blocking(move || -> Result<Value> {
            let (provider, service, native) = match &definition {
                Some(tool) => (
                    tool["provider_id"]
                        .as_str()
                        .ok_or("RATS provider identity missing.")?,
                    tool["service_id"]
                        .as_str()
                        .ok_or("RATS service identity missing.")?,
                    tool["native_tool_name"]
                        .as_str()
                        .ok_or("RATS tool identity missing.")?,
                ),
                None => ("", "", name.as_str()),
            };
            rats::call_tool(
                &runtime,
                provider,
                service,
                native,
                &arguments,
                crate::rats::CallOptions::default(),
                &|| cancel.is_cancelled(),
            )
        })
        .await
        .map_err(|_| "RATS tool worker failed.")??;
        Ok(ToolResult::ok(
            serde_json::to_string_pretty(&result)?,
            result,
        ))
    }
}
