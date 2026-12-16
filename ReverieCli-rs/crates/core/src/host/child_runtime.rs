use super::{KernelHost, PausePhase, PendingRun, Result, Run, RunControl, lock};
use crate::{models, provider::ToolCall, subagents};
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) struct ManagerEntry {
    pub owner: subagents::SubagentOwner,
    pub manager: Weak<subagents::SubagentManager>,
}

struct HostRuntime(KernelHost, Arc<super::plugin_agents::CapturedAgents>);

pub(super) fn child_snapshot(configuration: &Value, reference: &Value) -> Result<Value> {
    let mut snapshot = models::capture(configuration);
    snapshot["model_ref"] = reference.clone();
    snapshot["provider_settings"] = json!({});
    Ok(models::capture(&models::resolve(configuration, &snapshot)?))
}

impl subagents::ChildRuntime for HostRuntime {
    fn execute(
        &self,
        request: subagents::ChildRequest,
        cancel: CancellationToken,
        sink: subagents::EventSink,
    ) -> subagents::ChildFuture {
        let host = self.0.clone();
        let agent = self.1.get(&request.spec.id);
        Box::pin(async move {
            let pending = {
                let mut active = lock(&host.active)?;
                if active.contains_key(&request.task_id) {
                    return Err("The native child task is already active.".into());
                }
                let run = host.prepare_native_child(&request, agent, &cancel)?;
                let control = Arc::new(RunControl {
                    cancel,
                    commit_gate: Default::default(),
                    output: Default::default(),
                    pause_phase: Mutex::new(PausePhase::Running),
                    pause_changed: Default::default(),
                    session_id: run.session.clone(),
                    project_root: run.root.clone(),
                    assistant: run.assistant,
                    approval_ready: Default::default(),
                    approvals: Mutex::new(Default::default()),
                    questions: Mutex::new(Default::default()),
                    shutdown_question: Default::default(),
                    pause_for_resume: Default::default(),
                });
                active.insert(run.id.clone(), control.clone());
                PendingRun { run, control }
            };
            let model = pending.run.model.clone();
            let result = host.run_prompt(pending, sink).await?;
            if result["result"]["success"] != true {
                return Err(result["result"]["error"]
                    .as_str()
                    .unwrap_or("Native Subagent failed.")
                    .to_owned()
                    .into());
            }
            Ok(subagents::ChildResult {
                summary: result["result"]["output_text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                model: json!({"model":model["model"],"display_name":model["model_display_name"],"provider":model["provider"]}),
            })
        })
    }
}

pub(super) fn authorize(run: &Run, call: &ToolCall, args: &Value) -> Result<()> {
    let Some(policy) = run.child.as_ref() else {
        return Ok(());
    };
    if !matches!(
        call.name.as_str(),
        "file_ops" | "str_replace_editor" | "create_file"
    ) {
        return Err("This tool is not allowed in the trusted Subagent file scope; nested delegation, desktop, shell and external effects are disabled.".into());
    }
    let read = reverie_platform::is_read_only(&call.name, args);
    if !read && policy.read_only {
        return Err("The trusted Subagent is read-only and cannot modify files.".into());
    }
    let path = reverie_platform::workspace_path(
        &policy.execution_root,
        args["path"]
            .as_str()
            .ok_or("Subagent file path must be text.")?,
    )?;
    let scopes = if read {
        &policy.read_scope
    } else {
        &policy.write_scope
    };
    let allowed = scopes
        .iter()
        .map(|scope| {
            let scope =
                reverie_platform::workspace_path(&policy.execution_root, &scope.to_string_lossy())?;
            #[cfg(windows)]
            let within = std::path::PathBuf::from(path.to_string_lossy().to_lowercase())
                .starts_with(std::path::PathBuf::from(
                    scope.to_string_lossy().to_lowercase(),
                ));
            #[cfg(not(windows))]
            let within = path.starts_with(scope);
            Ok(within)
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .any(|within| within);
    if !allowed {
        return Err("The requested file path is outside the trusted Subagent scope.".into());
    }
    Ok(())
}

impl KernelHost {
    pub(super) fn prepare_native_child(
        &self,
        request: &subagents::ChildRequest,
        agent: Option<Arc<super::plugin_agents::CapturedAgent>>,
        cancel: &CancellationToken,
    ) -> Result<Run> {
        if cancel.is_cancelled() {
            return Err("Subagent cancelled before native preparation.".into());
        }
        if let Some(agent) = &agent {
            agent.verify_child(request, &|| cancel.is_cancelled())?;
        } else if request.definition_source["kind"] == "plugin" {
            return Err("A plugin child requires its captured native AgentPlan lease.".into());
        }
        let mut snapshot = child_snapshot(&request.configuration, &request.spec.model_ref)?;
        snapshot["rules"] = json!("");
        snapshot["pinned_skills"] = json!([]);
        snapshot["pinned_skill_bindings"] = json!({});
        let payload = json!({"projectRoot":request.owner.project_root,
            "assistantId":request.owner.assistant_id,"executionRoot":request.policy.execution_root,
            "runId":request.task_id,"prompt":request.prompt,"configuration":snapshot,"noIndex":true});
        let mut run = self.prepare_kind(
            &payload,
            request.task_id.clone(),
            None,
            false,
            Some(request),
        )?;
        if let Some(agent) = agent {
            run.rules = format!("{}\n\n{}", agent.plan.system_prompt, run.rules);
            run.plugin_agent = Some(agent);
        }
        Ok(run)
    }

    async fn subagent_manager<'a>(
        &self,
        run: &'a Run,
    ) -> Result<&'a Arc<subagents::SubagentManager>> {
        run.subagents
            .get_or_try_init(|| async {
                if run.child.is_some() {
                    return Err("Nested subagent delegation is disabled.".into());
                }
                let owner = subagents::SubagentOwner::new(
                    &run.root,
                    &run.data,
                    run.assistant.then_some("aio"),
                    &run.session,
                    &run.id,
                )?;
                let sink = lock(&run.language_sink)?
                    .clone()
                    .ok_or("The parent event sink is not active.")?;
                let project = run.root.clone();
                let session = run.session.clone();
                let parent = run.id.clone();
                let events: subagents::EventSink = Arc::new(move |event| {
                    sink(json!({"type":"ui.event","event":event,
                "project_root":project,"session_id":session,"run_id":parent}))
                });
                let definitions = run
                    .plugin_agents
                    .get_or_try_init(|| async {
                        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Arc::new(
                            super::plugin_agents::CapturedAgents::capture(
                                &run.app,
                                &run.root,
                                &run.data,
                                run.assistant,
                                &run.config,
                                &run.plugins,
                            )?,
                        ))
                    })
                    .await?;
                let mut roster = subagents::Roster::from_config(&run.config)?;
                roster.add_definitions(definitions.as_ref(), &owner)?;
                let manager = Arc::new(subagents::SubagentManager::new(
                    owner.clone(),
                    roster,
                    Arc::new(HostRuntime(self.clone(), definitions.clone())),
                    self.execution_slots.clone(),
                    events,
                )?);
                let mut managers = lock(&self.child_managers)?;
                managers.retain(|_, entry| entry.manager.strong_count() > 0);
                managers.insert(
                    run.id.clone(),
                    ManagerEntry {
                        owner,
                        manager: Arc::downgrade(&manager),
                    },
                );
                Ok(manager)
            })
            .await
    }

    pub(super) async fn subagent_tool(
        &self,
        run: &Run,
        control: &RunControl,
        args: &Value,
    ) -> Result<ToolResult> {
        if !subagents::mode_available(run.config["mode"].as_str().unwrap_or("reverie"))
            || run.child.is_some()
        {
            return Err("Subagents are unavailable in this trusted task role or mode.".into());
        }
        if run.plugin_command.is_some()
            && matches!(args["action"].as_str(), Some("start" | "delegate"))
        {
            return Err("A plugin command cannot delegate until its captured component lease and tool policy are inherited.".into());
        }
        let manager = self.subagent_manager(run).await?;
        let action = args["action"]
            .as_str()
            .ok_or("Subagent action is required.")?;
        let id = args["subagent_id"].as_str().unwrap_or_default();
        let run_id = args["run_id"].as_str().unwrap_or_default();
        let value = match action {
            "list" => manager.state(run.config["mode"].as_str().unwrap_or("reverie"))?,
            "start" | "delegate" => {
                let assignment: subagents::Assignment = serde_json::from_value(args.clone())?;
                let writable = run.config["security"]["permission_level"] != "read_only";
                let owner = subagents::SubagentOwner::new(
                    &run.root,
                    &run.data,
                    run.assistant.then_some("aio"),
                    &run.session,
                    &run.id,
                )?;
                let parent = subagents::ParentContext {
                    owner,
                    execution_root: run.execution_root.clone(),
                    configuration: run.config.clone(),
                    cancel: control.cancel.child_token(),
                    is_subagent: false,
                    read_only: !writable,
                    read_scope: vec![run.execution_root.clone()],
                    write_scope: if writable {
                        vec![run.execution_root.clone()]
                    } else {
                        vec![]
                    },
                };
                let child = manager.start(parent, assignment)?;
                if action == "delegate" {
                    self.wait_subagent(run, control, manager, &child.run_id, None)
                        .await?
                } else {
                    serde_json::to_value(child)?
                }
            }
            "status" => serde_json::to_value(
                manager
                    .status(required_run(run_id)?)?
                    .ok_or("Subagent run not found.")?,
            )?,
            "cancel" => serde_json::to_value(
                manager
                    .cancel(required_run(run_id)?)?
                    .ok_or("Subagent run not found.")?,
            )?,
            "wait" => {
                let timeout = match args.get("timeout") {
                    None => None,
                    Some(v) => {
                        let n = v
                            .as_f64()
                            .filter(|n| n.is_finite() && *n >= 0.0)
                            .ok_or("Subagent timeout must be a finite nonnegative number.")?;
                        Some(
                            Duration::try_from_secs_f64(n)
                                .map_err(|_| "Subagent timeout is out of range.")?,
                        )
                    }
                };
                self.wait_subagent(run, control, manager, required_run(run_id)?, timeout)
                    .await?
            }
            "context" => {
                let keys = args
                    .get("context_keys")
                    .map(|value| serde_json::from_value::<Vec<String>>(value.clone()))
                    .transpose()?;
                manager.context(id, keys.as_deref())?
            }
            "remember" => manager.remember(
                id,
                args["context_key"]
                    .as_str()
                    .ok_or("context_key is required.")?,
                &args["context_value"],
            )?,
            "forget" => {
                json!({"forgotten":manager.forget(id,args["context_key"].as_str().ok_or("context_key is required.")?)?})
            }
            "clear_context" => {
                manager.clear_context(id)?;
                json!({"cleared":true})
            }
            "create" | "delete" | "set_model" => {
                let reference = if action != "delete" {
                    let snapshot = child_snapshot(&run.config, &args["model_ref"])?;
                    let configuration = models::resolve(&run.config, &snapshot)?;
                    if models::active_for_execution(&configuration)?.is_none() {
                        return Err("The Subagent model reference is not executable.".into());
                    }
                    models::capture(&configuration)["model_ref"].clone()
                } else {
                    Value::Null
                };
                let mut result = Value::Null;
                let definitions = run.plugin_agents.get().unwrap();
                let configuration = crate::config::ConfigStore::at(
                    run.monitor_configuration.clone(),
                )
                .update(|fields| {
                    let current = Value::Object(fields.clone());
                    let update = (|| -> Result<Value> {
                        let mut roster = definitions.roster(&current)?;
                        result = match action {
                            "create" => serde_json::to_value(roster.create(
                                id,
                                &reference,
                                args["mode"].as_str().unwrap_or("reverie"),
                            )?)?,
                            "delete" => json!({"deleted":roster.delete(id)}),
                            _ => serde_json::to_value(roster.set_model(id, &reference)?)?,
                        };
                        Ok(roster.section())
                    })()
                    .map_err(std::io::Error::other)?;
                    fields.insert("subagents".into(), update);
                    Ok(())
                })?;
                manager.replace_roster(definitions.roster(&configuration)?)?;
                result
            }
            _ => return Err("Unsupported Subagent action.".into()),
        };
        Ok(ToolResult::ok(serde_json::to_string_pretty(&value)?, value))
    }

    async fn wait_subagent(
        &self,
        run: &Run,
        control: &RunControl,
        manager: &subagents::SubagentManager,
        id: &str,
        timeout: Option<Duration>,
    ) -> Result<Value> {
        let mut lease = lock(&run.execution_slot)?
            .take()
            .ok_or("The parent execution slot is unavailable.")?;
        let waited = lease
            .yield_while(manager.wait(id, timeout), &control.cancel)
            .await;
        *lock(&run.execution_slot)? = Some(lease);
        Ok(serde_json::to_value(
            waited??.ok_or("Subagent run not found.")?,
        )?)
    }
}

fn required_run(id: &str) -> Result<&str> {
    if id.is_empty() {
        Err("run_id is required.".into())
    } else {
        Ok(id)
    }
}
