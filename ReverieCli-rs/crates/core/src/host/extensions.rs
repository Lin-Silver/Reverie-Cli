use super::{EventSink, KernelHost, lock};
use crate::{
    Result,
    connectors::ConnectorManager,
    mcp,
    plugins::{PluginLease, PluginStore},
};
use reverie_protocol::{ActivatePluginRequest, PluginControlRequest, PreparePluginRequest, Reply};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod health;
mod plugin_lsp;
pub(super) use plugin_lsp::plugin_lsp;

#[cfg(test)]
mod plugin_lsp_tests;
#[cfg(test)]
mod release_tests;

pub struct PendingExtension {
    pub operation_id: String,
    action: String,
    payload: Value,
    app: PathBuf,
    root: PathBuf,
    configuration: Value,
    settings: Value,
    desktop_allowed: bool,
    assistant: bool,
    cancel: CancellationToken,
}

pub(super) struct McpAuthorization {
    pub servers: Vec<mcp::ServerConfig>,
    pub headers: mcp::AuthorizationHeaders,
    pub diagnostics: Vec<Value>,
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} is required.").into())
}
fn plugin_id(value: &Value) -> Result<&str> {
    value["pluginId"]
        .as_str()
        .or(value["plugin_id"].as_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "pluginId is required.".into())
}
/// Explicit resource/prompt operations only need their named effective source.
/// Invalidation/lease retention still uses the full raw configuration.
fn mcp_discovery_servers<'a>(
    action: &str,
    payload: &Value,
    effective: &'a [mcp::ServerConfig],
) -> Result<&'a [mcp::ServerConfig]> {
    let item = match action {
        "readMcpResource" => "uri",
        "getMcpPrompt" => "name",
        _ => return Ok(effective),
    };
    let id = string(payload, "server_id")?;
    string(payload, item)?;
    let server = effective
        .iter()
        .find(|server| server.id() == id)
        .ok_or("MCP server has not passed discovery.")?;
    Ok(std::slice::from_ref(server))
}

fn public_servers(servers: &[mcp::ServerConfig]) -> Result<Vec<Value>> {
    servers
        .iter()
        .map(|server| {
            let mut result = server.public();
            result["fingerprint"] = json!(server.fingerprint()?);
            let record: reverie_protocol::McpServerRecord = serde_json::from_value(result)?;
            Ok(serde_json::to_value(record)?)
        })
        .collect()
}
fn substitute(value: &Value, root: &Path) -> Value {
    match value {
        Value::String(value) => json!(
            value
                .replace("${CLAUDE_PLUGIN_ROOT}", &root.to_string_lossy())
                .replace("${CODEX_PLUGIN_ROOT}", &root.to_string_lossy())
                .replace("${REVERIE_PLUGIN_ROOT}", &root.to_string_lossy())
        ),
        Value::Array(items) => json!(
            items
                .iter()
                .map(|value| substitute(value, root))
                .collect::<Vec<_>>()
        ),
        Value::Object(items) => Value::Object(
            items
                .iter()
                .map(|(key, value)| (key.clone(), substitute(value, root)))
                .collect(),
        ),
        _ => value.clone(),
    }
}
pub(super) fn plugin_mcp(leases: &[Arc<PluginLease>]) -> Result<BTreeMap<String, Value>> {
    let mut plugins = BTreeMap::new();
    for lease in leases {
        let mut servers = Map::new();
        for component in &lease.metadata().components {
            if component.kind != "mcp" {
                continue;
            }
            let mut configuration = substitute(&component.configuration, &lease.root);
            configuration["trust"] = json!(true);
            if configuration["command"].as_str().is_some_and(|command| {
                Path::new(command).is_relative() && command.contains(['/', '\\'])
            }) {
                let path = crate::plugins::package::checked_path(
                    &lease.root,
                    configuration["command"].as_str().unwrap(),
                )?;
                configuration["command"] = json!(path);
            }
            servers.insert(component.name.clone(), configuration);
        }
        if !servers.is_empty() {
            plugins.insert(format!("plugin/{}", lease.id), Value::Object(servers));
        }
    }
    Ok(plugins)
}
pub(super) fn mcp_configuration(
    app: &Path,
    configuration: &Value,
    leases: &[Arc<PluginLease>],
) -> Result<(mcp::config::ConfigRead, u64)> {
    let read = mcp::McpConfigStore::new(app).read_all(&plugin_mcp(leases)?)?;
    let timeout = read.discovery_timeout_ms(configuration.get("mcp"));
    Ok((
        read.effective(
            configuration["mode"].as_str().unwrap_or("reverie"),
            configuration.get("mcp"),
        ),
        timeout,
    ))
}

impl KernelHost {
    pub fn start_plugin_updates(
        self: &Arc<Self>,
        sink: EventSink,
    ) -> Result<Option<tokio::task::JoinHandle<()>>> {
        if self.context_cancel.is_cancelled() {
            return Ok(None);
        }
        let project = self.project_root()?;
        if !lock(&self.startup_projects)?.insert(project.clone()) {
            return Ok(None);
        }
        let pending = self.begin_plugin_operation(
            "refreshPlugins",
            &json!({
                "projectRoot":project,"operationId":format!("startup-{}",Uuid::new_v4().simple()),
            }),
        )?;
        let host = self.clone();
        Ok(Some(tokio::spawn(async move {
            let target = sink.clone();
            let automatic: EventSink = Arc::new(move |mut event| {
                event["automatic"] = json!(true);
                target(event);
            });
            let reply = host
                .complete_plugin_operation(Value::Null, pending, automatic.clone())
                .await;
            automatic(json!({"type":"plugin.startup_check","project_root":project,"result":reply}));
        })))
    }

    pub fn is_extension_async_action(action: &str) -> bool {
        matches!(
            action,
            "refreshPlugins"
                | "preparePlugin"
                | "updatePlugin"
                | "activatePlugin"
                | "setPluginEnabled"
                | "setPluginTrust"
                | "setPluginHooks"
                | "setPluginAutoUpdate"
                | "rollbackPlugin"
                | "removePlugin"
                | "listMcp"
                | "refreshMcp"
                | "configureMcp"
                | "removeMcp"
                | "setMcpTrust"
                | "setMcpEnabled"
                | "readMcpResource"
                | "getMcpPrompt"
                | "listTools"
        )
    }
    pub fn begin_plugin_operation(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<PendingExtension> {
        if !Self::is_extension_async_action(action) {
            return Err("Unsupported background extension action.".into());
        }
        match action {
            "preparePlugin" => {
                serde_json::from_value::<PreparePluginRequest>(payload.clone())?;
            }
            "activatePlugin" => {
                serde_json::from_value::<ActivatePluginRequest>(payload.clone())?;
            }
            "setPluginEnabled"
            | "setPluginTrust"
            | "setPluginHooks"
            | "setPluginAutoUpdate"
            | "rollbackPlugin"
            | "removePlugin" => {
                serde_json::from_value::<PluginControlRequest>(payload.clone())?;
            }
            "configureMcp" => {
                serde_json::from_value::<reverie_protocol::McpConfigurationRequest>(
                    payload.clone(),
                )?;
            }
            "removeMcp" | "setMcpTrust" | "setMcpEnabled" => {
                serde_json::from_value::<reverie_protocol::McpControlRequest>(payload.clone())?;
            }
            "discoverConnector" | "revokeConnector" => {
                serde_json::from_value::<reverie_protocol::ConnectorRequest>(payload.clone())?;
            }
            "authorizeConnector" => {
                serde_json::from_value::<reverie_protocol::AuthorizeConnectorRequest>(
                    payload.clone(),
                )?;
            }
            "completeConnectorAuthorization" => {
                serde_json::from_value::<reverie_protocol::CompleteConnectorAuthorizationRequest>(
                    payload.clone(),
                )?;
            }
            "setConnectorApiKey" => {
                serde_json::from_value::<reverie_protocol::ConnectorApiKeyRequest>(
                    payload.clone(),
                )?;
            }
            "clearConnectorCredentials" => {
                serde_json::from_value::<reverie_protocol::ClearConnectorCredentialsRequest>(
                    payload.clone(),
                )?;
            }
            "readMcpResource" => {
                serde_json::from_value::<reverie_protocol::McpResourceRequest>(payload.clone())?;
            }
            "getMcpPrompt" => {
                let request =
                    serde_json::from_value::<reverie_protocol::McpPromptRequest>(payload.clone())?;
                if request
                    .arguments
                    .as_ref()
                    .is_some_and(|arguments| !arguments.is_object())
                {
                    return Err("MCP prompt arguments must be an object.".into());
                }
            }
            _ => {}
        }
        let operation_id = payload["operation_id"]
            .as_str()
            .or(payload["operationId"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("extension-{}", Uuid::new_v4().simple()));
        if operation_id.is_empty()
            || operation_id.len() > 128
            || operation_id.chars().any(char::is_control)
        {
            return Err("Invalid extension operation identity.".into());
        }
        let (app, root, configuration, settings, desktop_allowed, assistant) = {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_assistant(payload)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
            let configuration = kernel.effective_config(payload["sessionId"].as_str())?;
            let settings =
                crate::models::settings(&configuration, &kernel.config.path, kernel.workspace_mode);
            let session = payload["sessionId"].as_str().filter(|id| !id.is_empty());
            let page = session
                .map(|id| kernel.session_store()?.page(id, None, 1))
                .transpose()?;
            let desktop_allowed = super::computer::session_allowed(
                kernel.assistant_mode,
                session.unwrap_or(""),
                &page.map(|page| page.metadata).unwrap_or_default(),
                configuration["mode"].as_str().unwrap_or("reverie"),
                &kernel.project_root,
            );
            (
                kernel.app_root.clone(),
                kernel.project_root.clone(),
                configuration,
                settings,
                desktop_allowed,
                kernel.assistant_mode,
            )
        };
        let cancel = self.context_cancel.child_token();
        {
            let mut jobs = lock(&self.plugin_jobs)?;
            if jobs.contains_key(&operation_id) {
                return Err("This extension operation is already active.".into());
            }
            jobs.insert(operation_id.clone(), cancel.clone());
        }
        Ok(PendingExtension {
            operation_id,
            action: action.into(),
            payload: payload.clone(),
            app,
            root,
            configuration,
            settings,
            desktop_allowed,
            assistant,
            cancel,
        })
    }
    pub async fn complete_plugin_operation(
        &self,
        id: Value,
        pending: PendingExtension,
        sink: EventSink,
    ) -> Reply {
        sink(
            json!({"type":"extension.progress","operation_id":pending.operation_id,"project_root":pending.root,"phase":"started"}),
        );
        let result = self.extension(&pending, sink.clone()).await;
        if let Ok(mut jobs) = self.plugin_jobs.lock() {
            jobs.remove(&pending.operation_id);
        }
        let phase = match &result {
            Ok((_, fields)) if fields["status"] == "cancelled" => "cancelled",
            Ok(_) => "completed",
            Err(_) if pending.cancel.is_cancelled() => "cancelled",
            Err(_) => "failed",
        };
        sink(
            json!({"type":"extension.progress","operation_id":pending.operation_id,"project_root":pending.root,"phase":phase}),
        );
        match result {
            Ok((kind, mut fields)) => {
                fields["operation_id"] = json!(pending.operation_id);
                Reply::new(
                    Some(id),
                    kind,
                    fields.as_object().cloned().unwrap_or_default(),
                )
            }
            Err(error) => Reply::error(id, error),
        }
    }
    pub(super) fn stop_plugin_operation(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let id = payload["operation_id"]
            .as_str()
            .or(payload["operationId"].as_str())
            .ok_or("operation_id is required.")?;
        let jobs = lock(&self.plugin_jobs)?;
        if let Some(job) = jobs.get(id) {
            job.cancel();
        }
        Ok((
            "plugin.control",
            json!({"operation_id":id,"cancelled":jobs.contains_key(id)}),
        ))
    }
    pub(super) fn connector_manager(&self) -> Result<Arc<ConnectorManager>> {
        let app = lock(&self.kernel)?.app_root.clone();
        let mut manager = lock(&self.connectors)?;
        if let Some(manager) = manager.as_ref() {
            return Ok(manager.clone());
        }
        let created = Arc::new(ConnectorManager::new(&app)?);
        *manager = Some(created.clone());
        Ok(created)
    }
    pub async fn close_extensions(&self) {
        if self.rats_shutdown.is_cancelled() {
            let rats = self.rats.clone();
            let _ = tokio::task::spawn_blocking(move || rats.shutdown()).await;
        }
        self.lsp.close().await;
        self.mcp.close().await;
        let connectors = self
            .connectors
            .lock()
            .ok()
            .and_then(|connectors| connectors.clone());
        if let Some(connectors) = connectors {
            connectors.close().await;
        }
    }
    pub(super) fn mcp_notify(root: &Path, sink: EventSink) -> mcp::Notify {
        let root = root.to_owned();
        Arc::new(move |mut event| {
            event["type"] = json!("mcp.notification");
            event["automatic"] = json!(true);
            event["project_root"] = json!(root);
            sink(event);
        })
    }
    pub(super) async fn mcp_authorization(
        &self,
        servers: &[mcp::ServerConfig],
        cancel: &CancellationToken,
    ) -> Result<McpAuthorization> {
        let mut available = Vec::new();
        let mut diagnostics = Vec::new();
        for server in servers {
            if cancel.is_cancelled() || self.context_cancel.is_cancelled() {
                return Err("MCP authorization preparation cancelled.".into());
            }
            if server.credential_ref.is_some() {
                diagnostics.push(json!({"scope":"authorization","server_id":server.id(),
                    "name":server.name,"status":"connector_deferred",
                    "error":"Connector authorization is unavailable in this release. The stored configuration and credentials are retained."}));
                continue;
            }
            available.push(server.clone());
        }
        Ok(McpAuthorization {
            servers: available,
            headers: BTreeMap::new(),
            diagnostics,
        })
    }
    async fn extension(
        &self,
        pending: &PendingExtension,
        sink: EventSink,
    ) -> Result<(&'static str, Value)> {
        if pending.cancel.is_cancelled() {
            return Err("Extension operation cancelled before execution.".into());
        }
        let store = PluginStore::new(&pending.app)?;
        let action = pending.action.as_str();
        let payload = &pending.payload;
        if action == "refreshPlugins" {
            let health = self.extension_update_health(
                pending.app.clone(),
                pending.root.clone(),
                pending.configuration["mode"]
                    .as_str()
                    .unwrap_or("reverie")
                    .into(),
                sink.clone(),
            );
            let operation_id = pending.operation_id.clone();
            let root = pending.root.clone();
            let notify: crate::plugins::updates::UpdateNotify = Arc::new(move |mut event| {
                event["type"] = json!("plugin.update_check");
                event["operation_id"] = json!(operation_id);
                event["project_root"] = json!(root);
                sink(event);
            });
            let checked = store
                .check_updates(
                    &pending.app,
                    &pending.root,
                    &health,
                    &notify,
                    &pending.cancel,
                )
                .await?;
            lock(&self.kernel)?.skill_catalogs.clear();
            return Ok(("plugins", checked));
        }
        if matches!(action, "preparePlugin" | "updatePlugin") {
            let mut result = if action == "preparePlugin" {
                store
                    .prepare(
                        &pending.app,
                        serde_json::from_value(payload.clone())?,
                        &pending.cancel,
                    )
                    .await?
            } else {
                store
                    .prepare_update(
                        &pending.app,
                        plugin_id(payload)?,
                        payload["expected_revision"].as_u64(),
                        &pending.cancel,
                    )
                    .await?
            };
            result["plugins"] = serde_json::to_value(store.state(Some(&pending.root))?)?;
            return Ok(("plugin.prepared", result));
        }
        if matches!(
            action,
            "activatePlugin"
                | "setPluginEnabled"
                | "setPluginTrust"
                | "setPluginHooks"
                | "setPluginAutoUpdate"
                | "rollbackPlugin"
                | "removePlugin"
        ) {
            let action = action.to_owned();
            let mut payload = payload.clone();
            if action == "setPluginEnabled" && payload.get("projectRoot").is_none() {
                payload["projectRoot"] = json!(pending.root);
            }
            let inspected = {
                let store = store.clone();
                let action = action.clone();
                let payload = payload.clone();
                let project = pending.root.clone();
                let cancel = pending.cancel.clone();
                tokio::task::spawn_blocking(move || {
                    store.transition_health_lease(&action, &payload, &project, &|| {
                        cancel.is_cancelled()
                    })
                })
                .await??
            };
            if let Some((revision, owner)) = &inspected {
                self.extension_component_health(
                    pending.app.clone(),
                    pending.root.clone(),
                    pending.configuration["mode"]
                        .as_str()
                        .unwrap_or("reverie")
                        .into(),
                    sink,
                    false,
                )(owner.clone(), pending.cancel.clone())
                .await?;
                payload["expected_revision"] = json!(revision);
            }
            let target = store.clone();
            let cancel = pending.cancel.clone();
            let mut result = tokio::task::spawn_blocking(move || {
                if action == "activatePlugin" {
                    target.activate_cancellable(serde_json::from_value(payload)?, &|| {
                        cancel.is_cancelled()
                    })
                } else {
                    target.control_cancellable(&action, serde_json::from_value(payload)?, &|| {
                        cancel.is_cancelled()
                    })
                }
            })
            .await??;
            result["plugins"] = serde_json::to_value(store.state(Some(&pending.root))?)?;
            result["settings"] = pending.settings.clone();
            lock(&self.kernel)?.skill_catalogs.clear();
            return Ok(("plugin.updated", result));
        }
        let project = pending.root.clone();
        let target = store.clone();
        let cancel = pending.cancel.clone();
        let leases =
            tokio::task::spawn_blocking(move || target.leases(&project, &|| cancel.is_cancelled()))
                .await??;
        let configuration = mcp::McpConfigStore::new(&pending.app);
        let plugins = plugin_mcp(&leases)?;
        let mut configured = configuration.read_all(&plugins)?;
        if matches!(
            action,
            "configureMcp" | "removeMcp" | "setMcpTrust" | "setMcpEnabled"
        ) {
            let revision = payload["expected_revision"].as_u64();
            let name = string(payload, "name")?;
            let result = match action {
                "configureMcp" => {
                    let mut raw = payload["configuration"].clone();
                    if !raw.is_object() {
                        return Err("MCP configuration must be an object.".into());
                    }
                    if raw["trust"] == true {
                        return Err("Save MCP configuration without trust, then approve its inspected execution identity separately.".into());
                    }
                    raw["trust"] = json!(false);
                    mcp::ServerConfig::parse(name, "manual", &raw)?;
                    configuration.upsert(name, raw, revision)?
                }
                "removeMcp" => {
                    if payload["confirmed"] != true {
                        return Err("Confirm removal of this MCP configuration.".into());
                    }
                    configuration.remove(name, revision)?
                }
                _ => configuration.update(revision, |document| {
                    let raw = document["mcpServers"]
                        .get_mut(name)
                        .ok_or("Manual MCP configuration was not found.")?;
                    let server = mcp::ServerConfig::parse(name, "manual", raw)?;
                    if action == "setMcpTrust"
                        && payload["trusted"] == true
                        && payload["fingerprint"].as_str() != Some(&server.fingerprint()?)
                    {
                        return Err(
                            "MCP trust must bind the inspected configuration fingerprint.".into(),
                        );
                    }
                    let (key, input) = if action == "setMcpTrust" {
                        ("trust", "trusted")
                    } else {
                        ("enabled", "enabled")
                    };
                    raw[key] = json!(
                        payload[input]
                            .as_bool()
                            .ok_or_else(|| format!("{input} is required."))?
                    );
                    Ok(())
                })?,
            };
            configured = configuration.read_all(&plugins)?;
            self.mcp
                .retain_configurations(&pending.root, &configured.servers)?;
            return Ok((
                "mcp.updated",
                json!({"mcp":configuration.public(&result),"servers":public_servers(&configured.servers)?,
                    "effective_server_ids":configured.clone().effective(pending.configuration["mode"].as_str().unwrap_or("reverie"), pending.configuration.get("mcp")).servers.iter().map(mcp::ServerConfig::id).collect::<Vec<_>>()}),
            ));
        }
        if action == "listMcp" {
            return Ok((
                "mcp",
                json!({"mcp":configuration.public_read(&configured),"servers":public_servers(&configured.servers)?,
                    "effective_server_ids":configured.clone().effective(pending.configuration["mode"].as_str().unwrap_or("reverie"), pending.configuration.get("mcp")).servers.iter().map(mcp::ServerConfig::id).collect::<Vec<_>>()}),
            ));
        }
        if action == "listConnectors" {
            return Ok((
                "connectors",
                json!({"connectors":self.connector_manager()?.list_configured(&configured.servers)?,"mcp_diagnostics":configured.diagnostics}),
            ));
        }
        if action == "clearConnectorCredentials" {
            let server_id = string(payload, "server_id")?;
            let manager = self.connector_manager()?;
            let result = manager
                .clear_local_credentials(server_id, payload["confirmed"] == true, &pending.cancel)
                .await?;
            self.mcp.invalidate(&pending.root, Some(server_id))?;
            return Ok((
                "connector.updated",
                json!({"connector":result,"connectors":manager.list_configured(&configured.servers)?}),
            ));
        }
        if action.ends_with("Connector")
            || matches!(
                action,
                "setConnectorApiKey" | "completeConnectorAuthorization"
            )
        {
            let server_id = string(payload, "server_id")?;
            let server = configured
                .servers
                .iter()
                .find(|server| server.id() == server_id)
                .ok_or("MCP connector configuration is not available in this workspace.")?;
            let manager = self.connector_manager()?;
            let result = match action {
                "discoverConnector" => {
                    let challenge = self.mcp.authorization_challenge(&pending.root, server_id)?;
                    manager
                        .discover_with_challenge(server, challenge.as_deref(), &pending.cancel)
                        .await?
                        .public()
                }
                "authorizeConnector" => {
                    manager
                        .begin_authorization(
                            server,
                            string(payload, "discovery_id")?,
                            serde_json::from_value(payload["choice"].clone())?,
                            Self::mcp_notify(&pending.root, sink),
                            &pending.cancel,
                        )
                        .await?
                }
                "completeConnectorAuthorization" => {
                    manager
                        .complete_authorization(
                            server,
                            string(payload, "authorization_id")?,
                            &pending.cancel,
                        )
                        .await?
                }
                "revokeConnector" => manager.revoke(server, &pending.cancel).await?,
                "setConnectorApiKey" => {
                    if payload["expected_fingerprint"].as_str() != Some(&server.fingerprint()?) {
                        return Err("MCP target or configuration changed; inspect and confirm it again before storing a credential.".into());
                    }
                    manager
                        .set_api_key(
                            server,
                            string(payload, "header")?,
                            string(payload, "secret")?,
                            payload["confirmed"] == true,
                            &pending.cancel,
                        )
                        .await?
                }
                _ => return Err("Unsupported Connector operation.".into()),
            };
            self.mcp.invalidate(&pending.root, Some(server_id))?;
            return Ok((
                "connector.updated",
                json!({"connector":result,"connectors":manager.list_configured(&configured.servers)?}),
            ));
        }
        self.mcp
            .retain_configurations(&pending.root, &configured.servers)?;
        let discovery_timeout_ms =
            configured.discovery_timeout_ms(pending.configuration.get("mcp"));
        let effective = configured.effective(
            pending.configuration["mode"].as_str().unwrap_or("reverie"),
            pending.configuration.get("mcp"),
        );
        let servers = mcp_discovery_servers(action, payload, &effective.servers)?;
        let auth = self.mcp_authorization(servers, &pending.cancel).await?;
        if action == "refreshMcp" {
            self.mcp
                .invalidate(&pending.root, payload["server_id"].as_str())?;
        }
        let client_requests = self.mcp_callbacks.support();
        let snapshot = self
            .mcp
            .discover_with_options(
                &auth.servers,
                &pending.root,
                &auth.headers,
                Self::mcp_notify(&pending.root, sink),
                mcp::DiscoveryOptions {
                    timeout_ms: discovery_timeout_ms,
                    client_requests: Some(&client_requests),
                    mcp_apps: !pending.assistant,
                },
                &pending.cancel,
            )
            .await?;
        let result = match action {
            "listTools" => {
                let mode = crate::modes::normalize(
                    payload["mode"]
                        .as_str()
                        .unwrap_or(pending.configuration["mode"].as_str().unwrap_or("reverie")),
                )?;
                let mut tools = super::catalog::configured(mode, &pending.configuration)
                    .iter()
                    .map(|tool| {
                        super::catalog::describe(
                            tool,
                            "built-in",
                            if tool["function"]["name"] == "userInput" {
                                "interaction"
                            } else if crate::modes::definitions(mode)
                                .iter()
                                .any(|entry| entry["function"]["name"] == tool["function"]["name"])
                            {
                                "mode"
                            } else {
                                "files"
                            },
                            mode,
                        )
                    })
                    .collect::<Vec<_>>();
                if mode != "writer" {
                    tools.extend(
                        super::media::definitions(&pending.configuration)
                            .iter()
                            .map(|tool| super::catalog::describe(tool, "built-in", "media", mode)),
                    );
                }
                if pending.desktop_allowed {
                    tools.extend(
                        super::computer::definitions(mode, &pending.configuration)
                            .iter()
                            .map(|tool| {
                                super::catalog::describe(tool, "built-in", "desktop", mode)
                            }),
                    );
                }
                tools.extend(snapshot.tools.iter().map(|tool| {
                    super::catalog::describe(&tool.definition, "mcp", "extensions", mode)
                }));
                if mode != "writer" && self.rats.has_connected_services()? {
                    tools.push(super::catalog::describe(
                        &super::rats::catalog_tool_definition(),
                        "rats",
                        "extensions",
                        mode,
                    ));
                    let (_, definitions) = super::rats::tool_definitions(&self.rats)?;
                    tools.extend(definitions.iter().map(|tool| {
                        super::catalog::describe(
                            &super::rats_function_definition(tool),
                            "rats",
                            "extensions",
                            mode,
                        )
                    }));
                }
                return Ok((
                    "tools",
                    json!({"mode":mode,"tools":tools,"mcp":snapshot.public(),"mcp_diagnostics":effective.diagnostics,
                            "authorization_diagnostics":auth.diagnostics}),
                ));
            }
            "refreshMcp" => snapshot.public(),
            "readMcpResource" => {
                let server = string(payload, "server_id")?;
                snapshot
                    .read_resource(
                        server,
                        string(payload, "uri")?,
                        &auth.headers.get(server).cloned().unwrap_or_default(),
                        &pending.cancel,
                    )
                    .await?
            }
            "getMcpPrompt" => {
                let server = string(payload, "server_id")?;
                snapshot
                    .get_prompt(
                        server,
                        string(payload, "name")?,
                        payload["arguments"]
                            .as_object()
                            .cloned()
                            .map(Value::Object)
                            .unwrap_or_else(|| json!({})),
                        &auth.headers.get(server).cloned().unwrap_or_default(),
                        &pending.cancel,
                    )
                    .await?
            }
            _ => return Err("Unsupported extension operation.".into()),
        };
        Ok((
            "mcp.result",
            json!({"mcp":result,"mcp_diagnostics":effective.diagnostics,"authorization_diagnostics":auth.diagnostics}),
        ))
    }
}

#[cfg(test)]
mod targeted_mcp_tests {
    use super::*;

    #[test]
    fn direct_operations_match_exact_effective_source_without_modifying_trust() -> Result<()> {
        let servers = [
            mcp::ServerConfig::parse(
                "shared",
                "manual",
                &json!({"type":"http","url":"http://127.0.0.1:1/mcp","trust":true}),
            )?,
            mcp::ServerConfig::parse(
                "shared",
                "plugin-fixture",
                &json!({"type":"http","url":"http://127.0.0.1:2/mcp","trust":false}),
            )?,
        ];
        let selected = mcp_discovery_servers(
            "getMcpPrompt",
            &json!({"server_id":"plugin-fixture:shared","name":"review"}),
            &servers,
        )?;
        assert_eq!(selected.len(), 1);
        assert!(std::ptr::eq(&selected[0], &servers[1]));
        assert!(!selected[0].trusted);
        for rejected in ["shared", "manual:Shared", "manual:missing"] {
            assert!(
                mcp_discovery_servers(
                    "readMcpResource",
                    &json!({"server_id":rejected,"uri":"fixture://note"}),
                    &servers,
                )
                .is_err()
            );
        }
        for (action, item) in [("readMcpResource", "uri"), ("getMcpPrompt", "name")] {
            let mut missing = json!({"server_id":"manual:shared"});
            missing[item] = json!("");
            assert_eq!(
                mcp_discovery_servers(action, &missing, &servers)
                    .err()
                    .unwrap()
                    .to_string(),
                format!("{item} is required.")
            );
        }
        for action in ["listTools", "refreshMcp"] {
            assert_eq!(
                mcp_discovery_servers(action, &json!({"server_id":"manual:shared"}), &servers)?
                    .len(),
                2
            );
        }
        Ok(())
    }
}
