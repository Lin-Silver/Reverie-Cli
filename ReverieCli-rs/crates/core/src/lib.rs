use reverie_protocol::{Reply, Request, VERSION, kernel_info};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, TryLockError},
};

pub mod approval_review;
pub mod browser;
pub mod compaction;
pub mod config;
pub mod connectors;
mod context_jobs;
mod context_watch;
pub mod credentials;
mod custom_providers;
mod file_changes;
pub mod host;
pub mod lsp;
mod markets;
pub mod mcp;
pub mod mcp_apps;
mod media_actions;
pub mod media_generation;
mod media_settings;
pub mod memory;
pub mod models;
mod modelscope;
mod modes;
mod named_providers;
mod nvidia;
mod opencode;
mod permissions;
pub mod plugins;
mod project_storage;
#[cfg(test)]
mod project_storage_tests;
pub mod provider;
mod provider_catalog;
mod rats;
mod recovery;
mod recovery_actions;
mod request_identity;
#[cfg(test)]
mod schema_context_tests;
pub mod semantic_resources;
pub mod session;
mod session_actions;
mod session_creation;
mod skill_actions;
mod skills;
pub mod subagents;
mod support_actions;
mod token_usage;
mod tool_schema;
pub mod views;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Kernel {
    pub project_root: PathBuf,
    pub app_root: PathBuf,
    pub project_data_dir: PathBuf,
    config: config::ConfigStore,
    sessions: Option<session::SessionStore>,
    contexts: HashMap<PathBuf, Arc<Mutex<reverie_context::ContextEngine>>>,
    monitors: HashMap<PathBuf, context_watch::ContextMonitor>,
    skill_catalogs: HashMap<(PathBuf, String), Arc<skills::SkillCatalog>>,
    semantic: Arc<semantic_resources::SemanticResources>,
    pub(crate) rats: Arc<rats::RatsRuntime>,
    view_session: Option<String>,
    workspace_mode: bool,
    assistant_mode: bool,
    queued_recovery: HashMap<(PathBuf, String), host::recovery::RecoveryRun>,
}

pub const ACTIONS: &[&str] = &[
    "hello",
    "initialize",
    "getState",
    "getContextStatus",
    "indexWorkspace",
    "queryContext",
    "workspaceMentions",
    "getSemanticResources",
    "installSemanticResources",
    "selectSemanticResources",
    "rollbackSemanticResources",
    "disableSemanticResources",
    "removeSemanticResources",
    "warmSemanticResources",
    "unloadSemanticModels",
    "indexSemanticWorkspace",
    "stopContextOperation",
    "runPrompt",
    "resumePrompt",
    "compactContext",
    "getContextUsage",
    "getSubagents",
    "getSubagentRunLog",
    "ratsState",
    "ratsStateCached",
    "ratsDefineCustomProvider",
    "ratsRemoveCustomProvider",
    "ratsRegisterProvider",
    "ratsAddEngine",
    "ratsRemoveRoot",
    "ratsSetProviderEnabled",
    "ratsSetEnabled",
    "ratsDescribe",
    "ratsTasks",
    "ratsTaskStatus",
    "ratsTaskEvents",
    "ratsTaskCancel",
    "ratsTaskLogs",
    "getTokenStatistics",
    "exportTokenStatistics",
    "setTokenPrice",
    "getFileChanges",
    "getRecovery",
    "rollbackCheckpoint",
    "stopPrompt",
    "steerPrompt",
    "discardPendingSteering",
    "pausePrompt",
    "continuePrompt",
    "resolveApproval",
    "resolveUserInput",
    "listTools",
    "callPluginTool",
    "listPlugins",
    "refreshPlugins",
    "inspectPlugin",
    "preparePlugin",
    "updatePlugin",
    "activatePlugin",
    "setPluginEnabled",
    "setPluginTrust",
    "setPluginHooks",
    "setPluginAutoUpdate",
    "rollbackPlugin",
    "removePlugin",
    "stopPluginOperation",
    "listMcp",
    "refreshMcp",
    "configureMcp",
    "removeMcp",
    "setMcpTrust",
    "setMcpEnabled",
    "readMcpResource",
    "getMcpPrompt",
    "getLspStatus",
    "getView",
    "setViewState",
    "updateViewModelContext",
    "callViewTool",
    "setLspTrust",
    "setLspEnabled",
    "wstyleCommand",
    "aioState",
    "aioControl",
    "aioObserve",
    "aioDecision",
    "aioMessages",
    "aioPendingSignals",
    "aioAcknowledgeSignal",
    "aioPendingTasks",
    "aioRecoverHost",
    "aioMessageState",
    "aioReply",
    "aioTaskState",
    "aioMemory",
    "getMemoryManagement",
    "correctMemory",
    "deleteMemory",
    "previewLegacyMemoryImport",
    "importLegacyMemory",
    "listSkills",
    "refreshSkills",
    "inspectSkill",
    "lookupSkill",
    "pinSkill",
    "unpinSkill",
    "clearPinnedSkills",
    "listMarkets",
    "addMarket",
    "removeMarket",
    "setMarketEnabled",
    "queryMarket",
    "refreshMarket",
    "stopMarketRefresh",
    "getModelSources",
    "refreshModelSources",
    "probeProviders",
    "listApiKeyEnvironmentVariables",
    "revealProviderSecret",
    "selectModel",
    "setProviderConfig",
    "addStandardModel",
    "updateStandardModel",
    "deleteStandardModel",
    "addCustomProvider",
    "updateCustomProvider",
    "deleteCustomProvider",
    "refreshCustomProviderModels",
    "selectCustomProviderModel",
    "getImageModelSources",
    "refreshImageModelSources",
    "selectImageModel",
    "getVideoModelSources",
    "refreshVideoModelSources",
    "stopMediaModelRefresh",
    "selectVideoModel",
    "setMediaConfig",
    "migrateMediaConfig",
    "listSettings",
    "setSetting",
    "listSessions",
    "searchSessions",
    "previewProjectDataDeletion",
    "listCommands",
    "resolveComputerImage",
    "resolveGeneratedMedia",
    "createSession",
    "getSession",
    "renameSession",
    "forkSession",
    "rewindSession",
    "exportSession",
    "archiveSession",
    "deleteSession",
    "deleteSessions",
    "getConversationConfig",
    "getWorkspaceConfig",
    "queueConversationRun",
    "updateConversationRun",
    "listConversationRuns",
    "recoverConversationRuns",
    "shutdown",
];

impl Kernel {
    pub fn new(project_root: PathBuf) -> io::Result<Self> {
        Self::with_app_root(project_root, config::app_root()?)
    }

    pub fn with_app_root(project_root: PathBuf, app_root: PathBuf) -> io::Result<Self> {
        let project_root = config::canonical_project(&project_root)?;
        let project_data_dir =
            project_storage::resolve(&app_root.join(".reverie/projects"), &project_root)?;
        let config = config::ConfigStore::new(&app_root);
        media_settings::auto_migrate(&config)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let semantic = Arc::new(semantic_resources::SemanticResources::new(
            app_root.join(".reverie/resources/semantic"),
        ));
        let rats = Arc::new(
            rats::RatsRuntime::open(&app_root)
                .map_err(|error| io::Error::other(error.to_string()))?,
        );
        Ok(Self {
            project_root,
            app_root,
            project_data_dir,
            config,
            sessions: None,
            contexts: HashMap::new(),
            monitors: HashMap::new(),
            skill_catalogs: HashMap::new(),
            semantic,
            rats,
            view_session: None,
            workspace_mode: false,
            assistant_mode: false,
            queued_recovery: HashMap::new(),
        })
    }

    pub fn session_store(&mut self) -> Result<&mut session::SessionStore> {
        if self.sessions.is_none() {
            self.sessions = Some(if self.assistant_mode {
                session::SessionStore::open_assistant(&modes::aio::data_directory(&self.app_root))?
            } else {
                session::SessionStore::open(&self.project_data_dir, &self.project_root)?
            });
        }
        Ok(self.sessions.as_mut().unwrap())
    }

    fn configure_assistant(&mut self, payload: &Value) -> Result<()> {
        if payload
            .get("assistantId")
            .is_some_and(|value| !value.is_null() && value != "aio")
        {
            return Err("Unknown assistant scope.".into());
        }
        let assistant = payload["assistantId"] == "aio";
        if self.assistant_mode != assistant {
            self.assistant_mode = assistant;
            self.sessions = None;
            self.view_session = None;
        }
        let root = self.project_root.to_string_lossy().into_owned();
        self.configure_project(&root)
    }

    pub fn effective_config(&mut self, id: Option<&str>) -> Result<Value> {
        self.session_config(id, models::SelectionUse::Execution)
    }

    pub(crate) fn scoped_effective(&self) -> std::io::Result<Value> {
        self.config
            .effective_with_custom(&self.app_root.join(".reverie/profiles"))
    }

    pub(crate) fn global_effective(&self) -> std::io::Result<Value> {
        config::ConfigStore::new(&self.app_root)
            .effective_with_custom(&self.app_root.join(".reverie/profiles"))
    }

    fn session_config(&mut self, id: Option<&str>, purpose: models::SelectionUse) -> Result<Value> {
        let defaults = self.scoped_effective()?;
        let Some(id) = id else {
            return Ok(defaults);
        };
        let page = self.session_store()?.page(id, None, 1)?;
        match page.metadata.get("runtime_config") {
            Some(snapshot) => models::resolve_selection(&defaults, snapshot, purpose),
            None => Ok(defaults),
        }
    }

    fn select_custom_model(
        &mut self,
        provider_id: &str,
        model_id: &str,
        context: Option<u64>,
        reasoning: Option<&str>,
        session_id: Option<&str>,
    ) -> Result<Value> {
        let defaults = self.scoped_effective()?;
        let mut selected = self.session_config(session_id, models::SelectionUse::Catalog)?;
        let found = custom_providers::find(&defaults["custom_providers"], provider_id)?;
        let provider_id = found["id"].as_str().unwrap();
        let provider = selected["custom_providers"]["providers"]
            .as_array_mut()
            .and_then(|rows| rows.iter_mut().find(|row| row["id"] == provider_id))
            .ok_or("Custom provider is unavailable.")?;
        custom_providers::views::choose(provider, model_id, context, reasoning)?;
        let model_id = provider["selected_model_id"].as_str().unwrap().to_owned();
        selected["active_model_source"] = json!("custom");
        selected["custom_providers"]["active_provider_id"] = json!(provider_id);
        let page = session_id
            .map(|id| self.session_store()?.page(id, None, 1))
            .transpose()?;
        let previous = page
            .as_ref()
            .and_then(|page| page.metadata.get("runtime_config"))
            .unwrap_or(&Value::Null);
        let snapshot = models::capture_with_previous(&selected, previous);
        let selected = models::resolve(&selected, &snapshot)?;
        let legacy = self.app_root.join(".reverie/profiles");
        let scope_snapshot = self.config.custom_snapshot(&legacy)?;
        if let Some(page) = page {
            // Explicit selection may enable this shared provider, but session parameters stay local.
            self.config
                .custom_update(&scope_snapshot, provider_id, |provider| {
                    provider["enabled"] = json!(true);
                    Ok(())
                })?;
            self.session_store()?.update_metadata(
                session_id.unwrap(),
                Map::from_iter([("runtime_config".into(), snapshot)]),
                page.revision,
            )?;
        } else {
            session::defaults::freeze_inheriting(
                &self.app_root,
                &self.project_data_dir,
                &self.project_root,
                self.workspace_mode,
                &defaults,
            )?;
            self.config.custom_select(
                &scope_snapshot,
                provider_id,
                &model_id,
                context,
                reasoning,
            )?;
        }
        Ok(selected)
    }

    pub fn context_status(&self) -> Value {
        // Sample progress before the indexes: a completed watcher cycle must
        // not be advertised alongside index metadata from before its commit.
        let watcher = self
            .monitors
            .get(&self.project_data_dir)
            .map(|monitor| monitor.status());
        let mut status=match self.contexts.get(&self.project_data_dir) {
            Some(context) => match context.try_lock() {
                Ok(context) => context.status().unwrap_or_else(|error|json!({"ready":false,"available":true,"backend":"rust","error":error.to_string()})),
                Err(TryLockError::WouldBlock) => {
                    let mut status = reverie_context::database_status(&self.project_data_dir.join("context/rust-3.0.sqlite3"))
                        .unwrap_or_else(|_| json!({"ready":false,"backend":"rust","files":0,"symbols":0}));
                    status["indexing"] = json!(true);
                    status["available"] = json!(true);
                    status["label"] = json!("Indexing");
                    status
                }
                Err(error) => json!({"ready":false,"available":true,"backend":"rust","error":error.to_string()}),
            },
            None => json!({"ready":false,"indexing":false,"files":0,"symbols":0,"backend":"rust","progress":0.0,"label":"On demand","automatic_retrieval":true,"available":true,"semantic":{"available":false,"status":"resource_not_installed"}}),
        };
        status["semantic"] = self.semantic.status();
        if let Some(watcher) = watcher {
            status["watcher"] = watcher;
        }
        status
    }

    fn ensure_monitor_at(
        &mut self,
        key: &std::path::Path,
        root: &std::path::Path,
        engine: Arc<Mutex<reverie_context::ContextEngine>>,
        configuration: &std::path::Path,
        lifetime: &tokio_util::sync::CancellationToken,
        sink: host::EventSink,
    ) -> Result<()> {
        let enabled = config::ConfigStore::at(configuration.to_owned()).effective()?["auto_index"]
            .as_bool()
            .unwrap_or(true);
        if !enabled || lifetime.is_cancelled() {
            if let Some(monitor) = self.monitors.get(key) {
                monitor.stop();
            }
            return Ok(());
        }
        if self.monitors.get(key).is_none_or(|monitor| {
            monitor.is_stopped() || monitor.configuration.as_path() != configuration
        }) {
            let monitor = context_watch::ContextMonitor::start(
                root.to_owned(),
                engine,
                self.semantic.clone(),
                configuration.to_owned(),
                lifetime.child_token(),
                sink,
            )?;
            self.monitors.insert(key.to_owned(), monitor);
        }
        Ok(())
    }

    fn sync_current_monitor(
        &mut self,
        lifetime: &tokio_util::sync::CancellationToken,
        sink: host::EventSink,
    ) -> Result<()> {
        let key = self.project_data_dir.clone();
        let root = self.project_root.clone();
        let enabled = self.effective_config(None)?["auto_index"]
            .as_bool()
            .unwrap_or(true);
        let configuration = self.config.path.clone();
        if !enabled {
            for monitor in self
                .monitors
                .values()
                .filter(|monitor| monitor.configuration == configuration)
            {
                monitor.stop();
            }
        }
        let Some(engine) = self.contexts.get(&key).cloned() else {
            return Ok(());
        };
        self.ensure_monitor_at(&key, &root, engine, &configuration, lifetime, sink)
    }

    pub fn shared_context(&mut self) -> Result<Arc<Mutex<reverie_context::ContextEngine>>> {
        let root = self.project_root.clone();
        self.shared_context_for(&root)
    }

    fn shared_context_for(
        &mut self,
        root: &std::path::Path,
    ) -> Result<Arc<Mutex<reverie_context::ContextEngine>>> {
        let key = self.context_key_for(root)?;
        self.shared_context_at(root, &key)
    }

    fn context_key_for(&self, root: &std::path::Path) -> io::Result<PathBuf> {
        if root == self.project_root {
            Ok(self.project_data_dir.clone())
        } else {
            project_storage::resolve(&self.project_data_dir.join("executions"), root)
        }
    }

    fn shared_context_at(
        &mut self,
        root: &std::path::Path,
        key: &std::path::Path,
    ) -> Result<Arc<Mutex<reverie_context::ContextEngine>>> {
        if !self.contexts.contains_key(key) {
            let context =
                reverie_context::ContextEngine::open(root, &key.join("context/rust-3.0.sqlite3"))?;
            self.contexts
                .insert(key.to_owned(), Arc::new(Mutex::new(context)));
        }
        Ok(self.contexts[key].clone())
    }

    pub fn context_engine(&mut self) -> Result<MutexGuard<'_, reverie_context::ContextEngine>> {
        self.shared_context()?;
        self.contexts[&self.project_data_dir]
            .lock()
            .map_err(|_| "Context Engine lock was poisoned.".into())
    }

    fn workspace(&self, config: &Value) -> Value {
        json!({"project_root":self.project_root,"project_name":self.project_root.file_name().unwrap_or_default().to_string_lossy(),"project_data_dir":self.project_data_dir,"config_path":self.config.path,"mode":config["mode"].as_str().unwrap_or("reverie"),"active_source":config["active_model_source"].as_str().unwrap_or("standard"),"active_model":models::active_summary(config),"index_ready":self.context_status()["ready"],"context_engine":self.context_status()})
    }

    fn state(&mut self) -> Result<Value> {
        let config = self.session_config(
            self.view_session.clone().as_deref(),
            models::SelectionUse::State,
        )?;
        let sessions = self.session_store()?.list()?;
        let skills = self.skills_state(self.view_session.clone().as_deref(), false)?;
        let commands = self.commands_payload(self.view_session.clone().as_deref())?;
        Ok(
            json!({"protocol_version":1,"core":{"version":VERSION,"interface_version":"1.0","implementation":"rust","release_status":"development"},"workspace":self.workspace(&config),"models":models::sources(&config),"settings":self.media_settings_view(&config,self.view_session.as_deref())?,"sessions":sessions,"capabilities":{"actions":ACTIONS},
                "plugins":plugins::PluginStore::new(&self.app_root)?.state(Some(&self.project_root))?,
                "skills":skills,
                "commands":commands,
                "recovery":{"available":false,"status":"migration_pending","summary":{"available":false},"operations":[],"checkpoints":[]}}),
        )
    }

    fn configure_project(&mut self, root: &str) -> Result<()> {
        let project = config::canonical_project(std::path::Path::new(root))?;
        let project_data_dir = if project == self.project_root {
            self.project_data_dir.clone()
        } else {
            project_storage::resolve(&self.app_root.join(".reverie/projects"), &project)?
        };
        let workspace_path = project_data_dir.join("config.json");
        let workspace_mode = if !self.assistant_mode && workspace_path.exists() {
            config::ConfigStore::at(workspace_path.clone()).load()?["use_workspace_config"]
                .as_bool()
                .unwrap_or(false)
        } else {
            false
        };
        let config = if workspace_mode {
            config::ConfigStore::at(workspace_path)
        } else {
            config::ConfigStore::new(&self.app_root)
        };
        media_settings::auto_migrate(&config)?;
        let database = project_data_dir.join("context/rust-3.0.sqlite3");
        let context = if !self.contexts.contains_key(&project_data_dir) && database.is_file() {
            Some(reverie_context::ContextEngine::open(&project, &database)?)
        } else {
            None
        };
        if project != self.project_root {
            self.sessions = None;
            if !self.assistant_mode {
                self.view_session = None;
            }
            self.project_root = project;
            self.project_data_dir = project_data_dir;
        }
        self.workspace_mode = workspace_mode;
        self.config = config;
        if let Some(context) = context {
            self.contexts
                .insert(self.project_data_dir.clone(), Arc::new(Mutex::new(context)));
        }
        Ok(())
    }

    fn handle(&mut self, action: &str, payload: &Value) -> Result<(&'static str, Value)> {
        if ACTIONS.contains(&action) && action.starts_with("rats") {
            return self.dispatch_rats_action(action, payload);
        }
        if action == "hello" {
            return Ok((
                "ready",
                json!({"protocol_version":1,"project_root":self.project_root,"kernel":kernel_info(),"capabilities":{"actions":ACTIONS}}),
            ));
        }
        if action == "shutdown" {
            self.rats.shutdown()?;
            return Ok(("shutdown", json!({})));
        }
        if !ACTIONS.contains(&action) {
            return Err(format!("Unknown action: {action}").into());
        }
        if action == "listApiKeyEnvironmentVariables" {
            return Ok((
                "provider.environment",
                json!({"names":models::api_key_environment_names()}),
            ));
        }
        // A read must never switch the active workspace or assistant on behalf of a link.
        if action == "resolveGeneratedMedia" {
            return self.resolve_generated_media(payload);
        }
        if matches!(
            action,
            "getTokenStatistics" | "exportTokenStatistics" | "setTokenPrice"
        ) {
            return self.handle_token_usage(action, payload);
        }
        if action == "getFileChanges" {
            return self.handle_file_changes(payload);
        }
        if action == "discardPendingSteering" {
            return self.handle_discard_pending_steering(payload);
        }
        if action == "searchSessions" {
            return self.handle_session_search(payload);
        }
        if action == "exportSession" {
            return self.handle_session_export(payload);
        }
        if action == "previewProjectDataDeletion" {
            return self.preview_project_data_deletion(payload);
        }
        self.preflight_transcript_mutation(action, payload)?;
        self.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            self.configure_project(root)?;
        }
        match action {
            "getImageModelSources"
            | "getVideoModelSources"
            | "selectImageModel"
            | "selectVideoModel"
            | "setMediaConfig"
            | "migrateMediaConfig" => self.handle_media(action, payload),
            "getView" | "setViewState" | "updateViewModelContext" => {
                self.handle_views(action, payload)
            }
            "listCommands" | "resolveComputerImage" => self.handle_support(action, payload),
            "listPlugins" | "refreshPlugins" => Ok((
                "plugins",
                json!({"plugins":plugins::PluginStore::new(&self.app_root)?.state(Some(&self.project_root))?}),
            )),
            "inspectPlugin" => Ok((
                "plugin.inspect",
                plugins::PluginStore::new(&self.app_root)?.inspect(
                    payload["pluginId"]
                        .as_str()
                        .ok_or("pluginId is required.")?,
                    Some(&self.project_root),
                )?,
            )),
            "listMarkets" => Ok((
                "markets",
                json!({"markets":markets::state(&self.app_root)?}),
            )),
            "addMarket" => Ok((
                "market.updated",
                markets::add(&self.app_root, serde_json::from_value(payload.clone())?)?,
            )),
            "removeMarket" => Ok((
                "market.updated",
                markets::remove(&self.app_root, serde_json::from_value(payload.clone())?)?,
            )),
            "queryMarket" => Ok((
                "market.entries",
                markets::entries(&self.app_root, &serde_json::from_value(payload.clone())?)?,
            )),
            "setMarketEnabled" => Ok((
                "market.updated",
                markets::set_enabled(&self.app_root, serde_json::from_value(payload.clone())?)?,
            )),
            "listSkills" | "refreshSkills" | "inspectSkill" | "lookupSkill" | "pinSkill"
            | "unpinSkill" | "clearPinnedSkills" => self.handle_skills(action, payload),
            "initialize" => {
                let root = self.project_root.to_string_lossy().into_owned();
                self.configure_project(&root)?;
                Ok(("state", json!({"state":self.state()?})))
            }
            "getState" => Ok(("state", json!({"state":self.state()?}))),
            "getContextStatus" => Ok((
                "context.status",
                json!({"context_engine":self.context_status()}),
            )),
            "indexWorkspace" => {
                let rebuild = payload
                    .get("rebuildHistory")
                    .map(|value| value.as_bool().ok_or("rebuildHistory must be boolean."))
                    .transpose()?
                    .unwrap_or(false);
                if rebuild && self.assistant_mode {
                    return Err(
                        "Project history rebuild cannot use assistant conversations.".into(),
                    );
                }
                let result = self
                    .context_engine()?
                    .index(payload["force"].as_bool().unwrap_or(false))?;
                let config = self.scoped_effective()?;
                let mut reply = json!({"result":result,"workspace":self.workspace(&config)});
                if rebuild {
                    let index = crate::memory::MemoryIndexer::new(
                        &self.project_data_dir,
                        &self.project_root,
                    )?;
                    let snapshots = crate::host::history::snapshots(self.session_store()?, &index)?;
                    let revision = index.status()?["revision"]
                        .as_u64()
                        .ok_or("History index revision is unavailable.")?;
                    reply["history"] = index.rebuild(&snapshots, revision, &|| false)?;
                }
                Ok(("workspace.indexed", reply))
            }
            "queryContext" => {
                let query = string(payload, "query")?;
                let results = self.context_engine()?.query(
                    query,
                    payload["limit"].as_u64().unwrap_or(10) as usize,
                    payload["estimatedTokens"].as_u64().unwrap_or(12000) as usize,
                )?;
                Ok((
                    "context.results",
                    json!({"results":results,"context_engine":self.context_status()}),
                ))
            }
            "workspaceMentions" => {
                let query = payload["query"].as_str().unwrap_or_default();
                let paths = self
                    .context_engine()?
                    .paths(query, payload["limit"].as_u64().unwrap_or(80) as u32)?;
                let mentions:Vec<Value>=paths.into_iter().map(|path|json!({"name":path.rsplit('/').next().unwrap_or(&path),"path":path,"kind":"file"})).collect();
                Ok((
                    "workspace.mentions",
                    json!({"items":mentions,"mentions":mentions,"context_engine":self.context_status()}),
                ))
            }
            "listSessions" => Ok((
                "sessions",
                json!({"sessions":self.session_store()?.list()?}),
            )),
            "getRecovery" => self.handle_recovery_read(payload),
            "getContextUsage" => {
                let selected = payload["sessionId"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| self.view_session.clone());
                let defaults = self.scoped_effective()?;
                let store = self.session_store()?;
                let id = selected.or(store.selected()?);
                let usage = if let Some(id) = id {
                    let page = store.page(&id, None, 1)?;
                    let configuration = page
                        .metadata
                        .get("runtime_config")
                        .cloned()
                        .unwrap_or_else(|| models::capture(&defaults));
                    let configuration = models::resolve(&defaults, &configuration)?;
                    let mut usage =
                        host::describe_context_usage(&store.history(&id)?, &configuration);
                    usage["session_id"] = json!(id);
                    usage["revision"] = json!(page.revision);
                    usage["compaction_policy"] =
                        host::describe_compaction_policy(store, &id, &configuration)?;
                    usage
                } else {
                    Value::Null
                };
                Ok(("context.usage", json!({"usage":usage})))
            }
            "queueConversationRun" => self.queue_recovery_run(payload),
            "updateConversationRun" => self.update_recovery_run(payload),
            "listConversationRuns" => Ok((
                "conversation.runs",
                json!({"runs":self.session_store()?.list_runs(string(payload,"sessionId")?,payload["limit"].as_i64().unwrap_or(60))?}),
            )),
            "recoverConversationRuns" => Ok((
                "conversation.runs",
                json!({"runs":self.session_store()?.recover_runs(&[])?}),
            )),
            "createSession" => {
                let page = self.create_session(
                    payload["name"].as_str(),
                    payload["sourceSessionId"].as_str(),
                    payload.get("configuration"),
                )?;
                self.view_session = Some(page.id.clone());
                let skills = self.skills_state(Some(&page.id), false)?;
                Ok((
                    "session.created",
                    json!({"session":page,"sessions":self.session_store()?.list()?,"skills":skills}),
                ))
            }
            "getSession" => {
                let id = string(payload, "sessionId")?.to_owned();
                let page = self.session_store()?.page(
                    &id,
                    payload["before"].as_i64(),
                    payload["limit"].as_i64().unwrap_or(60),
                )?;
                if payload["select"].as_bool().unwrap_or(true) && payload["before"].is_null() {
                    self.session_store()?.select(&id)?;
                    self.view_session = Some(id.clone());
                }
                if payload["markRead"].as_bool().unwrap_or(false) {
                    self.session_store()?.mark_read(&id)?;
                }
                let skills = self.skills_state(Some(&id), false)?;
                let mut page = serde_json::to_value(page)?;
                if !self.assistant_mode && payload["before"].is_null() {
                    let pending = self.session_store()?.unsent_steering(&id)?;
                    if !pending.is_empty() {
                        page["pending_steering"] = json!(pending);
                    }
                }
                Ok((
                    "session",
                    json!({"session":page,"sessions":self.session_store()?.list()?,"skills":skills}),
                ))
            }
            "forkSession" | "rewindSession" => self.handle_transcript(action, payload),
            "renameSession" => {
                let id = string(payload, "sessionId")?;
                self.session_store()?.rename(id, string(payload, "name")?)?;
                let page = self.session_store()?.page(id, None, 60)?;
                Ok((
                    "session.updated",
                    json!({"session":page,"sessions":self.session_store()?.list()?}),
                ))
            }
            "archiveSession" => {
                let archived = payload["archived"]
                    .as_bool()
                    .ok_or("archived must be boolean.")?;
                self.session_store()?.update_metadata(
                    string(payload, "sessionId")?,
                    Map::from_iter([("archived".into(), json!(archived))]),
                    payload["revision"]
                        .as_i64()
                        .ok_or("Conversation revision is required.")?,
                )?;
                Ok((
                    "sessions",
                    json!({"sessions":self.session_store()?.list()?}),
                ))
            }
            "deleteSession" | "deleteSessions" => self.handle_delete_sessions(
                action,
                payload,
                &tokio_util::sync::CancellationToken::new(),
            ),
            "getConversationConfig" => {
                let id = string(payload, "sessionId")?;
                let mut page = self.session_store()?.page(id, None, 1)?;
                let defaults = self.scoped_effective()?;
                let mut snapshot = page
                    .metadata
                    .get("runtime_config")
                    .cloned()
                    .unwrap_or_else(|| models::capture(&defaults));
                if let Some(replacement) = payload.get("configuration") {
                    models::resolve(&self.scoped_effective()?, replacement)?;
                    snapshot = models::without_secrets(replacement);
                    page.revision = self.session_store()?.update_metadata(
                        id,
                        Map::from_iter([("runtime_config".into(), snapshot.clone())]),
                        payload["revision"]
                            .as_i64()
                            .ok_or("Conversation revision is required.")?,
                    )?;
                } else if !page.metadata.contains_key("runtime_config") {
                    page.revision = self.session_store()?.update_metadata(
                        id,
                        Map::from_iter([("runtime_config".into(), snapshot.clone())]),
                        page.revision,
                    )?;
                }
                let defaults = self.scoped_effective()?;
                let selected = payload.get("executionConfiguration").unwrap_or(&snapshot);
                let inspection = payload.get("executionConfiguration").is_none();
                let selection_error = if inspection {
                    models::resolve(&defaults, selected)
                        .err()
                        .map(|error| error.to_string())
                } else {
                    None
                };
                let config = if inspection {
                    models::resolve_selection(&defaults, selected, models::SelectionUse::State)
                        .unwrap_or_else(|_| defaults.clone())
                } else {
                    models::resolve(&defaults, selected)?
                };
                let active_model = if selection_error.is_some() {
                    Value::Null
                } else {
                    models::active_summary(&config)
                };
                let mut sources = models::sources(&config);
                sources["active_model"] = active_model.clone();
                let fields = json!({"configuration":snapshot,"revision":page.revision,"error":selection_error.unwrap_or_default(),"ownership":{"assistant_id":page.metadata.get("assistant_id"),"workspace":page.metadata.get("workspace_path"),"session_id":id},"active_model":active_model,"models":sources,"workspace":self.workspace(&config),"settings":models::settings(&config,&self.config.path,self.workspace_mode)});
                Ok(("conversation.config", fields))
            }
            "getWorkspaceConfig" => {
                self.view_session = None;
                let config = self.scoped_effective()?;
                Ok((
                    "workspace.config",
                    json!({"models":models::sources(&config),"workspace":self.workspace(&config),"settings":models::settings(&config,&self.config.path,self.workspace_mode)}),
                ))
            }
            "getModelSources" => {
                let config = self
                    .session_config(payload["sessionId"].as_str(), models::SelectionUse::Catalog)?;
                Ok(("models", json!({"models":models::sources(&config)})))
            }
            "selectModel" => {
                let source = payload["source"].as_str().unwrap_or("standard");
                if source == "custom" {
                    let defaults = self.scoped_effective()?;
                    let provider = payload["providerId"]
                        .as_str()
                        .or_else(|| defaults["custom_providers"]["active_provider_id"].as_str())
                        .ok_or("Custom provider id is required.")?;
                    let model = payload["modelId"]
                        .as_str()
                        .or(payload["model"].as_str())
                        .ok_or("Model id is required.")?;
                    let context = payload
                        .get("contextLimit")
                        .map(|value| {
                            value
                                .as_u64()
                                .ok_or("contextLimit must be a positive integer.")
                        })
                        .transpose()?;
                    let selected = self.select_custom_model(
                        provider,
                        model,
                        context,
                        payload["reasoning"].as_str(),
                        payload["sessionId"].as_str(),
                    )?;
                    return Ok((
                        "model.selected",
                        json!({"models":models::sources(&selected),"selected":models::public_view(&models::active(&selected).ok_or("Selected custom model is unavailable.")?),"workspace":self.workspace(&selected)}),
                    ));
                }
                if !matches!(source, "standard" | "modelscope" | "nvidia" | "opencode")
                    && !models::named::supported(source)
                {
                    return Err(
                        format!("Provider source {source} has not yet been migrated.").into(),
                    );
                }
                let model = payload["modelId"]
                    .as_str()
                    .or_else(|| payload["model"].as_str())
                    .ok_or("Model id is required.")?;
                let choose = |mut config: Value, snapshot: &Value| -> io::Result<Value> {
                    config["active_model_source"] = json!(source);
                    if matches!(source, "modelscope" | "nvidia" | "opencode")
                        || models::named::supported(source)
                    {
                        if snapshot["model_ref"]["source"] == source {
                            models::apply_provider_settings(
                                source,
                                &mut config[source],
                                &snapshot["provider_settings"],
                            );
                        }
                        models::choose_provider(
                            source,
                            &mut config[source],
                            model,
                            payload["reasoning"].as_str(),
                        )?;
                        return Ok(config);
                    }
                    let index = models::selection_index(
                        config["models"]
                            .as_array()
                            .ok_or_else(|| io::Error::other("Model inventory is missing."))?,
                        model,
                        &payload["profileId"],
                    )?;
                    config["active_model_index"] = json!(index);
                    Ok(config)
                };
                let selected = if let Some(id) = payload["sessionId"].as_str() {
                    let page = self.session_store()?.page(id, None, 1)?;
                    let selected = choose(
                        self.scoped_effective()?,
                        page.metadata.get("runtime_config").unwrap_or(&Value::Null),
                    )?;
                    let mut snapshot = page
                        .metadata
                        .get("runtime_config")
                        .cloned()
                        .unwrap_or_else(|| models::capture(&selected));
                    let mut captured = models::capture(&selected);
                    snapshot["model_ref"] = captured["model_ref"].take();
                    snapshot["provider_settings"] = captured["provider_settings"].take();
                    let selected = models::resolve(&selected, &snapshot)?;
                    self.session_store()?.update_metadata(
                        id,
                        Map::from_iter([("runtime_config".into(), snapshot)]),
                        page.revision,
                    )?;
                    selected
                } else if matches!(source, "modelscope" | "nvidia" | "opencode")
                    || models::named::supported(source)
                {
                    let cfg = self.config.activate_provider(
                        source,
                        |cfg| {
                            models::choose_provider(
                                source,
                                cfg,
                                model,
                                payload["reasoning"].as_str(),
                            )
                        },
                        |effective| {
                            session::defaults::freeze_inheriting(
                                &self.app_root,
                                &self.project_data_dir,
                                &self.project_root,
                                self.workspace_mode,
                                effective,
                            )
                        },
                    )?;
                    let mut selected = self.scoped_effective()?;
                    selected[source] = cfg;
                    selected["active_model_source"] = json!(source);
                    selected
                } else {
                    let mut selected = Value::Null;
                    self.config.update(|root| {
                        selected = choose(self.scoped_effective()?, &Value::Null)?;
                        for key in [
                            "active_model_source",
                            "active_model_index",
                            "standard_selection_revision",
                        ] {
                            if let Some(value) = selected.get(key) {
                                root.insert(key.into(), value.clone());
                            }
                        }
                        Ok(())
                    })?;
                    selected
                };
                let model = if models::named::supported(source) {
                    models::active_summary(&selected)
                } else if matches!(source, "modelscope" | "nvidia") {
                    let cfg = &selected[source];
                    json!({"model":cfg["selected_model_id"],"model_display_name":cfg["selected_model_display_name"],"provider":"openai-chat"})
                } else {
                    models::without_secrets(
                        &models::active(&selected).ok_or("Selected model is unavailable.")?,
                    )
                };
                Ok((
                    "model.selected",
                    json!({"models":models::sources(&selected),"selected":model,"workspace":self.workspace(&selected)}),
                ))
            }
            "setProviderConfig" => {
                let source = payload["source"].as_str().unwrap_or_default();
                self.config
                    .update_provider(source, false, |cfg| match source {
                        "modelscope" => modelscope::patch(cfg, payload),
                        "nvidia" => nvidia::patch(cfg, payload),
                        "opencode" => opencode::patch(cfg, payload),
                        source if models::named::supported(source) => {
                            models::named::patch(cfg, source, payload)
                        }
                        _ => Err(io::Error::other("Unsupported provider configuration.")),
                    })?;
                let effective = self
                    .session_config(payload["sessionId"].as_str(), models::SelectionUse::Catalog)?;
                Ok((
                    "provider.updated",
                    json!({"models":models::sources(&effective),"workspace":self.workspace(&effective)}),
                ))
            }
            "revealProviderSecret" => {
                let config = self.scoped_effective()?;
                if payload["field"].as_str().unwrap_or("api_key") != "api_key" {
                    return Err("Unknown secret field.".into());
                }
                if payload["kind"] == "custom" {
                    let reference = payload["providerId"]
                        .as_str()
                        .ok_or("providerId is required.")?;
                    let record = custom_providers::find(&config["custom_providers"], reference)?;
                    let (_, key) =
                        custom_providers::api_key_with(&record, |name| std::env::var(name).ok());
                    return Ok(("provider.secret", json!({"value":key.unwrap_or_default()})));
                }
                let row = match payload["kind"].as_str() {
                    Some("provider")
                        if matches!(
                            payload["source"].as_str(),
                            Some("modelscope" | "nvidia" | "opencode")
                        ) =>
                    {
                        &config[payload["source"].as_str().unwrap()]
                    }
                    Some("standard") => {
                        let items = config["models"]
                            .as_array()
                            .ok_or("Missing model inventory.")?;
                        &items[models::edit_index(items, payload)?]
                    }
                    _ => return Err("Unsupported provider secret.".into()),
                };
                Ok((
                    "provider.secret",
                    json!({"value":row["api_key"].as_str().unwrap_or("")}),
                ))
            }
            "addStandardModel" | "updateStandardModel" | "deleteStandardModel" => {
                self.scoped_effective()?;
                let mut edited_index = 0;
                let mut added_profile = None;
                self.config.update_standard_models(|items, active| {
                    if action == "deleteStandardModel" {
                        let index = models::edit_index(items, payload)?;
                        items.remove(index);
                        *active = active
                            .saturating_sub(usize::from(index < *active))
                            .min(items.len().saturating_sub(1));
                        edited_index = index;
                    } else {
                        let mut model = payload
                            .get("model")
                            .filter(|model| model.is_object())
                            .unwrap_or(payload)
                            .as_object()
                            .cloned()
                            .ok_or_else(|| io::Error::other("Model settings are required."))?;
                        models::normalize_key_edit(&mut model)?;
                        if action == "addStandardModel"
                            && model
                                .get("model")
                                .and_then(Value::as_str)
                                .is_none_or(|m| m.trim().is_empty())
                        {
                            return Err(io::Error::other("Model id is required."));
                        }
                        if action == "addStandardModel" {
                            let profile = model.entry("profile_id").or_insert_with(|| {
                                json!(uuid::Uuid::new_v4().simple().to_string())
                            });
                            let id = profile
                                .as_str()
                                .filter(|id| !id.is_empty())
                                .ok_or_else(|| io::Error::other("Invalid model profile id."))?;
                            if items.iter().any(|item| item["profile_id"] == id) {
                                return Err(io::Error::other("Model profile id already exists."));
                            }
                            added_profile = Some(id.to_owned());
                            edited_index = items.len();
                            items.push(json!(model));
                        } else {
                            let index = models::edit_index(items, payload)?;
                            let existing = &mut items[index];
                            let profile = existing["profile_id"].clone();
                            edited_index = index;
                            models::preserve_redacted_urls(existing, &mut model, payload);
                            let mut values = existing.as_object().cloned().unwrap_or_default();
                            values.extend(model);
                            if let Some(cleared) = payload["clearFields"].as_array() {
                                for field in cleared.iter().filter_map(Value::as_str) {
                                    values.remove(field);
                                }
                            }
                            if !profile.is_null() {
                                values.insert("profile_id".into(), profile);
                            }
                            *existing = json!(values);
                        }
                    }
                    Ok(())
                })?;
                let effective = self.scoped_effective()?;
                let mut reply = json!({"index":edited_index,"models":models::sources(&effective),"workspace":self.workspace(&effective)});
                if let Some(id) = added_profile {
                    reply["profile_id"] = json!(id);
                }
                Ok(("standard-model.updated", reply))
            }
            "listSettings" => {
                let config = self
                    .session_config(payload["sessionId"].as_str(), models::SelectionUse::State)?;
                Ok((
                    "settings",
                    json!({"settings":self.media_settings_view(&config,payload["sessionId"].as_str())?}),
                ))
            }
            "setSetting" => {
                let key = string(payload, "key")?;
                let value = payload.get("value").ok_or("Setting value is required.")?;
                models::validate_setting(key, value)?;
                let config = if let Some(id) = payload["sessionId"].as_str() {
                    let page = self.session_store()?.page(id, None, 1)?;
                    let defaults = self.scoped_effective()?;
                    let mut snapshot = page
                        .metadata
                        .get("runtime_config")
                        .cloned()
                        .unwrap_or_else(|| models::capture(&defaults));
                    if key == "api_proxy" {
                        snapshot["settings"][key] =
                            models::resolve_proxy(&defaults[key], &snapshot["settings"][key]);
                    }
                    let previous_proxy = snapshot["settings"]["api_proxy"].clone();
                    models::assign_public_setting(
                        snapshot["settings"]
                            .as_object_mut()
                            .ok_or("Invalid conversation settings.")?,
                        key,
                        value,
                        payload,
                    )?;
                    if key == "api_proxy" && snapshot["settings"][key] != previous_proxy {
                        let edited = &snapshot["settings"][key];
                        let address = models::without_secrets(&json!({key:edited}))[key].clone();
                        let configured =
                            models::without_secrets(&json!({key:defaults[key]}))[key].clone();
                        if address != *edited || address == configured {
                            self.config
                                .update(|fields| models::assign_setting(fields, key, edited))?;
                        }
                    }
                    snapshot = models::without_secrets(&snapshot);
                    let defaults = self.scoped_effective()?;
                    let config = models::resolve_selection(
                        &defaults,
                        &snapshot,
                        models::SelectionUse::State,
                    )?;
                    self.session_store()?.update_metadata(
                        id,
                        Map::from_iter([("runtime_config".into(), snapshot)]),
                        page.revision,
                    )?;
                    config
                } else {
                    self.config.update(|fields| {
                        models::assign_public_setting(fields, key, value, payload)
                    })?;
                    self.scoped_effective()?
                };
                Ok((
                    "setting.updated",
                    json!({"success":true,"message":"Setting updated.","settings":models::settings(&config,&self.config.path,self.workspace_mode),"workspace":self.workspace(&config)}),
                ))
            }
            _ => Err(format!("Unknown action: {action}").into()),
        }
    }

    pub fn dispatch(&mut self, request: Request) -> Reply {
        match self.handle(request.action.trim(), &request.payload) {
            Ok((kind, fields)) => Reply::new(
                Some(request.id),
                kind,
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(request.id, error),
        }
    }
}

fn string<'a>(payload: &'a Value, key: &str) -> Result<&'a str> {
    payload[key]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{key} is required.").into())
}

#[cfg(test)]
mod rats_dispatch_contract_tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, tempfile::TempDir, Kernel) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        (project, app, kernel)
    }

    fn cached_request(id: Value) -> Request {
        Request {
            id,
            action: "ratsStateCached".into(),
            payload: json!({}),
        }
    }

    fn assert_cached_reply(reply: &Reply, id: &Value) {
        assert_eq!(reply.id.as_ref(), Some(id));
        assert_eq!(reply.kind, "rats.state");
        assert!(reply.fields.get("rats").is_some());
    }

    fn assert_bounded_error(reply: &Reply, id: &Value) {
        assert_eq!(reply.id.as_ref(), Some(id));
        assert_eq!(reply.kind, "error");
        let error = reply.fields["error"].as_str().expect("error text");
        assert!(!error.is_empty());
        assert!(
            error.len() <= 256,
            "RATS error exceeded the bounded envelope"
        );
        assert!(!error.contains("synthetic-secret"));
    }

    #[test]
    fn direct_kernel_handle_returns_cached_state_kind_and_fields() {
        let (_project, _app, mut kernel) = fixture();
        let (kind, fields) = kernel.handle("ratsStateCached", &json!({})).unwrap();
        assert_eq!(kind, "rats.state");
        assert!(fields.get("rats").is_some());
    }

    #[test]
    fn direct_kernel_dispatch_preserves_cached_state_request_id_and_kind() {
        let (_project, _app, mut kernel) = fixture();
        let id = json!({"sdk":"rats-cached","sequence":7});
        let reply = kernel.dispatch(cached_request(id.clone()));
        assert_cached_reply(&reply, &id);
    }

    #[tokio::test]
    async fn kernel_host_dispatch_preserves_cached_state_request_id_and_kind() {
        let (_project, _app, kernel) = fixture();
        let host = host::KernelHost::new(kernel);
        let id = json!({"sdk":"rats-host","sequence":8});
        let reply = host
            .dispatch(cached_request(id.clone()), Arc::new(|_| {}))
            .await;
        assert_cached_reply(&reply, &id);
    }

    #[tokio::test]
    async fn cancel_all_keeps_cached_rats_state_available() {
        let (_project, _app, kernel) = fixture();
        let host = host::KernelHost::new(kernel);
        host.cancel_all();
        let id = json!("after-cancel-all");
        let reply = host
            .dispatch(cached_request(id.clone()), Arc::new(|_| {}))
            .await;
        assert_cached_reply(&reply, &id);
    }

    #[tokio::test]
    async fn malformed_rats_payload_returns_bounded_errors_without_echoing_input() {
        let (_project, _app, mut kernel) = fixture();
        let malformed = json!({"root":{"sentinel":"synthetic-secret"}});
        let direct = kernel.handle("ratsRemoveRoot", &malformed).unwrap_err();
        assert!(direct.to_string().len() <= 256);
        assert!(!direct.to_string().contains("synthetic-secret"));

        let id = json!("malformed-direct-dispatch");
        let reply = kernel.dispatch(Request {
            id: id.clone(),
            action: "ratsRemoveRoot".into(),
            payload: malformed.clone(),
        });
        assert_bounded_error(&reply, &id);

        let (_project, _app, kernel) = fixture();
        let host = host::KernelHost::new(kernel);
        let id = json!("malformed-host-dispatch");
        let reply = host
            .dispatch(
                Request {
                    id: id.clone(),
                    action: "ratsRemoveRoot".into(),
                    payload: malformed,
                },
                Arc::new(|_| {}),
            )
            .await;
        assert_bounded_error(&reply, &id);
    }
}
