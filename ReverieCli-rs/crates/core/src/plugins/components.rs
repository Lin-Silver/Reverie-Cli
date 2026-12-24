//! Frozen plugin component plans. Execution and authorization belong to the ordinary host.
use super::{PluginLease, manifest::Component, package};
use crate::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod hooks;
mod markdown;
mod policy;
mod subagent_definition;
mod substitution;

pub use hooks::{HookAction, HookBatch, HookPlan, plan_hooks};
pub(super) use hooks::{hook_availability, hook_summary};
pub use markdown::{
    AgentPlan, CommandPlan, agent_definitions, augment_commands, command_definitions,
    resolve_agent, resolve_command,
};
pub use policy::{ToolPolicy, ToolSelector};
pub(crate) use subagent_definition::subagent_definition;

#[derive(Clone, Default)]
pub struct ComponentScope {
    pub mode: String,
    pub available_tools: BTreeSet<String>,
    /// Trusted host aliases only; an alias never adds a tool absent from available_tools.
    pub aliases: BTreeMap<String, String>,
    /// Actual installed host trigger points, not events requested by a plugin.
    pub hook_events: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
}
impl Diagnostic {
    pub(super) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn public(&self) -> Value {
        json!({"code":self.code,"message":self.message})
    }
}

#[derive(Clone, Debug)]
pub struct ComponentIdentity {
    pub plugin_id: String,
    pub plugin_name: String,
    pub package_sha256: String,
    pub version: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub content_sha256: String,
}
impl ComponentIdentity {
    pub fn public(&self) -> Value {
        json!({"plugin_id":self.plugin_id,"plugin_name":self.plugin_name,
            "package_sha256":self.package_sha256,"version":self.version,"kind":self.kind,
            "name":self.name,"path":self.path,"content_sha256":self.content_sha256})
    }
    pub(super) fn new(owner: &PluginLease, component: &Component, bytes: &[u8]) -> Self {
        Self {
            plugin_id: owner.id.clone(),
            plugin_name: owner.metadata().name.clone(),
            package_sha256: owner.sha256().into(),
            version: owner.metadata().version.clone(),
            kind: component.kind.clone(),
            name: component.name.clone(),
            path: component.path.clone(),
            content_sha256: package::digest(bytes),
        }
    }
}

#[derive(Clone)]
pub struct MarkdownDefinition {
    pub owner: Arc<PluginLease>,
    pub identity: ComponentIdentity,
    pub qualified_name: String,
    pub description: String,
    pub body: String,
    /// Internal frozen configuration. Do not send unknown fields or credentials to a model/UI.
    pub configuration: Value,
    pub diagnostics: Vec<Diagnostic>,
}
impl MarkdownDefinition {
    pub fn supported(&self) -> bool {
        !self.diagnostics.iter().any(|diagnostic| {
            diagnostic.code.starts_with("unsupported") || diagnostic.code == "not_user_invocable"
        })
    }
    pub fn public(&self) -> Value {
        json!({"identity":self.identity.public(),"qualified_name":self.qualified_name,
            "description":self.description,"supported":self.supported(),
            "diagnostics":self.diagnostics.iter().map(Diagnostic::public).collect::<Vec<_>>()})
    }
}

pub(super) fn leases(owners: &[Arc<PluginLease>]) -> Result<Vec<Arc<PluginLease>>> {
    let mut unique = BTreeMap::<String, Arc<PluginLease>>::new();
    for owner in owners {
        if !package::valid_digest(&owner.id) || !package::valid_digest(owner.sha256()) {
            return Err(
                "Plugin components require an installed fixed source/content lease.".into(),
            );
        }
        if let Some(previous) = unique.get(&owner.id) {
            if previous.sha256() != owner.sha256() {
                return Err(
                    "Two plugin versions from one source cannot share a component catalogue."
                        .into(),
                );
            }
        } else {
            unique.insert(owner.id.clone(), owner.clone());
        }
    }
    Ok(unique.into_values().collect())
}
pub(super) fn mode_allowed(configuration: &Value, mode: &str) -> Result<bool> {
    let mode = crate::modes::normalize(mode)?;
    fn list(value: Option<&Value>) -> Result<BTreeSet<String>> {
        let Some(value) = value.filter(|value| !value.is_null()) else {
            return Ok(BTreeSet::new());
        };
        value
            .as_array()
            .ok_or("Component mode filters must be arrays.")?
            .iter()
            .map(|value| {
                let mode = value
                    .as_str()
                    .ok_or("Component mode filters must contain strings.")?;
                Ok(crate::modes::normalize(mode)?.to_owned())
            })
            .collect()
    }
    let include = list(
        configuration
            .get("include_modes")
            .or_else(|| configuration.get("includeModes")),
    )?;
    let exclude = list(
        configuration
            .get("exclude_modes")
            .or_else(|| configuration.get("excludeModes")),
    )?;
    Ok((include.is_empty() || include.contains(mode)) && !exclude.contains(mode))
}
pub(super) fn encoded(text: &str) -> String {
    let mut result = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}
pub(super) fn qualified(owner: &PluginLease, component: &Component) -> String {
    format!(
        "{}@{}:{}",
        encoded(&owner.metadata().name),
        owner.id,
        encoded(&component.name)
    )
}
pub(super) fn check_scope(scope: &ComponentScope) -> Result<()> {
    crate::modes::normalize(&scope.mode)?;
    for (alias, native) in &scope.aliases {
        if alias.is_empty()
            || !scope.available_tools.contains(native)
            || (scope.available_tools.contains(alias) && alias != native)
        {
            return Err("Trusted component aliases must resolve within the live host tool ceiling without masking a native tool.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
