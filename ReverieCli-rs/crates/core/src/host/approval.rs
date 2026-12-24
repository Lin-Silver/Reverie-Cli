use super::{KernelHost, Run, RunControl, child_runtime, lock};
use crate::{
    Result, approval_review as review, modes, permissions,
    provider::{ProviderClient, ToolCall},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use uuid::Uuid;

pub(super) struct ToolPolicy {
    call: review::Call,
    key: String,
    generation: Option<String>,
    denial: Option<String>,
}

impl KernelHost {
    pub(super) fn tool_policy(
        &self,
        run: &Run,
        call: &ToolCall,
        args: &Value,
    ) -> Result<ToolPolicy> {
        if !args.is_object() {
            return Err("Tool arguments must be an object.".into());
        }
        if super::computer::read_only(&call.name).is_some() && !run.desktop_allowed {
            return Err("Only the main AiO role may access the desktop.".into());
        }
        child_runtime::authorize(run, call, args)?;
        if call.name == "browser" && args["action"] == "download_post" {
            let action: crate::browser::BrowserAction = serde_json::from_value(args.clone())?;
            if let crate::browser::BrowserAction::DownloadPost { origin, url, .. } = action
                && !crate::browser::valid_post_download_url(&origin, &url)
            {
                return Err(
                    "POST download requires an exact same-origin URL without a query or fragment."
                        .into(),
                );
            }
        }
        self.verify_plugin_call(run, call, args, &|| false)?;
        let thinking = super::thinking_tool::is_tool(&call.name);
        if thinking {
            super::thinking_tool::admit(run, args)?;
        }
        let snapshot = lock(&run.mcp)?.clone();
        let lease = run.mcp_tool(&call.name)?;
        let mcp_read_only = lease.as_ref().map(|lease| {
            lease.tool.metadata["annotations"]["readOnlyHint"] == true
                && lease.tool.metadata["annotations"]["destructiveHint"] != true
        });
        let mcp_read = matches!(
            call.name.as_str(),
            "mcp-catalog" | "mcp-resources-read" | "mcp-prompts-get"
        );
        let mode_tool = modes::is_read_only(&call.name, args);
        let mode = run.config["mode"].as_str().unwrap_or("reverie");
        if mode == "writer"
            && mode_tool.is_none()
            && mcp_read_only != Some(true)
            && !mcp_read
            && !thinking
            && !super::context::is_tool(&call.name)
            && crate::memory::canonical_tool(&call.name).is_none()
            && !["userInput", "skill_lookup", "skill_search", "skills_help"]
                .contains(&call.name.as_str())
        {
            return Err("Writer uses serial_novel for source persistence; general file editors and shell tools belong to Reverie mode.".into());
        }
        if mode_tool.is_some()
            && !modes::definitions(mode)
                .iter()
                .any(|tool| tool["function"]["name"] == modes::canonical_tool(&call.name))
        {
            return Err("This tool is not available in the active conversation mode.".into());
        }
        let read_only = (call.name == "subagent")
            .then(|| {
                matches!(
                    args["action"].as_str(),
                    Some("list" | "status" | "wait" | "context" | "cancel" | "start" | "delegate")
                )
            })
            .or(mode_tool)
            .or_else(|| {
                crate::memory::canonical_tool(&call.name).map(crate::memory::tool_is_read_only)
            })
            .or_else(|| thinking.then_some(true))
            .or_else(|| super::context::is_tool(&call.name).then_some(true))
            .or_else(|| super::computer::read_only(&call.name))
            .or(mcp_read_only)
            .or(mcp_read.then_some(true))
            .or_else(|| (call.name == "browser").then(|| args["action"] == "list"))
            .unwrap_or_else(|| {
                call.name == "userInput" || reverie_platform::is_read_only(&call.name, args)
            });
        let level = run.config["security"]["permission_level"]
            .as_str()
            .unwrap_or("full_control");
        if !["read_only", "workspace_write", "developer", "full_control"].contains(&level) {
            return Err("Invalid configured permission level.".into());
        }
        if super::computer::read_only(&call.name).is_some()
            && call.name != "computer_status"
            && !super::computer::full_control(&run.config)
        {
            return Err("Desktop access requires the full_control permission level.".into());
        }
        let mut described = review::describe_call(
            &call.id,
            &call.name,
            args,
            read_only,
            lease
                .as_ref()
                .is_some_and(|lease| lease.tool.metadata["annotations"]["destructiveHint"] == true),
            lease.is_some(),
        );
        if reverie_platform::command::is_command(&call.name)
            || (call.name == "file_ops" && args["operation"] == "delete")
        {
            described.prior = review::Risk::High;
        }
        let key = match lease.as_ref() {
            Some(lease) => format!(
                "{}:{}:{}",
                call.name,
                lease.configuration().fingerprint()?,
                permissions::fingerprint(&lease.tool.metadata)?
            ),
            None if reverie_platform::command::is_command(&call.name) => {
                permissions::command_key(args)?
            }
            None if call.name == "browser" && args["action"] == "upload" => {
                if args["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with('/'))
                {
                    format!(
                        "browser:upload-directory:{}:{}",
                        args["origin"], args["path"]
                    )
                } else {
                    format!("browser:upload:{}:{}", args["origin"], args["path"])
                }
            }
            None if matches!(call.name.as_str(), "mcp-resources-read" | "mcp-prompts-get") => {
                let server = args["server_id"]
                    .as_str()
                    .ok_or("MCP server_id is required.")?;
                let target = snapshot
                    .as_ref()
                    .and_then(|s| s.server_configuration(server))
                    .ok_or("MCP server was not discovered for this task.")?;
                format!("{}:{server}:{}", call.name, target.fingerprint()?)
            }
            None => call.name.clone(),
        };
        Ok(ToolPolicy {
            call: described,
            generation: lease.as_ref().map(|l| l.tool.generation.clone()),
            key,
            denial: (level == "read_only" && !read_only)
                .then(|| "Configured permission level does not allow this write tool.".into()),
        })
    }

    pub(super) async fn review_tools(
        &self,
        run: &Run,
        control: &RunControl,
        calls: &BTreeMap<usize, ToolCall>,
        client: &ProviderClient,
    ) -> Result<Option<review::ReviewOutcome>> {
        if permissions::mode(&run.config["security"]) != "auto" {
            return Ok(None);
        }
        let configuration = review::ReviewConfig {
            review_read_only: true,
            ..review::ReviewConfig::from_security(&run.config["security"])
        };
        let descriptions = calls
            .values()
            .filter_map(|call| {
                serde_json::from_str(&call.arguments)
                    .ok()
                    .and_then(|args| self.tool_policy(run, call, &args).ok())
                    .map(|policy| policy.call)
            })
            .collect::<Vec<_>>();
        let mut combined: Option<review::ReviewOutcome> = None;
        for batch in descriptions.chunks(review::MAX_BATCH_CALLS) {
            let next = self
                .review_batch(run, control, client, batch, &configuration)
                .await?;
            if let Some(first) = &mut combined {
                first.verdicts.extend(next.verdicts);
                first.batch_risk = first.batch_risk.max(next.batch_risk);
                first.elapsed_ms = first.elapsed_ms.saturating_add(next.elapsed_ms);
                first.ok &= next.ok;
                first.cancelled |= next.cancelled;
                if !next.error.is_empty() && !first.error.contains(&next.error) {
                    if !first.error.is_empty() {
                        first.error.push(' ');
                    }
                    first.error.push_str(&next.error);
                }
            } else {
                combined = Some(next);
            }
            if control.cancel.is_cancelled() {
                break;
            }
        }
        Ok(combined)
    }

    async fn review_batch(
        &self,
        run: &Run,
        control: &RunControl,
        client: &ProviderClient,
        batch: &[review::Call],
        configuration: &review::ReviewConfig,
    ) -> Result<review::ReviewOutcome> {
        let request = review::prepare(
            batch,
            &run.execution_root.to_string_lossy(),
            run.config["security"]["permission_level"]
                .as_str()
                .unwrap_or("full_control"),
            configuration,
        );
        let selection = review::select_model(&run.config, &run.model, configuration, None);
        let started = Instant::now();
        let cancel = control.cancel.child_token();
        let mut outcome = match selection.request_model(configuration) {
            Some(model) => {
                let settings = configuration.request_configuration(&run.config);
                let query =
                    client.chat(&model, &settings, &request.messages, &[], &cancel, &|_| {});
                tokio::select! {
                    _ = control.cancel.cancelled() => review::complete(&request, review::ReviewResult::Cancelled, review::ResponsePolicy::StrictIds),
                    result = tokio::time::timeout(Duration::from_secs(configuration.timeout), query) => match result {
                        Ok(Ok(turn)) if turn.tool_calls.is_empty() => review::complete(&request, review::ReviewResult::Text(&turn.content), review::ResponsePolicy::StrictIds),
                        Ok(Ok(_)) => review::complete(&request, review::ReviewResult::Failed("Reviewer attempted to use execution tools."), review::ResponsePolicy::StrictIds),
                        Ok(Err(_)) => review::complete(&request, review::ReviewResult::Failed("Reviewer request failed; using the configured static fallback."), review::ResponsePolicy::StrictIds),
                        Err(_) => review::complete(&request, review::ReviewResult::Failed("Reviewer request timed out; using the configured static fallback."), review::ResponsePolicy::StrictIds),
                    }
                }
            }
            None => review::complete(
                &request,
                review::ReviewResult::Failed(
                    "No available reviewer model; using the configured static fallback.",
                ),
                review::ResponsePolicy::StrictIds,
            ),
        };
        cancel.cancel();
        outcome.model_display_name = selection.display_name;
        outcome.elapsed_ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
        if !selection.note.is_empty() {
            outcome.error = [outcome.error.as_str(), selection.note.as_str()]
                .into_iter()
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        Ok(outcome)
    }

    pub(super) fn approval(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
        outcome: Option<&review::ReviewOutcome>,
    ) -> Result<Option<Approval>> {
        let policy = self.tool_policy(run, call, args)?;
        if control.cancel.is_cancelled() {
            return Err("Run cancelled before tool execution.".into());
        }
        if let Some(reason) = policy.denial {
            return Err(reason.into());
        }
        let upload = call.name == "browser" && args["action"] == "upload";
        if upload {
            self.validate_browser_upload(run, args)?;
        }
        let mode = permissions::mode(&run.config["security"]);
        let mut risk = policy.call.prior;
        let mut source = review::VerdictSource::Policy;
        let mut concerns = Vec::new();
        let post_download = call.name == "browser" && args["action"] == "download_post";
        let post_reason = || {
            format!(
                "Submit the reviewed form once to {} and save the response to {}?",
                args["url"], args["path"]
            )
        };
        let upload_reason = || {
            if args["path"]
                .as_str()
                .is_some_and(|path| path.ends_with('/'))
            {
                return format!(
                    "Allow {} to receive ALL files recursively in workspace directory {}?",
                    args["origin"], args["path"]
                );
            }
            format!(
                "Allow {} to receive the workspace file {}?",
                args["origin"], args["path"]
            )
        };
        let reason = match mode {
            "full_access" | "normal" | "strict" if post_download => post_reason(),
            "full_access" => return Ok(None),
            "normal" | "strict" if upload => upload_reason(),
            "normal" if !reverie_platform::command::is_command(&call.name) => return Ok(None),
            "normal" => "Normal mode requires approval for terminal commands.".to_owned(),
            "strict" => "Strict mode requires explicit approval.".to_owned(),
            "auto" => {
                let verdict = outcome.and_then(|o| o.verdicts.get(&call.id));
                if let Some(v) = verdict {
                    risk = v.risk;
                    source = v.source;
                    concerns = v.concerns.clone();
                }
                let reviewed = source == review::VerdictSource::Reviewer;
                let config = review::ReviewConfig::from_security(&run.config["security"]);
                if reviewed
                    && !verdict.is_some_and(|v| v.denied)
                    && !risk.requires_approval(config.approve_risk_at)
                {
                    if post_download {
                        post_reason()
                    } else if upload {
                        upload_reason()
                    } else {
                        return Ok(None);
                    }
                } else {
                    let reason = verdict
                        .map(|v| v.reason.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "No valid review was returned for this call.".into());
                    match permissions::fallback(&run.config["security"]) {
                        "deny" => {
                            return Err(format!("Auto review denied this call: {reason}").into());
                        }
                        "wait" if post_download => format!("{} Review: {reason}", post_reason()),
                        "wait" => reason,
                        _ => return Err("Invalid Auto review fallback.".into()),
                    }
                }
            }
            _ => return Err("Invalid configured permission mode.".into()),
        };
        if !post_download && run.has_grant(&policy.key)? {
            return Ok(None);
        }
        let id = Uuid::new_v4().simple().to_string();
        let scopes: &[&str] = if post_download {
            &["once"]
        } else {
            &["once", "session", "project", "global"]
        };
        let event = json!({"type":"approval.request","approval_id":id,"tool_call_id":call.id,
            "tool":call.name,"arguments":args,"command":args["command"],"cwd":run.command_cwd(args),"execution_root":run.execution_root,
            "read_only":policy.call.read_only,"permission_mode":mode,"scopes":scopes,
            "paths":[args["path"]],"risk":risk,"message":reason,"concerns":concerns,"review_source":source,
            "hard_denial":false,"background":mode=="auto"});
        Ok(Some(Approval {
            id,
            key: policy.key,
            generation: policy.generation,
            event,
            receiver: None,
        }))
    }

    /// A standalone plugin can run local code even during registration. Keep all
    /// existing denials and require an additional explicit, non-reusable decision
    /// for each phase. Never request an external model to review this SDK operation.
    pub(super) fn plugin_approval(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        arguments: &Value,
        owner: &crate::plugins::PluginLease,
        phase: &str,
    ) -> Result<Approval> {
        let existing = self.approval(run, control, call, arguments, None)?;
        let policy = self.tool_policy(run, call, arguments)?;
        let message = match phase {
            "register" => "Run this enabled plugin once to inspect its RC tool registration?",
            "invoke" => "Run this plugin command once with the reviewed arguments?",
            _ => return Err("Unsupported runtime approval phase.".into()),
        };
        let id = Uuid::new_v4().simple().to_string();
        let event = json!({
            "type":"approval.request","approval_id":id,"tool_call_id":call.id,
            "tool":call.name,"arguments":crate::models::without_secrets(arguments),
            "plugin_id":owner.id,"plugin_sha256":owner.sha256(),"phase":phase,
            "execution_root":run.execution_root,"read_only":false,"scopes":["once"],
            "permission_mode":permissions::mode(&run.config["security"]),
            "message":format!("{message} Plugin: {} ({}). Tool: {}.",owner.id,owner.sha256(),call.name),
            "risk":review::Risk::High,"review_source":review::VerdictSource::Policy,
            "concerns":existing.map(|approval|approval.event["concerns"].clone()).unwrap_or_else(||json!([])),
            "hard_denial":false,"background":false
        });
        Ok(Approval {
            id,
            key: policy.key,
            generation: policy.generation,
            event,
            receiver: None,
        })
    }

    pub(super) fn validate_pending(
        &self,
        run: &Run,
        call: &ToolCall,
        args: &Value,
        approval: &Approval,
    ) -> Result<()> {
        let policy = self.tool_policy(run, call, args)?;
        if let Some(reason) = policy.denial {
            return Err(reason.into());
        }
        if policy.key != approval.key || policy.generation != approval.generation {
            return Err("The tool changed while waiting for approval.".into());
        }
        Ok(())
    }
}

impl Run {
    fn with_grants<T>(&self, f: impl FnOnce(&permissions::Grants) -> Result<T>) -> Result<T> {
        let mut grants = lock(&self.grants)?;
        if grants.is_none() {
            *grants = Some(permissions::Grants::open(
                &self.app,
                &self.root,
                &self.execution_root,
                &self.session,
                self.assistant,
            )?);
        }
        f(grants.as_ref().unwrap())
    }
    pub(super) fn has_grant(&self, key: &str) -> Result<bool> {
        self.with_grants(|g| g.contains(key))
    }
}

pub(super) struct Approval {
    pub(super) id: String,
    pub(super) key: String,
    generation: Option<String>,
    event: Value,
    receiver: Option<oneshot::Receiver<Value>>,
}

impl Approval {
    pub(super) fn once_only(&self) -> bool {
        self.event["scopes"]
            .as_array()
            .is_some_and(|scopes| scopes.len() == 1 && scopes[0] == "once")
    }

    pub(super) fn presented(&self) -> bool {
        self.receiver.is_some()
    }
    pub(super) fn present(&mut self, control: &RunControl, emit: &impl Fn(Value)) -> Result<()> {
        if self.receiver.is_none() {
            let (sender, receiver) = oneshot::channel();
            lock(&control.approvals)?.insert(
                self.id.clone(),
                super::Waiter {
                    sender,
                    options: None,
                    once_only: self.once_only(),
                },
            );
            self.receiver = Some(receiver);
            emit(self.event.clone());
        }
        Ok(())
    }

    pub(super) async fn answer(
        &mut self,
        run: &Run,
        control: &RunControl,
        wait: bool,
        emit: &impl Fn(Value),
    ) -> Result<Option<Value>> {
        // A synchronous consumer may inspect or answer directly in the event
        // callback. Publish only once the wait is durable. Background polling
        // still presents immediately and leaves the parent running.
        if wait {
            lock(&run.store)?.set_running_state(&run.session, &run.id, "waiting_user")?;
        }
        self.present(control, emit)?;
        let receiver = self
            .receiver
            .as_mut()
            .ok_or("Approval has not been presented.")?;
        if !wait {
            return match receiver.try_recv() {
                Ok(answer) => Ok(Some(answer)),
                Err(oneshot::error::TryRecvError::Empty) => Ok(None),
                Err(oneshot::error::TryRecvError::Closed) => {
                    Err("Approval is no longer active.".into())
                }
            };
        }
        let result = tokio::select! {
            _=control.cancel.cancelled()=>Err("Run cancelled while waiting for approval."),
            answer=receiver=>answer.map_err(|_|"Approval is no longer active."),
        };
        lock(&control.approvals)?.remove(&self.id);
        lock(&run.store)?.set_running_state(&run.session, &run.id, "running")?;
        Ok(Some(result?))
    }

    pub(super) fn apply(&self, run: &Run, control: &RunControl, answer: &Value) -> Result<()> {
        let _commit = lock(&control.commit_gate)?;
        if control.cancel.is_cancelled() {
            return Err("Run cancelled before the approval was applied.".into());
        }
        match answer["decision"].as_str() {
            Some("once") => Ok(()),
            Some(scope @ ("session" | "project" | "global")) if !self.once_only() => {
                run.with_grants(|g| g.remember(scope, &self.key))
            }
            Some("message") => Err(format!(
                "The user declined this {} call and replied: {}",
                self.event["tool"],
                answer["message"].as_str().unwrap_or_default()
            )
            .into()),
            _ => Err("User denied the tool request.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn once_only_approval_rejects_saved_grants_without_consuming_prompt() {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let host = KernelHost::new(
            crate::Kernel::with_app_root(project.path().into(), app.path().into()).unwrap(),
        );
        let control = Arc::new(RunControl {
            cancel: Default::default(),
            commit_gate: Default::default(),
            output: Default::default(),
            pause_phase: std::sync::Mutex::new(super::super::PausePhase::Running),
            pause_changed: Default::default(),
            session_id: "test-session".into(),
            project_root: project.path().into(),
            assistant: false,
            approvals: Default::default(),
            approval_ready: Default::default(),
            questions: Default::default(),
            shutdown_question: Default::default(),
            pause_for_resume: Default::default(),
        });
        lock(&host.active)
            .unwrap()
            .insert("test-run".into(), control.clone());
        for accepted in ["once", "deny"] {
            let mut approval = Approval {
                id: format!("pending-{accepted}"),
                key: "fixture:single-use".into(),
                generation: None,
                event: json!({"scopes":["once"]}),
                receiver: None,
            };
            approval.present(&control, &|_| ()).unwrap();
            for refused in ["session", "project", "global"] {
                let payload = json!({"approvalId":approval.id,"decision":refused});
                assert!(host.resolve(&payload, false).is_err(), "accepted {refused}");
            }
            let payload = json!({"approvalId":approval.id,"decision":accepted});
            assert!(host.resolve(&payload, false).is_ok());
            assert_eq!(
                approval.receiver.as_mut().unwrap().try_recv().unwrap()["decision"],
                accepted
            );
            assert!(host.resolve(&payload, false).is_err());
        }
    }
}
