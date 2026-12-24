use super::{
    EventSink, KernelHost, PendingRun, Result, Run, RunControl, lock, views::ViewInvocation,
};
use crate::{
    provider::ToolCall,
    views::{BeginCall, ViewStore},
};
use reverie_platform::ToolResult;
use reverie_protocol::Reply;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct PendingViewCall {
    pending: PendingRun,
    invocation: ViewInvocation,
}

pub struct PendingViewState {
    operation: super::views::ViewState,
    cancel: CancellationToken,
}

pub struct PendingSessionViews {
    kernel: Arc<Mutex<crate::Kernel>>,
    project: std::path::PathBuf,
    assistant: bool,
    action: String,
    payload: Value,
    cancel: CancellationToken,
}

fn canonical_tool(name: &str) -> &str {
    if crate::views::render::ALIASES.contains(&name) {
        "render_view"
    } else if let Some(name) = crate::memory::canonical_tool(name) {
        name
    } else if reverie_platform::command::is_command(name) {
        "command_exec"
    } else {
        crate::modes::canonical_tool(name)
    }
}

fn validate_input(schema: &Value, arguments: &Value) -> Result<()> {
    if !crate::tool_schema::local_references(schema) {
        return Err("Tool schema must not reference external documents.".into());
    }
    let validator = jsonschema::options()
        .offline()
        .build(schema)
        .map_err(|_| "Tool input schema is not available for offline validation.")?;
    if !arguments.is_object() || !validator.is_valid(arguments) {
        return Err("View tool arguments do not match the current tool schema.".into());
    }
    Ok(())
}

fn fixed_view_execution_root(recorded: &std::path::Path) -> Result<std::path::PathBuf> {
    crate::config::verify_recorded_project(recorded)?.ok_or_else(|| {
        "The view's fixed execution root changed; review it before another operation.".into()
    })
}

#[cfg(test)]
mod fixed_view_root_tests {
    use super::*;

    #[test]
    fn accepts_os_spelling_without_resolving_away_recorded_path_changes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("fixture");
        std::fs::create_dir(&root)?;
        let verbatim = root.canonicalize()?;
        let ordinary = crate::config::canonical_project(&root)?;
        assert_eq!(fixed_view_execution_root(&ordinary)?, ordinary);
        assert_eq!(fixed_view_execution_root(&verbatim)?, ordinary);
        let rewritten = ordinary.join("..").join("fixture");
        assert!(fixed_view_execution_root(&rewritten).is_err());
        Ok(())
    }
}

impl KernelHost {
    pub(super) async fn refresh_view_context(
        &self,
        run: &Run,
        control: &RunControl,
        mut messages: Vec<Value>,
    ) -> Result<Vec<Value>> {
        if run.assistant {
            return Ok(messages);
        }
        let (root, data, session, store, cancel) = (
            run.root.clone(),
            run.data.clone(),
            run.session.clone(),
            run.store.clone(),
            control.cancel.clone(),
        );
        let context = tokio::task::spawn_blocking(move || -> Result<Option<Value>> {
            let snapshot = loop {
                if cancel.is_cancelled() {
                    return Err("Run cancelled while refreshing view context.".into());
                }
                match store.try_lock() {
                    Ok(store) => break store.context_snapshot(&session)?,
                    Err(std::sync::TryLockError::WouldBlock) => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => return Err("Session state lock was poisoned.".into()),
                }
            };
            let raw = snapshot
                .records
                .iter()
                .map(|record| serde_json::from_str(&record.payload))
                .collect::<serde_json::Result<Vec<Value>>>()?;
            let references = crate::views::visible_view_references(&raw);
            if references.is_empty() {
                return Ok(None);
            }
            if cancel.is_cancelled() {
                return Err("Run cancelled while refreshing view context.".into());
            }
            ViewStore::new(root, data)?
                .with_cancellation(cancel)
                .model_context_message(&session, &references)
        })
        .await??;
        if let Some(context) = context {
            messages.push(context);
        }
        Ok(messages)
    }

    pub fn begin_session_views(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<PendingSessionViews> {
        if !matches!(
            action,
            "forkSession" | "rewindSession" | "deleteSession" | "deleteSessions"
        ) {
            return Err("Unsupported session view lifecycle action.".into());
        }
        let mut kernel = lock(&self.kernel)?;
        kernel.preflight_transcript_mutation(action, payload)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload.get("projectRoot").filter(|value| !value.is_null()) {
            kernel.configure_project(root.as_str().ok_or("projectRoot must be a string.")?)?;
        }
        Ok(PendingSessionViews {
            kernel: self.kernel.clone(),
            project: kernel.project_root.clone(),
            assistant: kernel.assistant_mode,
            action: action.into(),
            payload: payload.clone(),
            cancel: self.context_cancel.child_token(),
        })
    }

    pub async fn complete_session_views(&self, id: Value, pending: PendingSessionViews) -> Reply {
        let result = tokio::task::spawn_blocking(move || -> Result<(&'static str, Value)> {
            let mut kernel = loop {
                if pending.cancel.is_cancelled() {
                    return Err("Session operation cancelled before acquiring kernel state.".into());
                }
                match pending.kernel.try_lock() {
                    Ok(kernel) => break kernel,
                    Err(std::sync::TryLockError::WouldBlock) => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => return Err("Kernel state lock was poisoned.".into()),
                }
            };
            if kernel.project_root != pending.project || kernel.assistant_mode != pending.assistant
            {
                return Err(
                    "Session operation owner changed before execution; no transcript was changed."
                        .into(),
                );
            }
            if matches!(pending.action.as_str(), "deleteSession" | "deleteSessions") {
                kernel.handle_delete_sessions(&pending.action, &pending.payload, &pending.cancel)
            } else {
                kernel.handle_transcript_with_cancel(
                    &pending.action,
                    &pending.payload,
                    &pending.cancel,
                )
            }
        })
        .await;
        match result {
            Ok(Ok((kind, value))) => Reply::new(
                Some(id),
                kind,
                value.as_object().cloned().unwrap_or_default(),
            ),
            Ok(Err(error)) => Reply::error(id, error),
            Err(error) => Reply::error(id, error),
        }
    }

    pub fn begin_view_state(&self, action: &str, payload: &Value) -> Result<PendingViewState> {
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if kernel.assistant_mode {
            return Err("View state requires an ordinary project session.".into());
        }
        if let Some(root) = payload.get("projectRoot").filter(|value| !value.is_null()) {
            kernel.configure_project(root.as_str().ok_or("projectRoot must be a string.")?)?;
        }
        Ok(PendingViewState {
            operation: kernel.prepare_view_state(action, payload)?,
            cancel: self.context_cancel.child_token(),
        })
    }

    pub async fn complete_view_state(&self, id: Value, pending: PendingViewState) -> Reply {
        match tokio::task::spawn_blocking(move || pending.operation.execute(pending.cancel)).await {
            Ok(Ok((kind, value))) => Reply::new(
                Some(id),
                kind,
                value.as_object().cloned().unwrap_or_default(),
            ),
            Ok(Err(error)) => Reply::error(id, error),
            Err(error) => Reply::error(id, error),
        }
    }

    pub fn begin_view_call(&self, payload: &Value) -> Result<PendingViewCall> {
        let mut active = lock(&self.active)?;
        let (invocation, project, execution_root) = {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_assistant(payload)?;
            if kernel.assistant_mode {
                return Err("View callbacks require an ordinary project session.".into());
            }
            if let Some(root) = payload.get("projectRoot").filter(|value| !value.is_null()) {
                kernel.configure_project(root.as_str().ok_or("projectRoot must be a string.")?)?;
            }
            let invocation = kernel.prepare_view_call(payload)?;
            let project = kernel.project_root.clone();
            let execution_root = match invocation.plan.manifest.run_id.as_deref() {
                Some(id) => match kernel.session_store()?.recorded_execution_root(id)? {
                    Some(root) => root,
                    None if invocation.plan.manifest.project_id.is_none() => project.clone(),
                    None => {
                        return Err(
                            "The view's original execution root is no longer verifiable.".into(),
                        );
                    }
                },
                None => project.clone(),
            };
            let execution_root = fixed_view_execution_root(&execution_root)?;
            (invocation, project, execution_root)
        };
        if active.values().any(|control| {
            !control.assistant
                && control.project_root == project
                && control.session_id == invocation.session_id
        }) {
            return Err("A run is already active for this conversation.".into());
        }
        let id = Uuid::new_v4().simple().to_string();
        let request = json!({"projectRoot":project,"sessionId":invocation.session_id,
            "executionRoot":execution_root,"noIndex":true,"source":"component",
            "viewId":invocation.view_id,"callId":invocation.call_id,"toolName":invocation.plan.tool_name});
        let run = self.prepare_kind(&request, id, None, true, None)?;
        let control = Arc::new(RunControl {
            cancel: CancellationToken::new(),
            commit_gate: Default::default(),
            output: Default::default(),
            pause_phase: Mutex::new(super::PausePhase::Running),
            pause_changed: Default::default(),
            session_id: run.session.clone(),
            project_root: run.root.clone(),
            assistant: false,
            approval_ready: Default::default(),
            approvals: Mutex::new(Default::default()),
            questions: Mutex::new(Default::default()),
            shutdown_question: Default::default(),
            pause_for_resume: Default::default(),
        });
        active.insert(run.id.clone(), control.clone());
        Ok(PendingViewCall {
            pending: PendingRun { run, control },
            invocation,
        })
    }

    async fn component_tool(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        arguments: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        let before_execution: Result<()> = async {
            run.pause_at_tool_boundary(control, emit).await?;
            let proxy = run.config["api_proxy"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let client = {
                let mut clients = lock(&self.clients)?;
                if !clients.contains_key(&proxy) {
                    clients.insert(
                        proxy.clone(),
                        Arc::new(crate::provider::ProviderClient::new(Some(&proxy))?),
                    );
                }
                clients[&proxy].clone()
            };
            let review = self
                .review_tools(run, control, &BTreeMap::from([(0, call.clone())]), &client)
                .await?;
            if let Some(approval) = self.approval(run, control, call, arguments, review.as_ref())? {
                self.approve_tool(run, control, call, arguments, approval, emit)
                    .await?;
            }
            run.pause_at_tool_boundary(control, emit).await
        }
        .await;
        if let Err(error) = before_execution {
            let mut result = ToolResult::fail(error);
            result.data["delivery"] = json!("not_started");
            return Ok(result);
        }
        self.tool(run, control, call, arguments, emit).await
    }

    pub async fn complete_view_call(
        &self,
        id: Value,
        pending: PendingViewCall,
        sink: EventSink,
    ) -> Reply {
        let PendingViewCall {
            pending: PendingRun { mut run, control },
            invocation,
        } = pending;
        let owner = (run.root.clone(), run.session.clone(), run.id.clone());
        let emit = |mut event: Value| {
            event["project_root"] = json!(owner.0);
            event["session_id"] = json!(owner.1);
            event["run_id"] = json!(owner.2);
            sink(event);
        };
        if let Ok(mut language) = run.language_sink.lock() {
            *language = Some(sink.clone());
        }
        emit(
            json!({"type":"run.started","source":"component","view_id":invocation.view_id,"call_id":invocation.call_id}),
        );
        let call = ToolCall {
            id: Uuid::new_v4().simple().to_string(),
            name: invocation.plan.tool_name.clone(),
            arguments: invocation.arguments.to_string(),
        };
        let mut ticket = None;
        let execution: Result<Value> = async {
            if control.cancel.is_cancelled() { return Err("View call cancelled before execution.".into()); }
            let definition = if let Some(binding) = &invocation.plan.app_binding {
                self.prepare_app_callback(&run,&control,binding,&call.name,sink.clone()).await?
            } else { super::tool_catalog_for(run.config["mode"].as_str().unwrap_or("reverie"))
                .into_iter().find(|definition| definition["function"]["name"] == canonical_tool(&call.name))
                .ok_or("Tool is not currently available to this view in the active mode.")? };
            validate_input(&definition["function"]["parameters"], &invocation.arguments)?;
            self.tool_policy(&run, &call, &invocation.arguments)?;
            {
                let mut kernel = lock(&self.kernel)?;
                if kernel.project_root != run.root || kernel.assistant_mode {
                    return Err("View project selection changed before execution.".into());
                }
                let requested_tool = if let Some(binding) = &invocation.plan.app_binding {
                    binding["tool_bindings"].as_object().and_then(|tools|tools.iter().find(|(_,name)|name.as_str()==Some(&invocation.plan.tool_name))).map(|(name,_)|name.as_str()).ok_or("MCP App tool is no longer bound to this view.")?
                } else { &invocation.plan.tool_name };
                let current = kernel.prepare_view_call(&json!({"sessionId":run.session,"viewId":invocation.view_id,
                    "callId":invocation.call_id,"revision":invocation.plan.manifest.revision,
                    "toolName":requested_tool,"arguments":invocation.arguments}))?;
                if current.plan.manifest.to_value() != invocation.plan.manifest.to_value() {
                    return Err("View revision changed before execution.".into());
                }
            }
            let identity = invocation.store.identity(&run.session, &run.id, &run.id, &call.id)?;
            let (root, data) = (run.root.clone(), run.data.clone());
            let (view, revision, call_id, tool, arguments) = (invocation.view_id.clone(),
                invocation.plan.manifest.revision, invocation.call_id.clone(),
                invocation.plan.tool_name.clone(), invocation.arguments.clone());
            let cancel = control.cancel.clone();
            let begun = tokio::task::spawn_blocking(move || -> Result<BeginCall> {
                ViewStore::new(root, data)?.with_cancellation(cancel)
                    .begin_call(&identity, &view, revision, &call_id, &tool, &arguments)
            }).await??;
            match begun {
                BeginCall::Duplicate(mut result) => {result["duplicate"] = json!(true); return Ok(result);},
                BeginCall::Execute(started) => ticket = Some(started),
            }
            let result = match self.component_tool(&run, &control, &call, &invocation.arguments, &emit).await {
                Ok(result) => result,
                Err(error) if call.name == "userInput" && control.cancel.is_cancelled() => {
                    ToolResult::not_started(error)
                },
                Err(error) => {let mut result=ToolResult::fail(error); result.data["delivery"]=json!("unknown"); result},
            };
            let status = if result.data["delivery"] == "unknown" {"unknown"}
                else if control.cancel.is_cancelled() {"cancelled"} else if result.success {"success"} else {"error"};
            Ok(json!({"status":status,"output":result.output,"error":result.error,"data":result.data,
                "result":result,"source":"component","duplicate":false}))
        }.await;
        if let Some(component) = run.local_browser.take() {
            component.close().await;
        }
        let mut result = execution.unwrap_or_else(|error| {
            json!({"status":if control.cancel.is_cancelled(){"cancelled"}else{"error"},
            "error":error.to_string(),"delivery":"not_started","duplicate":false})
        });
        result["viewId"] = json!(invocation.view_id);
        result["callId"] = json!(invocation.call_id);
        result["session_id"] = json!(run.session);
        result["run_id"] = json!(run.id);
        let settled = if let Some(ticket) = ticket.filter(|_| result["status"] != "unknown") {
            let (root, data, result) = (run.root.clone(), run.data.clone(), result.clone());
            let cancel = CancellationToken::new();
            let settlement_cancel = cancel.clone();
            let mut settlement = tokio::task::spawn_blocking(move || {
                ViewStore::new(root, data)?
                    .with_cancellation(settlement_cancel)
                    .finish_call(&ticket, &result)
            });
            match tokio::select! {
                outcome = &mut settlement => outcome,
                _ = tokio::time::sleep(Duration::from_secs(5)) => {cancel.cancel(); settlement.await},
            } {
                Ok(result) => result,
                Err(error) => Err(error.into()),
            }
        } else {
            Ok(())
        };
        if let Err(error) = &settled {
            result["status"] = json!("unknown");
            result["delivery"] = json!("unknown");
            result["error"] = json!(format!(
                "Tool result was produced, but its durable view receipt could not be committed: {error}"
            ));
        }
        let state = if result["status"] == "success" {
            "completed"
        } else if result["status"] == "cancelled" {
            "cancelled"
        } else {
            "failed"
        };
        let saved = lock(&run.store)
            .and_then(|mut store| store.finish_run(&run.session, &run.id, state, &result));
        let removed = lock(&self.active).map(|mut active| {
            active.remove(&run.id);
        });
        if let Err(error) = settled.and(saved).and(removed) {
            return Reply::error(id, error);
        }
        if let Err(error) = run.publish_view(&call.id, &emit) {
            return Reply::error(id, error);
        }
        emit(json!({"type":"run.finished","state":state,"source":"component"}));
        Reply::new(
            Some(id),
            "view.tool_result",
            result.as_object().cloned().unwrap_or_default(),
        )
    }

    pub(super) async fn render_view(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
    ) -> Result<ToolResult> {
        if run.assistant {
            return Err("View rendering requires a project-owned session.".into());
        }
        validate_input(
            &crate::views::render::definition()["function"]["parameters"],
            args,
        )?;
        let root = run.root.clone();
        let data = run.data.clone();
        let execution_root = run.execution_root.clone();
        let session = run.session.clone();
        let run_id = run.id.clone();
        let call_id = call.id.clone();
        let args = args.clone();
        let cancel = control.cancel.clone();
        let rendered = tokio::task::spawn_blocking(move || {
            if cancel.is_cancelled() {
                return Err("View rendering cancelled before registration.".into());
            }
            let store = ViewStore::new(root, data)?.with_cancellation(cancel);
            let identity = store.identity(&session, &run_id, &run_id, &call_id)?;
            crate::views::render::render_approved(&store, &identity, &execution_root, &args)
        })
        .await??;
        lock(&run.view_events)?.insert(call.id.clone(), rendered.view_ready);
        Ok(rendered.tool_result)
    }
}

impl Run {
    pub(super) fn publish_view(&self, call: &str, emit: &impl Fn(Value)) -> Result<()> {
        if let Some(mut event) = lock(&self.view_events)?.remove(call) {
            event["event"] = json!(crate::views::render::VIEW_READY_EVENT);
            emit(json!({"type":"ui.event","event":event}));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "view_execution/tests.rs"]
mod tests;
