use super::*;

#[cfg(test)]
#[path = "health/tests.rs"]
mod tests;

impl McpRuntime {
    /// Probe an already approved candidate through the normal client implementation.
    /// These temporary clients never replace the active registry or execute tools.
    pub async fn probe_approved(
        &self,
        servers: &[ServerConfig],
        project: &Path,
        notify: Notify,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        let project = crate::config::canonical_project(project)?;
        if cancel.is_cancelled() || self.shutdown.is_cancelled() {
            return Err("MCP candidate health check cancelled.".into());
        }
        let mut identities = HashSet::new();
        for server in servers {
            if !server.enabled || !server.trusted || server.credential_ref.is_some() {
                return Err("MCP candidate needs its approved enabled configuration and credentials before health validation.".into());
            }
            if !identities.insert(server.id()) {
                return Err("MCP health candidates have duplicate server identities.".into());
            }
        }
        let mut results = Vec::new();
        for server in servers {
            if cancel.is_cancelled() || self.shutdown.is_cancelled() {
                return Err("MCP candidate health check cancelled.".into());
            }
            let redactor = Redactor::for_server(server);
            let event_redactor = redactor.clone();
            let sink = notify.clone();
            let id = server.id();
            let notification: Notify = Arc::new(move |mut event| {
                event["server_id"] = json!(id);
                sink(event_redactor.value(&event));
            });
            let client = McpClient::new(
                server.clone(),
                project.clone(),
                notification,
                redactor,
                self.shutdown.child_token(),
                None,
            );
            let checked: Result<Value> = async {
                let catalogue = client.discover(&Headers::new(), cancel).await?;
                if !catalogue.errors.is_empty() {
                    return Err("MCP candidate did not complete all advertised component discovery.".into());
                }
                let mut names = HashSet::new();
                for tool in &catalogue.tools {
                    let name = tool["name"].as_str().filter(|name| !name.is_empty())
                        .ok_or("MCP candidate advertises an invalid tool identity.")?;
                    if !names.insert(name) || !tool["inputSchema"].is_object() {
                        return Err("MCP candidate advertises duplicate tools or an invalid schema.".into());
                    }
                    client.input_validator(&tool["inputSchema"])?;
                }
                Ok(json!({"server_id":server.id(),"status":"ready","protocol_version":catalogue.protocol,
                    "tools":catalogue.tools.len(),"resources":catalogue.resources.len(),
                    "resource_templates":catalogue.templates.len(),"prompts":catalogue.prompts.len()}))
            }.await;
            client.close().await;
            results.push(checked?);
        }
        Ok(json!({"servers":results}))
    }
}
