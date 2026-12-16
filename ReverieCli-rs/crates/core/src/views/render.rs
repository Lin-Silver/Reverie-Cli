//! Approved render_view body. Host policy, identity, durable history and event delivery remain external.
use super::{MAX_VIEW_ENTRY_BYTES, RegisterView, ViewIdentity, ViewStore};
use crate::Result;
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use std::{io::Read, path::Path};

#[path = "render/warnings.rs"]
mod warnings;
pub use warnings::{AuthoringFacts, desktop_authoring_warnings};

pub const ALIASES: &[&str] = &["show_view", "interactive_view"];
pub const VIEW_READY_EVENT: &str = "view_ready";

pub struct RenderedView {
    pub tool_result: ToolResult,
    /// Trusted out-of-band event payload, never embedded in model-facing ToolResult.data.
    pub view_ready: Value,
    pub authoring: AuthoringFacts,
}

pub fn definition() -> Value {
    serde_json::from_str(include_str!("render/definition.json"))
        .expect("Frozen render_view definition is valid JSON")
}

pub fn render_approved(
    store: &ViewStore,
    identity: &ViewIdentity,
    execution_root: &Path,
    args: &Value,
) -> Result<RenderedView> {
    if !args.is_object() {
        return Err("render_view arguments must be an object.".into());
    }
    let required = |name: &str| -> Result<&str> {
        args[name]
            .as_str()
            .ok_or_else(|| format!("render_view requires string '{name}'.").into())
    };
    let artifact = required("artifact_path")?;
    if artifact.trim().is_empty() {
        return Err("render_view requires a nonempty artifact_path.".into());
    }
    let replaces = match args.get("replaces_view_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.trim()).filter(|id| !id.is_empty()),
        _ => return Err("replaces_view_id must be a string.".into()),
    };
    let callable_tools = match args.get("callable_tools") {
        Some(Value::String(name)) => vec![name.clone()],
        Some(Value::Array(names)) => names
            .iter()
            .map(|name| {
                name.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "callable_tools must contain string names.".into())
            })
            .collect::<Result<Vec<_>>>()?,
        _ => Vec::new(),
    };
    let manifest = store.register(RegisterView {
        artifact_path: Path::new(artifact),
        execution_root,
        identity,
        title: required("title")?,
        summary: required("summary")?,
        replaces_view_id: replaces,
        callable_tools: &callable_tools,
    })?;
    let resolved = store.resolve_entry(
        identity.session_id(),
        &manifest.view_id,
        Some(manifest.revision),
    )?;
    let mut html = String::new();
    std::fs::File::open(&resolved.entry_path)?
        .take(MAX_VIEW_ENTRY_BYTES as u64 + 1)
        .read_to_string(&mut html)?;
    if html.len() > MAX_VIEW_ENTRY_BYTES {
        return Err("Stored view grew beyond its authoring inspection limit.".into());
    }
    let authoring = warnings::inspect(&html);
    let warnings = warnings::storage_warnings(&authoring);
    let mut reference = manifest.model_reference();
    reference["session_id"] = json!(identity.session_id());
    reference["turn_id"] = json!(identity.turn_id());
    let mut view_ready = reference.clone();
    view_ready["committed_at"] = json!(chrono::Utc::now().to_rfc3339());
    let mut data = json!({"view":reference});
    let mut output = format!(
        "Interactive view ready: \"{}\" (view_id={}, revision={}). It is shown to the user in the Reverie view panel. Summary: {}",
        manifest.title, manifest.view_id, manifest.revision, manifest.summary
    );
    if !warnings.is_empty() {
        output.push_str("\nAuthoring warnings: ");
        output.push_str(&warnings.join(" "));
        data["authoring_warnings"] = json!(warnings);
    }
    Ok(RenderedView {
        tool_result: ToolResult::ok(output, data),
        view_ready,
        authoring,
    })
}

#[cfg(test)]
#[path = "render/tests.rs"]
mod tests;
