//! Installed extension content, activation and component registration.
pub mod manifest;
pub mod package;
mod sources;
mod store;
pub use store::{PluginLease, PluginStore};
pub mod components;
pub mod runtime;
pub mod updates;

#[cfg(test)]
mod lsp_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod source_tests;

#[cfg(test)]
mod transition_health_tests;

#[cfg(test)]
mod rollback_descriptor_tests;

pub(crate) fn validate_components(
    root: &std::path::Path,
    metadata: &manifest::Metadata,
) -> crate::Result<()> {
    for component in &metadata.components {
        match component.kind.as_str() {
            "mcp" => {
                crate::mcp::ServerConfig::parse(
                    &component.name,
                    "extension",
                    &component.configuration,
                )?;
            }
            "skill" | "command" | "agent" | "runtime" => {
                package::checked_path(root, &component.path)?;
            }
            "lsp" => {
                crate::lsp::ServerConfig::parse(
                    &component.name,
                    "extension",
                    &component.configuration,
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}
