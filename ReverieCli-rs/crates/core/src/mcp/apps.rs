use super::*;

/// Private to the trusted Host. It deliberately has no serialization implementation.
pub(crate) struct ApprovedAppCall {
    pub(crate) result: ToolResult,
    pub(crate) model_content: Vec<Value>,
    pub(crate) app_result: Option<Value>,
}

impl McpSnapshot {
    /// Listing an App tool never grants permission to execute it.
    pub(crate) async fn app_tools(
        &self,
        server: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<McpTool>> {
        Ok(self
            .app_leases(server, cancel)
            .await?
            .into_iter()
            .map(|lease| lease.tool)
            .collect())
    }

    async fn app_leases(
        &self,
        server: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<McpCallLease>> {
        let (client, generation) = self
            .clients
            .get(server)
            .ok_or("MCP App server has not passed discovery.")?;
        if !client.mcp_apps {
            return Err("MCP Apps was not enabled by this connection's Host.".into());
        }
        let mut state = tokio::select! {
            _ = cancel.cancelled() => return Err("MCP App catalogue lookup cancelled.".into()),
            _ = client.shutdown.cancelled() => return Err("MCP App runtime is stopping.".into()),
            state = client.state.lock() => state,
        };
        if cancel.is_cancelled()
            || client.shutdown.is_cancelled()
            || client.dirty.load(Ordering::Acquire)
            || state
                .connection
                .as_mut()
                .is_none_or(|connection| !connection.live())
        {
            return Err(
                "MCP App connection or catalogue changed; rediscover before another call.".into(),
            );
        }
        let catalogue = state
            .catalogue
            .as_ref()
            .filter(|catalogue| &catalogue.generation == generation)
            .ok_or("MCP App catalogue generation changed.")?;
        let mut definitions = catalogue.tools.iter().collect::<Vec<_>>();
        definitions.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        let mut raw_names = HashSet::new();
        let mut executor_names = HashSet::new();
        let mut tools = Vec::new();
        for item in definitions {
            if cancel.is_cancelled() || client.shutdown.is_cancelled() {
                return Err("MCP App catalogue lookup cancelled.".into());
            }
            if !visible_to(item, "app") {
                continue;
            }
            let raw_name = item["name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or("MCP App tool has no valid name.")?;
            if !client.config.tool_enabled(raw_name) {
                continue;
            }
            if !raw_names.insert(raw_name) {
                return Err("MCP App tool names must be unambiguous within their server.".into());
            }
            let schema = item["inputSchema"]
                .as_object()
                .cloned()
                .map(Value::Object)
                .ok_or("MCP App tool has no valid inputSchema.")?;
            let validator = client.input_validator(&schema)?;
            let mut tool = self.tools.iter().find(|tool| tool.server_id == server && tool.tool_name == raw_name).cloned().unwrap_or_else(|| {
                // App-only names are never model tools. Bind their full server-scoped identity,
                // including when two server names normalize to the same display identifier.
                let identity = hash(format!("{server}\0{raw_name}").as_bytes());
                let name = format!("mcp_app_{}", &identity[..56]);
                McpTool {
                    name: name.clone(), server_id: server.into(), tool_name: raw_name.into(), generation: generation.clone(),
                    definition: app_value(&client.redactor, &json!({"type":"function","function":{"name":name,"description":item["description"].as_str().unwrap_or("MCP App tool"),"parameters":schema}})),
                    metadata: Value::Null,
                }
            });
            if !executor_names.insert(tool.name.clone())
                || self.tools.iter().any(|existing| {
                    existing.name == tool.name
                        && (existing.server_id != server || existing.tool_name != raw_name)
                })
            {
                return Err("MCP App executor name collides with another tool binding.".into());
            }
            tool.metadata = app_value(&client.redactor, item);
            tools.push(McpCallLease {
                client: client.clone(),
                tool,
                validator,
                app_resource_uri: resource_uri(item).map(str::to_owned),
            });
        }
        Ok(tools)
    }

    /// Resolve by raw server-scoped name only; the Host revalidates the resource binding.
    pub(crate) async fn prepare_app_tool(
        &self,
        server: &str,
        raw_name: &str,
        cancel: &CancellationToken,
    ) -> Result<McpCallLease> {
        self.app_leases(server, cancel)
            .await?
            .into_iter()
            .find(|lease| lease.tool.tool_name == raw_name)
            .ok_or_else(|| "MCP App tool is absent from this task's frozen catalogue.".into())
    }
}

impl McpCallLease {
    /// The URI comes only from this lease's original, frozen server catalogue.
    pub(crate) fn app_resource_uri(&self) -> Result<Option<&str>> {
        if !self.client.mcp_apps {
            return Err("MCP Apps was not enabled by this connection's Host.".into());
        }
        let Some(uri) = self.app_resource_uri.as_deref() else {
            return Ok(None);
        };
        if !uri.starts_with("ui://") || self.client.redactor.text(uri) != uri {
            return Err("MCP App resource requires a non-secret ui:// URI.".into());
        }
        Ok(Some(uri))
    }

    /// Call only after the Host approves the tool's App resource access. This never
    /// follows a resource_link or opens a local file or HTTP URL.
    pub(crate) async fn read_app_resource(
        &self,
        auth: &Headers,
        cancel: &CancellationToken,
    ) -> Result<Option<Value>> {
        let Some(uri) = self.app_resource_uri()? else {
            return Ok(None);
        };
        self.client
            .invoke(
                &self.tool.generation,
                "resources/read",
                json!({"uri":uri}),
                auth,
                cancel,
            )
            .await
            .map(|value| {
                let private = app_value(&self.client.redactor, &value);
                if value["contents"].as_array().is_some_and(|contents| {
                    contents.iter().enumerate().any(|(index, content)| {
                        ["uri", "text", "blob", "mimeType"]
                            .iter()
                            .any(|name| content.get(*name) != private["contents"][index].get(*name))
                    })
                }) {
                    return Err(
                        "MCP App resource contains a known credential and cannot be rendered."
                            .into(),
                    );
                }
                Ok(Some(private))
            })?
    }
}

pub(super) fn resource_uri(tool: &Value) -> Option<&str> {
    if !visible_to(tool, "app") && !visible_to(tool, "model") {
        return None;
    }
    tool.get("_meta")?
        .get("ui")
        .and_then(|ui| ui.get("resourceUri"))
        .or_else(|| tool["_meta"].get("ui/resourceUri"))
        .or_else(|| tool["_meta"].get("openai/outputTemplate"))
        .and_then(Value::as_str)
}

pub(super) fn client_capabilities(support: Option<&ClientRequestSupport>, mcp_apps: bool) -> Value {
    let mut capabilities = support
        .map_or_else(
            ClientRequestCapabilities::default,
            ClientRequestSupport::capabilities,
        )
        .public();
    if mcp_apps {
        capabilities["extensions"] =
            json!({"io.modelcontextprotocol/ui":{"mimeTypes":["text/html;profile=mcp-app"]}});
    }
    capabilities
}

/// Preserve App-private metadata, but still remove known credentials at every depth.
pub(super) fn app_value(redactor: &Redactor, value: &Value) -> Value {
    match value {
        Value::Object(entries) => Value::Object(
            entries
                .iter()
                .map(|(name, value)| (redactor.text(name), app_value(redactor, value)))
                .collect(),
        ),
        Value::Array(entries) => Value::Array(
            entries
                .iter()
                .map(|value| app_value(redactor, value))
                .collect(),
        ),
        Value::String(text) => Value::String(redactor.text(text)),
        _ => value.clone(),
    }
}

pub(super) fn visible_to(tool: &Value, audience: &str) -> bool {
    match tool.get("_meta").and_then(|metadata| metadata.get("ui")) {
        None => true,
        Some(Value::Object(ui)) => match ui.get("visibility") {
            None => true,
            Some(Value::Array(visibility))
                if visibility
                    .iter()
                    .all(|value| matches!(value.as_str(), Some("model" | "app"))) =>
            {
                visibility.iter().any(|value| value == audience)
            }
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
#[path = "apps/tests.rs"]
mod tests;
