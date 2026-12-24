//! Native RC 1.0 adapter. Only the existing approved host executor may invoke processes.
use super::PluginLease;
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};
use tokio_util::sync::CancellationToken;

#[path = "runtime/data.rs"]
mod data;
#[path = "runtime/process.rs"]
mod process;
#[path = "runtime/profile.rs"]
mod profile;
#[path = "runtime/protocol.rs"]
mod protocol;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeCallResult {
    pub success: bool,
    pub output: String,
    pub error: String,
    pub data: Value,
}

pub struct RuntimeMcpDefinition {
    pub owner: Arc<PluginLease>,
    pub name: String,
    pub configuration: Value,
}
impl RuntimeMcpDefinition {
    pub fn public_metadata(&self) -> Value {
        let mut secrets = protocol::Secrets::default();
        secrets.capture(&self.configuration);
        secrets.value(&protocol::server_public(
            &self.owner,
            &self.name,
            &self.configuration,
        ))
    }
}

/// A fixed approved version. The host must invalidate its cache after trust or enable changes.
pub struct PluginRuntime {
    owner: Arc<PluginLease>,
    snapshot: super::package::Snapshot,
    launch: process::Launch,
    handshake: protocol::Handshake,
    secrets: protocol::Secrets,
    operation: tokio::sync::Mutex<()>,
}
impl PluginRuntime {
    /// Runs only the RC handshake, after approval by the existing host executor.
    pub async fn probe_approved(
        lease: Arc<PluginLease>,
        component_name: &str,
        cancel: &CancellationToken,
    ) -> Result<Arc<Self>> {
        let component = lease
            .metadata()
            .components
            .iter()
            .find(|component| component.kind == "runtime" && component.name == component_name)
            .ok_or("Runtime component is not declared by the approved package.")?
            .clone();
        let checked_owner = lease.clone();
        let checked_cancel = cancel.clone();
        let snapshot = tokio::task::spawn_blocking(move || {
            super::package::inspect(&checked_owner.root, &|| checked_cancel.is_cancelled())
        })
        .await??;
        if snapshot.sha256 != lease.sha256() {
            return Err(
                "Installed extension content changed; runtime handshake was refused.".into(),
            );
        }
        let launch = process::Launch::prepare(&lease, &component, cancel).await?;
        let output = process::run(
            &launch,
            &["-RC".into()],
            launch.timeout_ms.min(30_000),
            cancel,
        )
        .await?;
        if !output.success {
            return Err("Runtime handshake process failed.".into());
        }
        launch.data.verify()?;
        let handshake = protocol::handshake(&lease, &component, &output.stdout, &launch.data)?;
        let mut secrets = protocol::Secrets::default();
        secrets.capture(&component.configuration);
        for server in &handshake.servers {
            secrets.capture(&server.configuration);
        }
        for name in std::iter::once(handshake.plugin_id.as_str())
            .chain(
                handshake
                    .commands
                    .iter()
                    .map(|command| command.name.as_str()),
            )
            .chain(handshake.servers.iter().map(|server| server.name.as_str()))
        {
            if secrets.text(name) != name {
                return Err("Runtime component identifiers may not contain private environment or credential values.".into());
            }
        }
        Ok(Arc::new(Self {
            owner: lease,
            snapshot,
            launch,
            handshake,
            secrets,
            operation: tokio::sync::Mutex::new(()),
        }))
    }
    pub fn owner(&self) -> &Arc<PluginLease> {
        &self.owner
    }

    /// Compares cached execution registrations; a matching digest is not authorization.
    pub fn registration_profile_sha256(&self) -> Result<String> {
        profile::sha256(&self.handshake.registration)
    }

    fn visible(&self, mode: &str) -> bool {
        self.handshake.modes.allows(mode) && self.handshake.component_modes.allows(mode)
    }

    pub fn public_metadata(&self) -> Value {
        self.secrets.value(&json!({"plugin_id":self.owner.id,"plugin_name":self.owner.metadata().name,"plugin_sha256":self.owner.sha256(),"protocol_version":"1.0","protocol_status":"supported","display_name":self.handshake.display_name,"version":self.handshake.version,"runtime_family":self.handshake.family,"description":self.handshake.description,"system_prompt":self.handshake.system_prompt,"tool_call_hint":self.handshake.tool_call_hint,"include_modes":self.handshake.modes.include,"exclude_modes":self.handshake.modes.exclude,"command_count":self.handshake.commands.len(),"skill_count":self.handshake.skills.len(),"mcp_count":self.handshake.servers.len()}))
    }

    /// Identify a possible owner from installed metadata only. Never start processes
    /// to enumerate candidates or dispatch by an unqualified command name.
    pub(crate) fn names_tool(owner: &PluginLease, tool: &str) -> bool {
        let prefix = format!("rc_{}_", protocol::identifier(&owner.metadata().name));
        tool.strip_prefix(&prefix)
            .is_some_and(|suffix| !suffix.is_empty())
    }

    /// The public bridge only accepts exposed tool names, unlike the private RC
    /// executor which may also be used for an explicitly approved hidden command.
    pub(crate) fn exposed_tool(&self, tool: &str, arguments: &Value, mode: &str) -> Result<&str> {
        let mode = crate::modes::normalize(mode)?;
        let prefix = format!("rc_{}_", self.handshake.plugin_id);
        let command = self
            .handshake
            .commands
            .iter()
            .find(|command| {
                command.expose
                    && self.visible(mode)
                    && command.modes.allows(mode)
                    && tool.strip_prefix(&prefix) == Some(command.name.as_str())
            })
            .ok_or("Not an exposed runtime plugin tool in the active mode.")?;
        if !arguments.is_object() || !command.validator.is_valid(arguments) {
            return Err("Runtime command arguments do not match its approved schema.".into());
        }
        Ok(&command.name)
    }

    /// Cached metadata only. Listing never executes a runtime process.
    pub fn tool_definitions(
        &self,
        mode: &str,
        used_names: &mut BTreeSet<String>,
    ) -> Result<Vec<Value>> {
        let mode = crate::modes::normalize(mode)?;
        if !self.visible(mode) {
            return Ok(Vec::new());
        }
        let mut definitions = Vec::new();
        for command in self
            .handshake
            .commands
            .iter()
            .filter(|command| command.expose && command.modes.allows(mode))
        {
            let modes = protocol::Modes::combined(&[
                &self.handshake.component_modes,
                &self.handshake.modes,
                &command.modes,
            ]);
            let base = format!("rc_{}_{}", self.handshake.plugin_id, command.name);
            let mut name = base.clone();
            let mut suffix = 2;
            while !used_names.insert(name.clone()) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            definitions.push(self.secrets.value(&json!({"name":name,"plugin_id":self.owner.id,"plugin_name":self.owner.metadata().name,"plugin_sha256":self.owner.sha256(),"plugin_display_name":self.handshake.display_name,"runtime_family":self.handshake.family,"command_name":command.name,"description":format!("{} [plugin={}, runtime={}, protocol=RC]",command.description,self.handshake.plugin_id,self.handshake.display_name),"parameters":command.parameters,"qualified_name":format!("{}.{}",self.handshake.plugin_id,command.name),"include_modes":modes.include,"exclude_modes":modes.exclude,"guidance":command.guidance,"example":command.example,"source":"runtime-plugin"})));
        }
        Ok(definitions)
    }

    /// Virtual Skills retain the runtime's fixed owner; normal Skill restrictions still apply.
    pub fn skill_definitions(&self, mode: &str) -> Result<Vec<Value>> {
        let mode = crate::modes::normalize(mode)?;
        if !self.visible(mode) {
            return Ok(Vec::new());
        }
        Ok(self
            .handshake
            .skills
            .iter()
            .filter(|skill| skill.modes.allows(mode))
            .map(|skill| {
                let mut definition = skill.definition.clone();
                let modes = protocol::Modes::combined(&[
                    &self.handshake.component_modes,
                    &self.handshake.modes,
                    &skill.modes,
                ]);
                definition["include_modes"] = json!(modes.include);
                definition["exclude_modes"] = json!(modes.exclude);
                definition["plugin_id"] = json!(self.owner.id);
                definition["plugin_name"] = json!(self.owner.metadata().name);
                definition["plugin_sha256"] = json!(self.owner.sha256());
                definition["plugin_display_name"] = json!(self.handshake.display_name);
                definition["install_dir"] = json!(self.owner.root);
                definition["source"] = json!("runtime-plugin");
                self.secrets.value(&definition)
            })
            .collect())
    }

    /// Internal MCP configurations, never an authorization or automatic MCP start.
    pub fn mcp_definitions(&self, mode: &str) -> Result<Vec<RuntimeMcpDefinition>> {
        let mode = crate::modes::normalize(mode)?;
        if !self.visible(mode) {
            return Ok(Vec::new());
        }
        Ok(self
            .handshake
            .servers
            .iter()
            .filter(|server| server.modes.allows(mode))
            .map(|server| {
                let mut configuration = server.configuration.clone();
                let modes = protocol::Modes::combined(&[
                    &self.handshake.component_modes,
                    &self.handshake.modes,
                    &server.modes,
                ]);
                if !modes.include.is_empty() {
                    configuration["includeModes"] = json!(modes.include);
                }
                if !modes.exclude.is_empty() {
                    configuration["excludeModes"] = json!(modes.exclude);
                }
                configuration["description"] = json!(server.description);
                RuntimeMcpDefinition {
                    owner: self.owner.clone(),
                    name: server.name.clone(),
                    configuration,
                }
            })
            .collect())
    }

    async fn verify_files(&self, cancel: &CancellationToken) -> Result<()> {
        for file in &self.snapshot.files {
            let path = super::package::checked_path(&self.owner.root, &file.path).map_err(
                |_| "Installed extension content changed; runtime execution was refused.",
            )?;
            if process::file_digest(&path, Some(file.bytes), cancel).await? != file.sha256 {
                return Err(
                    "Installed extension content changed; runtime execution was refused.".into(),
                );
            }
        }
        self.launch.verify_program(cancel).await
    }

    /// Called only from the existing host tool executor after its ordinary approval.
    pub async fn call_approved(
        &self,
        command_name: &str,
        arguments: &Value,
        mode: &str,
        cancel: &CancellationToken,
    ) -> Result<RuntimeCallResult> {
        let mode = crate::modes::normalize(mode)?;
        let name = protocol::identifier(command_name);
        let command = self
            .handshake
            .commands
            .iter()
            .find(|command| command.name == name)
            .ok_or("Runtime command is not declared by this approved version.")?;
        if !self.visible(mode) || !command.modes.allows(mode) {
            return Err("Runtime command is unavailable in this mode.".into());
        }
        if !arguments.is_object() || !command.validator.is_valid(arguments) {
            return Err("Runtime command arguments do not match its approved schema.".into());
        }
        let arguments = serde_json::to_string(arguments)?;
        if arguments.len() > 65_536 {
            return Err("Runtime command arguments exceed the bounded JSON limit.".into());
        }
        let _operation = tokio::select! { biased; _=cancel.cancelled()=>return Err("Runtime operation cancelled before execution.".into()), guard=self.operation.lock()=>guard };
        self.verify_files(cancel).await?;
        let output = process::run(
            &self.launch,
            &["-RC-CALL".into(), command.name.clone(), arguments],
            self.launch.timeout_ms,
            cancel,
        )
        .await?;
        protocol::call_result(&output, &self.secrets)
    }
}

#[cfg(test)]
#[path = "runtime/tests.rs"]
mod tests;
