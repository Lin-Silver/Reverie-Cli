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
pub mod host;
pub mod lsp;
mod markets;
pub mod mcp;
pub mod models;
mod modelscope;
mod modes;
mod permissions;
pub mod plugins;
pub mod provider;
pub mod semantic_resources;
pub mod session;
mod session_actions;
mod skill_actions;
mod skills;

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
    view_session: Option<String>,
    workspace_mode: bool,
    assistant_mode: bool,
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
    "stopPrompt",
    "resolveApproval",
    "resolveUserInput",
    "listTools",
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
    "listConnectors",
    "discoverConnector",
    "authorizeConnector",
    "completeConnectorAuthorization",
    "cancelConnectorAuthorization",
    "revokeConnector",
    "setConnectorApiKey",
    "clearConnectorCredentials",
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
    "listApiKeyEnvironmentVariables",
    "revealProviderSecret",
    "selectModel",
    "setProviderConfig",
    "addStandardModel",
    "updateStandardModel",
    "deleteStandardModel",
    "listSettings",
    "setSetting",
    "listSessions",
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
        let project_data_dir = app_root
            .join(".reverie/projects")
            .join(config::project_name(&project_root));
        let config = config::ConfigStore::new(&app_root);
        let semantic = Arc::new(semantic_resources::SemanticResources::new(
            app_root.join(".reverie/resources/semantic"),
        ));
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
            view_session: None,
            workspace_mode: false,
            assistant_mode: false,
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

    fn session_config(&mut self, id: Option<&str>, purpose: models::SelectionUse) -> Result<Value> {
        let defaults = self.config.effective()?;
        let Some(id) = id else {
            return Ok(defaults);
        };
        let page = self.session_store()?.page(id, None, 1)?;
        match page.metadata.get("runtime_config") {
            Some(snapshot) => models::resolve_selection(&defaults, snapshot, purpose),
            None => Ok(defaults),
        }
    }

    pub fn context_status(&self) -> Value {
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
        if let Some(monitor) = self.monitors.get(&self.project_data_dir) {
            status["watcher"] = monitor.status();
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
        let key = self.context_key_for(root);
        self.shared_context_at(root, &key)
    }

    fn context_key_for(&self, root: &std::path::Path) -> PathBuf {
        if root == self.project_root {
            self.project_data_dir.clone()
        } else {
            self.project_data_dir
                .join("executions")
                .join(config::project_name(root))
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
        Ok(
            json!({"protocol_version":1,"core":{"version":VERSION,"interface_version":"1.0","implementation":"rust","release_status":"development"},"workspace":self.workspace(&config),"models":models::sources(&config),"settings":models::settings(&config,&self.config.path,self.workspace_mode),"sessions":sessions,"capabilities":{"actions":ACTIONS},
                "plugins":plugins::PluginStore::new(&self.app_root)?.state(Some(&self.project_root))?,
                "skills":skills,
                "commands":{"available":false,"status":"migration_pending","sections":[],"items":[]},
                "recovery":{"available":false,"status":"migration_pending","summary":{"available":false},"operations":[],"checkpoints":[]}}),
        )
    }

    fn configure_project(&mut self, root: &str) -> Result<()> {
        let project = config::canonical_project(std::path::Path::new(root))?;
        if project != self.project_root {
            self.sessions = None;
            if !self.assistant_mode {
                self.view_session = None;
            }
            self.project_root = project;
            self.project_data_dir = self
                .app_root
                .join(".reverie/projects")
                .join(config::project_name(&self.project_root));
        }
        let workspace_path = self.project_data_dir.join("config.json");
        self.workspace_mode = if !self.assistant_mode && workspace_path.exists() {
            config::ConfigStore::at(workspace_path.clone()).load()?["use_workspace_config"]
                .as_bool()
                .unwrap_or(false)
        } else {
            false
        };
        self.config = if self.workspace_mode {
            config::ConfigStore::at(workspace_path)
        } else {
            config::ConfigStore::new(&self.app_root)
        };
        let database = self.project_data_dir.join("context/rust-3.0.sqlite3");
        if !self.contexts.contains_key(&self.project_data_dir) && database.is_file() {
            self.shared_context()?;
        }
        Ok(())
    }

    fn handle(&mut self, action: &str, payload: &Value) -> Result<(&'static str, Value)> {
        if action == "hello" {
            return Ok((
                "ready",
                json!({"protocol_version":1,"project_root":self.project_root,"kernel":kernel_info(),"capabilities":{"actions":ACTIONS}}),
            ));
        }
        if action == "shutdown" {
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
        self.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            self.configure_project(root)?;
        }
        match action {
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
                let result = self
                    .context_engine()?
                    .index(payload["force"].as_bool().unwrap_or(false))?;
                let config = self.config.effective()?;
                Ok((
                    "workspace.indexed",
                    json!({"result":result,"workspace":self.workspace(&config)}),
                ))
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
            "getContextUsage" => {
                let selected = payload["sessionId"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| self.view_session.clone());
                let defaults = self.config.effective()?;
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
                    usage
                } else {
                    Value::Null
                };
                Ok(("context.usage", json!({"usage":usage})))
            }
            "queueConversationRun" => {
                let configuration = models::without_secrets(
                    payload
                        .get("configuration")
                        .ok_or("Task configuration is required.")?,
                );
                models::resolve(&self.config.effective()?, &configuration)?;
                let execution_root = payload["executionRoot"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.project_root.to_string_lossy().into_owned());
                let revision = self.session_store()?.register_run(
                    string(payload, "sessionId")?,
                    string(payload, "runId")?,
                    &configuration,
                    payload["configurationRevision"]
                        .as_i64()
                        .ok_or("Configuration revision is required.")?,
                    &execution_root,
                    &models::without_secrets(payload.get("request").unwrap_or(&json!({}))),
                )?;
                Ok(("conversation.run", json!({"revision":revision})))
            }
            "updateConversationRun" => {
                let result = payload.get("result").map(models::without_secrets);
                let revision = self.session_store()?.update_run(
                    string(payload, "sessionId")?,
                    string(payload, "runId")?,
                    string(payload, "state")?,
                    payload["revision"]
                        .as_i64()
                        .ok_or("Task revision is required.")?,
                    payload["executionRoot"].as_str(),
                    result.as_ref(),
                )?;
                Ok(("conversation.run", json!({"revision":revision})))
            }
            "listConversationRuns" => Ok((
                "conversation.runs",
                json!({"runs":self.session_store()?.list_runs(string(payload,"sessionId")?,payload["limit"].as_i64().unwrap_or(60))?}),
            )),
            "recoverConversationRuns" => Ok((
                "conversation.runs",
                json!({"runs":self.session_store()?.recover_runs(&[])?}),
            )),
            "createSession" => {
                let defaults = self.config.effective()?;
                let pins = self.pinned_skills(None)?;
                let mut snapshot = models::capture(&defaults);
                snapshot["pinned_skills"] = json!(pins);
                let metadata = Map::from_iter([
                    ("runtime_config".into(), snapshot),
                    ("pinned_skills".into(), json!(pins)),
                ]);
                let page = self
                    .session_store()?
                    .create(payload["name"].as_str(), metadata)?;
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
                Ok((
                    "session",
                    json!({"session":page,"sessions":self.session_store()?.list()?,"skills":skills}),
                ))
            }
            "forkSession" | "rewindSession" | "exportSession" => {
                self.handle_transcript(action, payload)
            }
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
            "deleteSession" | "deleteSessions" => {
                if payload["confirmed"] != true {
                    return Err("Deleting sessions requires confirmed=true.".into());
                }
                let ids = if action == "deleteSession" {
                    vec![string(payload, "sessionId")?.to_owned()]
                } else {
                    payload["sessionIds"]
                        .as_array()
                        .ok_or("sessionIds must be an array.")?
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .map(str::to_owned)
                                .ok_or("Session identifier must be text.")
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?
                };
                if ids.is_empty() {
                    return Err("At least one session id is required.".into());
                }
                for id in &ids {
                    self.session_store()?.page(id, None, 1)?;
                    if id == "aio-mainline" {
                        return Err("The persistent AiO mainline cannot be deleted.".into());
                    }
                }
                for id in &ids {
                    self.session_store()?.delete(id)?;
                }
                if self
                    .view_session
                    .as_ref()
                    .is_some_and(|id| ids.contains(id))
                {
                    self.view_session = None;
                }
                Ok((
                    if action == "deleteSession" {
                        "session.updated"
                    } else {
                        "sessions.deleted"
                    },
                    json!({"deleted_session_ids":ids,"session":null,"sessions":self.session_store()?.list()?}),
                ))
            }
            "getConversationConfig" => {
                let id = string(payload, "sessionId")?;
                let mut page = self.session_store()?.page(id, None, 1)?;
                let defaults = self.config.effective()?;
                let mut snapshot = page
                    .metadata
                    .get("runtime_config")
                    .cloned()
                    .unwrap_or_else(|| models::capture(&defaults));
                if let Some(replacement) = payload.get("configuration") {
                    models::resolve(&self.config.effective()?, replacement)?;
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
                let config = models::resolve(
                    &self.config.effective()?,
                    payload.get("executionConfiguration").unwrap_or(&snapshot),
                )?;
                let fields = json!({"configuration":snapshot,"revision":page.revision,"error":"","ownership":{"assistant_id":page.metadata.get("assistant_id"),"workspace":page.metadata.get("workspace_path"),"session_id":id},"active_model":models::active_summary(&config),"models":models::sources(&config),"workspace":self.workspace(&config),"settings":models::settings(&config,&self.config.path,self.workspace_mode)});
                Ok(("conversation.config", fields))
            }
            "getWorkspaceConfig" => {
                self.view_session = None;
                let config = self.config.effective()?;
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
                if !matches!(source, "standard" | "modelscope") {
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
                    if source == "modelscope" {
                        if snapshot["model_ref"]["source"] == source {
                            modelscope::apply_session_settings(
                                &mut config["modelscope"],
                                &snapshot["provider_settings"],
                            );
                        }
                        modelscope::choose(
                            &mut config["modelscope"],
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
                        self.config.effective()?,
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
                } else if source == "modelscope" {
                    let cfg = self.config.activate_modelscope(
                        |cfg| modelscope::choose(cfg, model, payload["reasoning"].as_str()),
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
                    let mut selected = self.config.effective()?;
                    selected["modelscope"] = cfg;
                    selected["active_model_source"] = json!(source);
                    selected
                } else {
                    let mut selected = Value::Null;
                    self.config.update(|root| {
                        selected = choose(self.config.effective()?, &Value::Null)?;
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
                let model = if source == "modelscope" {
                    let cfg = &selected["modelscope"];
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
                if payload["source"] != "modelscope" {
                    return Err("Unsupported provider configuration.".into());
                }
                self.config
                    .update_modelscope(false, |cfg| modelscope::patch(cfg, payload))?;
                let effective = self
                    .session_config(payload["sessionId"].as_str(), models::SelectionUse::Catalog)?;
                Ok((
                    "provider.updated",
                    json!({"models":models::sources(&effective),"workspace":self.workspace(&effective)}),
                ))
            }
            "revealProviderSecret" => {
                let config = self.config.effective()?;
                if payload["field"].as_str().unwrap_or("api_key") != "api_key" {
                    return Err("Unknown secret field.".into());
                }
                let row = match payload["kind"].as_str() {
                    Some("provider") if payload["source"] == "modelscope" => &config["modelscope"],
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
                self.config.effective()?;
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
                let effective = self.config.effective()?;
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
                    json!({"settings":models::settings(&config,&self.config.path,self.workspace_mode)}),
                ))
            }
            "setSetting" => {
                let key = string(payload, "key")?;
                let value = payload.get("value").ok_or("Setting value is required.")?;
                models::validate_setting(key, value)?;
                let config = if let Some(id) = payload["sessionId"].as_str() {
                    let page = self.session_store()?.page(id, None, 1)?;
                    let defaults = self.config.effective()?;
                    let mut snapshot = page
                        .metadata
                        .get("runtime_config")
                        .cloned()
                        .unwrap_or_else(|| models::capture(&defaults));
                    models::assign_setting(
                        snapshot["settings"]
                            .as_object_mut()
                            .ok_or("Invalid conversation settings.")?,
                        key,
                        value,
                    )?;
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
                    self.config
                        .update(|fields| models::assign_setting(fields, key, value))?;
                    self.config.effective()?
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
