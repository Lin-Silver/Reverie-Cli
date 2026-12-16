use super::{EventSink, KernelHost, Result, Run, RunControl, lock};
use crate::{
    mcp, mcp_apps,
    provider::ToolCall,
    views::{ViewRegistration, ViewStore},
};
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use std::sync::Arc;

impl Run {
    pub(super) fn mcp_tool(&self, name: &str) -> Result<Option<mcp::McpCallLease>> {
        if let Some(lease) = lock(&self.mcp_app_tools)?.get(name) {
            return Ok(Some(lease.clone()));
        }
        Ok(lock(&self.mcp)?
            .as_ref()
            .and_then(|snapshot| snapshot.prepare_tool(name).ok()))
    }
}

impl KernelHost {
    pub(super) async fn discover_mcp(
        &self,
        run: &Run,
        control: &RunControl,
        sink: EventSink,
    ) -> Result<(Arc<mcp::McpSnapshot>, Vec<Value>)> {
        let auth = self
            .mcp_authorization(&run.mcp_servers, &control.cancel)
            .await?;
        self.mcp
            .retain_configurations(&run.execution_root, &run.mcp_servers)?;
        let client_requests = self.mcp_callbacks.support();
        let snapshot = self
            .mcp
            .discover_with_options(
                &auth.servers,
                &run.execution_root,
                &auth.headers,
                Self::mcp_notify(&run.root, sink),
                mcp::DiscoveryOptions {
                    timeout_ms: run.mcp_discovery_timeout_ms,
                    client_requests: Some(&client_requests),
                    mcp_apps: !run.assistant,
                },
                &control.cancel,
            )
            .await?;
        Ok((Arc::new(snapshot), auth.diagnostics))
    }

    async fn app_resource(
        &self,
        run: &Run,
        control: &RunControl,
        lease: &mcp::McpCallLease,
    ) -> Result<Option<mcp_apps::ValidatedUiResource>> {
        let Some(uri) = lease.app_resource_uri()? else {
            return Ok(None);
        };
        let snapshot = lock(&run.mcp)?
            .clone()
            .ok_or("MCP App catalogue is unavailable.")?;
        let tools = snapshot
            .app_tools(&lease.tool.server_id, &control.cancel)
            .await?;
        if tools
            .iter()
            .any(|tool| tool.generation != lease.tool.generation)
        {
            return Err("MCP App tool generation changed.".into());
        }
        let bindings = tools
            .iter()
            .map(|tool| (tool.tool_name.clone(), tool.name.clone()))
            .collect::<Vec<_>>();
        let data = lease
            .read_app_resource(&Default::default(), &control.cancel)
            .await?
            .ok_or("MCP App resource is unavailable.")?;
        let mut resource = mcp_apps::validate_ui_resource(
            &data,
            uri,
            &json!({"server_name":lease.tool.server_id,"server_id":lease.tool.server_id,"generation":lease.tool.generation}),
        )?;
        resource.bind_tools(&bindings)?;
        Ok(Some(resource))
    }

    pub(super) async fn prepare_app_callback(
        &self,
        run: &Run,
        control: &RunControl,
        binding: &Value,
        executor: &str,
        sink: EventSink,
    ) -> Result<Value> {
        let server = binding["server_id"]
            .as_str()
            .ok_or("MCP App has no server identity.")?;
        let raw = binding["tool_bindings"]
            .as_object()
            .and_then(|tools| {
                tools
                    .iter()
                    .find(|(_, name)| name.as_str() == Some(executor))
            })
            .map(|(raw, _)| raw)
            .ok_or("MCP App tool is not bound to this view.")?;
        let (snapshot, _) = self.discover_mcp(run, control, sink).await?;
        let lease = snapshot
            .prepare_app_tool(server, raw, &control.cancel)
            .await?;
        if lease.tool.name != executor || lease.tool.generation != binding["generation"] {
            return Err("MCP App transport generation changed; reopen its current result.".into());
        }
        let mut resource_lease = None;
        for tool in snapshot.app_tools(server, &control.cancel).await? {
            let candidate = snapshot
                .prepare_app_tool(server, &tool.tool_name, &control.cancel)
                .await?;
            if candidate.app_resource_uri()? == binding["resource_uri"].as_str() {
                resource_lease = Some(candidate);
                break;
            }
        }
        let resource_lease = resource_lease
            .ok_or("MCP App launch resource is no longer bound to its current catalogue.")?;
        *lock(&run.mcp)? = Some(snapshot);
        let resource = self
            .app_resource(run, control, &resource_lease)
            .await?
            .ok_or("MCP App resource binding is unavailable.")?;
        if resource.source() != binding {
            return Err(
                "MCP App resource or callable tools changed; reopen its current result.".into(),
            );
        }
        let definition = lease.tool.definition.clone();
        lock(&run.mcp_app_tools)?.insert(executor.into(), lease);
        Ok(definition)
    }

    pub(super) async fn execute_mcp(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
        lease: &mcp::McpCallLease,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        let (mut tool, model_content, app_result) =
            self.call_mcp(run, control, call, args, lease, emit).await?;
        if !model_content.is_empty() {
            lock(&run.mcp_content)?.insert(call.id.clone(), model_content);
        }
        if !run.assistant
            && let Some(private) = app_result
        {
            let registration: Result<Option<Value>> = async {
                let Some(resource) = self.app_resource(run, control, lease).await? else {
                    return Ok(None);
                };
                let (root, data, session, run_id, call_id, arguments, cancel) = (
                    run.root.clone(),
                    run.data.clone(),
                    run.session.clone(),
                    run.id.clone(),
                    call.id.clone(),
                    args.clone(),
                    control.cancel.clone(),
                );
                tokio::task::spawn_blocking(move || -> Result<Option<Value>> {
                    let store = ViewStore::new(root, data)?.with_cancellation(cancel);
                    let identity = store.identity(&session, &run_id, &run_id, &call_id)?;
                    let names = resource.source()["tool_bindings"]
                        .as_object()
                        .ok_or("MCP App tool bindings are missing.")?
                        .values()
                        .map(|name| {
                            name.as_str()
                                .map(str::to_owned)
                                .ok_or("MCP App binding is invalid.")
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    let manifest = store.register_mcp_app(
                        &resource,
                        ViewRegistration {
                            identity: &identity,
                            title: "Interactive tool result",
                            summary: "Interactive result returned by the approved tool.",
                            callable_tools: &names,
                        },
                        &arguments,
                        &private,
                    )?;
                    let mut reference = manifest.model_reference();
                    reference["session_id"] = json!(session);
                    reference["turn_id"] = json!(run_id);
                    Ok(Some(reference))
                })
                .await?
            }
            .await;
            match registration {
                Ok(Some(reference)) => {
                    lock(&run.view_events)?.insert(call.id.clone(), reference.clone());
                    tool.data["view"] = reference;
                }
                Ok(None) => {}
                Err(error) => {
                    tool.data["app_launch"] =
                        json!({"status":"unavailable","error":error.to_string()})
                }
            }
        }
        Ok(tool)
    }
}
