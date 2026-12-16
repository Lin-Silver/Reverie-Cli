use super::*;

pub(in crate::host) fn plugin_lsp(
    leases: &[Arc<PluginLease>],
) -> Result<Vec<crate::lsp::ServerConfig>> {
    let mut servers = Vec::new();
    for lease in leases {
        for component in &lease.metadata().components {
            if component.kind != "lsp" {
                continue;
            }
            let external_root = crate::config::canonical_project(&lease.root)?;
            let mut raw = substitute(&component.configuration, &external_root);
            if raw["command"].as_str().is_some_and(|command| {
                Path::new(command).is_relative() && command.contains(['/', '\\'])
            }) {
                raw["command"] = json!(crate::plugins::package::checked_path(
                    &lease.root,
                    raw["command"].as_str().unwrap(),
                )?);
            }
            let mut server = crate::lsp::ServerConfig::parse(
                &component.name,
                &format!("plugin/{}", lease.id),
                &raw,
            )?;
            server.source_version = lease.sha256().into();
            server.enabled = true;
            server.trusted = true;
            server.owner = Some(lease.clone());
            servers.push(server);
        }
    }
    Ok(servers)
}
