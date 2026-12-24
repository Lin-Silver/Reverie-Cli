use super::{EventSink, KernelHost, Result, Run, RunControl, lock, models};
use crate::{
    compaction::{self, CompactionKind, CompactionOptions, CompactionOutcome, CompactionResponse},
    provider::ProviderClient,
    session::{SessionStore, context::ContextSource},
};
use reverie_protocol::Reply;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod manual;
pub(super) use manual::{DeferredContext, is_tool, tool_definition};

#[cfg(test)]
mod resume_tests;

pub(super) struct ResumedUser {
    pub source: ContextSource,
    pub sequence: i64,
    pub message: Value,
    pub prompt: String,
}

fn resumed_prompt(user: &Value) -> Result<String> {
    let content = &user["content"];
    let mut media = false;
    let fallback = if let Some(text) = content.as_str() {
        text.to_owned()
    } else if let Some(parts) = content.as_array() {
        parts
            .iter()
            .filter_map(|part| match part["type"].as_str().unwrap_or("") {
                "text" | "input_text" | "output_text" => part["text"].as_str(),
                "local_image" | "local_video" | "image" | "image_url" | "input_image" | "video"
                | "video_url" | "input_video" | "audio" | "input_audio" | "input_file" => {
                    media = true;
                    None
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };
    let prompt = user["raw_prompt"].as_str().unwrap_or(&fallback);
    if prompt.trim().is_empty() && fallback.trim().is_empty() && !media {
        return Err("The saved request has no recoverable text or media content.".into());
    }
    Ok(prompt.to_owned())
}

pub struct PendingCompaction {
    id: String,
    project: PathBuf,
    execution_root: PathBuf,
    session: String,
    store: Mutex<SessionStore>,
    model: Value,
    config: Value,
    context_engine: Value,
    operation: manual::Operation,
    control: Arc<RunControl>,
}

#[derive(Clone, Copy)]
struct ReductionTarget<'a> {
    store: &'a Mutex<SessionStore>,
    model: &'a Value,
    config: &'a Value,
    control: &'a RunControl,
    run_id: &'a str,
    current_task: bool,
    system: &'a str,
    execution_root: &'a std::path::Path,
    keep_last_messages: Option<usize>,
    plugin_command: Option<&'a super::plugin_commands::Invocation>,
}

pub(super) fn capacity(config: &Value) -> usize {
    config["max_context_tokens"]
        .as_u64()
        .filter(|value| *value > 0)
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(128_000)
}

pub(crate) fn usage(messages: &[Value], config: &Value) -> Value {
    let counted = compaction::count_messages(messages);
    let max = capacity(config);
    json!({"basis":"saved_native_context_estimate","tokenizer":counted.tokenizer,
        "total_tokens":counted.tokens,"max_tokens":max,"remaining_tokens":max.saturating_sub(counted.tokens),
        "percentage":counted.tokens as f64 / max as f64 * 100.0,"overhead_tokens":0,
        "segments":[{"key":"history","tokens":counted.tokens,"messages":messages.len(),"share":100.0}],
        "reasoning_tokens":0,"payload_message_count":messages.len(),"history_message_count":messages.len(),
        "history_limit":messages.len(),"compaction_tokens":(max as u128 * 70 / 100) as usize,"rotation_tokens":(max as u128 * 82 / 100) as usize,
        "text_exact":counted.text_exact,"envelope_estimated":counted.envelope_estimated,
        "media_estimated":counted.media_estimated,"fallback_reason":counted.fallback_reason})
}

fn message_threshold(config: &Value) -> u64 {
    config["compaction_message_threshold"]
        .as_u64()
        .filter(|n| *n > 0)
        .unwrap_or(95)
}

fn ordinary_due(config: &Value, tokens: usize, count: u64) -> bool {
    if config["compaction_message_mode"] == true {
        count >= message_threshold(config)
    } else {
        compaction::needs_compression(tokens, capacity(config))
    }
}

pub(super) fn automatic_reduction_due(run: &Run) -> Result<bool> {
    let tokens = compaction::count_messages(&run.plugin_messages()?).tokens;
    let count = if run.config["compaction_message_mode"] == true {
        lock(&run.store)?
            .assistant_message_cycle(&run.session)?
            .count
    } else {
        0
    };
    Ok(ordinary_due(&run.config, tokens, count)
        || compaction::needs_handoff(tokens, capacity(&run.config)))
}

pub(crate) fn frequency_usage(
    store: &SessionStore,
    session: &str,
    config: &Value,
) -> Result<Value> {
    let cycle = store.assistant_message_cycle(session)?;
    Ok(
        json!({"mode":if config["compaction_message_mode"]==true {"assistant_messages"}else{"tokens"},
        "original_assistant_messages":cycle.count,"threshold":message_threshold(config),
        "boundary_sequence":cycle.boundary_sequence}),
    )
}

fn run_usage(run: &Run) -> Result<Value> {
    let mut current = usage(&run.plugin_messages()?, &run.config);
    let store = lock(&run.store)?;
    current["compaction_policy"] = frequency_usage(&store, &run.session, &run.config)?;
    current["basis"] = json!("native_next_request_estimate");
    Ok(current)
}

impl KernelHost {
    pub(super) fn resumed_user(&self, payload: &Value) -> Result<ResumedUser> {
        if payload["freshSession"] == true {
            return Err("A fresh conversation cannot resume a saved request.".into());
        }
        if payload["promptAlreadySaved"] == true {
            return Err("Ordinary resume cannot use the AiO saved-prompt flag.".into());
        }
        let session = payload["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Resuming requires a conversation identity.")?;
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        let snapshot = kernel.session_store()?.context_snapshot(session)?;
        let user = snapshot
            .active
            .iter()
            .rev()
            .find(|entry| entry.message["role"] == "user")
            .ok_or("The conversation has no saved user request to resume.")?;
        let prompt = resumed_prompt(&user.message)?;
        for field in ["prompt", "message"] {
            if let Some(value) = payload.get(field)
                && value.as_str() != Some(prompt.as_str())
                && !(user.message["raw_prompt"].as_str().is_none()
                    && user.message.get("content") == Some(value))
            {
                return Err(
                    "The resumed request must match the complete saved user prompt.".into(),
                );
            }
        }
        for key in ["attachment", "attachments"] {
            if let Some(requested) = payload.get(key) {
                let matches = match user.message.get(key) {
                    Some(original) => requested == original,
                    None => requested.is_null() || requested.as_array().is_some_and(Vec::is_empty),
                };
                if !matches {
                    return Err(
                        "The resumed attachments differ from the complete saved user payload."
                            .into(),
                    );
                }
            }
        }
        Ok(ResumedUser {
            source: snapshot.source.clone(),
            sequence: user.sequence,
            message: user.message.clone(),
            prompt,
        })
    }

    pub fn begin_compaction(&self, payload: &Value) -> Result<PendingCompaction> {
        let operation = manual::Operation::parse(payload)?;
        let mut active = lock(&self.active)?;
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        let session = payload["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Compacting requires a conversation identity.")?
            .to_owned();
        let id = payload["runId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("Invalid compaction operation identity.".into());
        }
        if active.contains_key(&id)
            || active.values().any(|control| {
                control.session_id == session
                    && control.assistant == kernel.assistant_mode
                    && (control.assistant || control.project_root == kernel.project_root)
            })
        {
            return Err("A run is already active for this conversation.".into());
        }
        let page = kernel.session_store()?.page(&session, None, 1)?;
        let execution_root = page
            .metadata
            .get("workspace_path")
            .and_then(Value::as_str)
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?
            .unwrap_or_else(|| kernel.project_root.clone());
        let defaults = kernel.scoped_effective()?;
        let snapshot = page
            .metadata
            .get("runtime_config")
            .cloned()
            .unwrap_or_else(|| models::capture(&defaults));
        let mut config = models::resolve(&defaults, &snapshot)?;
        config["request_context"] = crate::request_identity::context(
            Some(&session),
            &kernel.project_root,
            crate::request_identity::parent_session(&page.metadata),
        );
        let model = match if operation.needs_model() {
            models::active_for_execution(&config)?
        } else {
            models::active(&config)
        } {
            Some(model) => model,
            None if operation.needs_model() => {
                return Err("Select a configured model before compacting context.".into());
            }
            None => json!({}),
        };
        let store = if kernel.assistant_mode {
            SessionStore::open_assistant(&super::modes::aio::data_directory(&kernel.app_root))?
        } else {
            SessionStore::open(&kernel.project_data_dir, &kernel.project_root)?
        };
        store.ensure_reduction_run(&session, None)?;
        let control = Arc::new(RunControl {
            cancel: CancellationToken::new(),
            commit_gate: Default::default(),
            output: Default::default(),
            pause_phase: Mutex::new(super::PausePhase::Running),
            pause_changed: Default::default(),
            session_id: session.clone(),
            project_root: kernel.project_root.clone(),
            assistant: kernel.assistant_mode,
            approval_ready: Default::default(),
            approvals: Mutex::new(Default::default()),
            questions: Mutex::new(Default::default()),
            shutdown_question: Default::default(),
            pause_for_resume: Default::default(),
        });
        active.insert(id.clone(), control.clone());
        Ok(PendingCompaction {
            id,
            project: kernel.project_root.clone(),
            execution_root,
            session,
            store: Mutex::new(store),
            model,
            config,
            context_engine: kernel.context_status(),
            operation,
            control,
        })
    }

    pub async fn complete_compaction(
        &self,
        request_id: Value,
        pending: PendingCompaction,
        sink: EventSink,
    ) -> Reply {
        let result = self
            .manage_context(
                ReductionTarget {
                    store: &pending.store,
                    model: &pending.model,
                    config: &pending.config,
                    control: &pending.control,
                    run_id: &pending.id,
                    current_task: false,
                    system: "",
                    execution_root: &pending.execution_root,
                    keep_last_messages: None,
                    plugin_command: None,
                },
                &pending.operation,
                &sink,
            )
            .await;
        if let Ok(mut active) = self.active.lock() {
            active.remove(&pending.id);
        }
        let committed = result
            .as_ref()
            .is_ok_and(|(_, report)| report["changed"] == true);
        let state = if committed {
            "completed"
        } else if pending.control.cancel.is_cancelled() {
            "cancelled"
        } else if result.is_err() {
            "failed"
        } else {
            "completed"
        };
        sink(
            json!({"type":"run.finished","state":state,"project_root":pending.project,"session_id":pending.session,"run_id":pending.id}),
        );
        let fields = (|| -> Result<Value> {
            let (messages, report) = result?;
            let mut store = lock(&pending.store)?;
            let mut current_usage = usage(&messages, &pending.config);
            current_usage["compaction_policy"] =
                frequency_usage(&store, &pending.session, &pending.config)?;
            Ok(
                json!({"success":report.get("success").unwrap_or(&report["changed"]),"message":report["message"],"compaction":report,
                "session":store.page(&pending.session,None,200)?,"sessions":store.list()?,
                "usage":current_usage,"session_id":pending.session,"run_id":pending.id,"project_root":pending.project,
                "recovery":{"available":false,"status":"migration_pending","summary":{"available":false},"operations":[],"checkpoints":[]},
                "context_engine":pending.context_engine}),
            )
        })();
        match fields {
            Ok(fields) => Reply::new(
                Some(request_id),
                "context.compacted",
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(request_id, error),
        }
    }

    async fn reduce_context(
        &self,
        target: ReductionTarget<'_>,
        kind: CompactionKind,
        focus: &str,
        sink: &EventSink,
    ) -> Result<(Vec<Value>, Value)> {
        if target.control.cancel.is_cancelled() {
            return Err("Context reduction was cancelled.".into());
        }
        let (snapshot, checkpoint) = {
            let store = lock(target.store)?;
            store.ensure_reduction_run(
                &target.control.session_id,
                target.current_task.then_some(target.run_id),
            )?;
            let snapshot = store.context_snapshot(&target.control.session_id)?;
            let checkpoint = store.checkpoint_context(&snapshot)?;
            (snapshot, checkpoint)
        };
        let options = CompactionOptions {
            assistant_message_mode: target.config["compaction_message_mode"] == true,
            focus: focus.into(),
            system_context: target.system.into(),
            max_tokens: capacity(target.config),
            reason: "native context capacity".into(),
            keep_last_messages: target.keep_last_messages,
            ..Default::default()
        };
        let mut model_snapshot = target
            .plugin_command
            .map(|command| command.model_snapshot(&snapshot))
            .transpose()?;
        if !crate::skills::pixelcore_allowed(target.config["mode"].as_str().unwrap_or_default()) {
            let view = model_snapshot.get_or_insert_with(|| snapshot.clone());
            for entry in &mut view.active {
                crate::skills::project_restricted_skill_result(&mut entry.message)?;
            }
        }
        let Some(mut request) = compaction::prepare(
            model_snapshot.as_ref().unwrap_or(&snapshot),
            &checkpoint,
            kind,
            &options,
        )?
        else {
            return Ok((
                snapshot.messages(),
                json!({"changed":false,"message":"No complete older context needs reduction."}),
            ));
        };
        let proxy = target.config["api_proxy"].as_str().unwrap_or_default();
        let client = {
            let mut clients = lock(&self.clients)?;
            if !clients.contains_key(proxy) {
                clients.insert(proxy.into(), Arc::new(ProviderClient::new(Some(proxy))?));
            }
            clients[proxy].clone()
        };
        let mut configuration = target.config.clone();
        configuration["stream_responses"] = json!(false);
        let quiet = |_: Value| {};
        loop {
            if target.control.cancel.is_cancelled() {
                return Err("Context reduction was cancelled.".into());
            }
            sink(
                json!({"type":"context.compaction.started","kind":kind,"attempt":request.attempt,
                "session_id":target.control.session_id,"project_root":target.control.project_root,"run_id":target.run_id}),
            );
            let response = client
                .chat(
                    target.model,
                    &configuration,
                    &request.messages,
                    &[],
                    &target.control.cancel,
                    &quiet,
                )
                .await;
            if target.control.cancel.is_cancelled() {
                return Err("Context reduction was cancelled before switching context.".into());
            }
            let response = match response {
                Ok(turn) if turn.tool_calls.is_empty() => CompactionResponse::Text(turn.content),
                Ok(_) => CompactionResponse::Failed(
                    "The summary model attempted tool execution; no tools were run.".into(),
                ),
                Err(_) => CompactionResponse::Failed("The summary model request failed.".into()),
            };
            match compaction::complete(&request, response, target.model)? {
                CompactionOutcome::Repair(repair) => {
                    request = repair;
                }
                CompactionOutcome::Unchanged { reason } => {
                    return Ok((
                        snapshot.messages(),
                        json!({"changed":false,"message":reason,"kind":kind}),
                    ));
                }
                CompactionOutcome::Ready(prepared) => {
                    if target.control.cancel.is_cancelled() {
                        return Err(
                            "Context reduction was cancelled before switching context.".into()
                        );
                    }
                    let current = lock(target.store)?.segment_context_checked(
                        &snapshot,
                        &checkpoint,
                        &prepared,
                        &format!(
                            "{}:context:{kind:?}:{}",
                            target.run_id, snapshot.source.revision
                        ),
                        target.current_task.then_some(target.run_id),
                        || {
                            let gate = lock(&target.control.commit_gate)?;
                            if target.control.cancel.is_cancelled() {
                                return Err("Context reduction was cancelled before commit.".into());
                            }
                            Ok(gate)
                        },
                    )?;
                    let report = json!({"changed":true,"message":"Context reduced; complete source transcript retained in a verified checkpoint.",
                        "kind":kind,"origin":prepared.origin,"fallback_reason":prepared.fallback_reason,
                        "source":prepared.source,"checkpoint":checkpoint,"usage_before":prepared.usage_before,"usage_after":prepared.usage_after});
                    sink(
                        json!({"type":"context.compaction.finished","compaction":report,"session_id":target.control.session_id,
                        "project_root":target.control.project_root,"run_id":target.run_id}),
                    );
                    return Ok((current.messages(), report));
                }
            }
        }
    }

    pub(super) async fn adjust_run_context(
        &self,
        run: &mut Run,
        control: &RunControl,
        sink: &EventSink,
    ) -> Result<()> {
        let max = capacity(&run.config);
        let count = if run.config["compaction_message_mode"] == true {
            lock(&run.store)?
                .assistant_message_cycle(&run.session)?
                .count
        } else {
            0
        };
        let regular = ordinary_due(
            &run.config,
            compaction::count_messages(&run.plugin_messages()?).tokens,
            count,
        );
        if !regular
            && !compaction::needs_handoff(
                compaction::count_messages(&run.plugin_messages()?).tokens,
                max,
            )
        {
            let current = run_usage(run)?;
            sink(
                json!({"type":"context.usage","usage":current,"session_id":run.session,"project_root":run.root,"run_id":run.id}),
            );
            return Ok(());
        }
        let system = run
            .messages
            .first()
            .filter(|message| message["role"] == "system")
            .cloned();
        let text = system
            .as_ref()
            .and_then(|message| message["content"].as_str())
            .unwrap_or_default();
        let target = ReductionTarget {
            store: &run.store,
            model: &run.model,
            config: &run.config,
            control,
            run_id: &run.id,
            current_task: true,
            system: text,
            execution_root: &run.execution_root,
            keep_last_messages: None,
            plugin_command: run.plugin_command.as_ref(),
        };
        if regular {
            let (mut messages, report) = self
                .reduce_context(target, CompactionKind::Compression, "", sink)
                .await?;
            if let Some(system) = system.clone() {
                messages.insert(0, system);
            }
            if report["changed"] == true {
                run.messages = messages;
                run.activities
                    .push(json!({"event":"context_compaction","compaction":report}));
            } else {
                sink(
                    json!({"type":"context.compaction.deferred","session_id":run.session,
                "run_id":run.id,"message":report["message"]}),
                );
            }
        }
        if compaction::needs_handoff(
            compaction::count_messages(&run.plugin_messages()?).tokens,
            max,
        ) {
            let target = ReductionTarget {
                store: &run.store,
                model: &run.model,
                config: &run.config,
                control,
                run_id: &run.id,
                current_task: true,
                system: text,
                execution_root: &run.execution_root,
                keep_last_messages: None,
                plugin_command: run.plugin_command.as_ref(),
            };
            let (mut messages, report) = self
                .reduce_context(target, CompactionKind::Handoff, "", sink)
                .await?;
            if report["changed"] != true {
                return Err(report["message"]
                    .as_str()
                    .unwrap_or("Context handoff did not succeed.")
                    .to_owned()
                    .into());
            }
            if let Some(system) = system {
                messages.insert(0, system);
            }
            run.messages = messages;
            run.activities
                .push(json!({"event":"context_handoff","compaction":report}));
        }
        if compaction::count_messages(&run.plugin_messages()?).tokens >= max {
            return Err(
                "The preserved request and instructions exceed the configured context capacity."
                    .into(),
            );
        }
        let current = run_usage(run)?;
        sink(
            json!({"type":"context.usage","usage":current,"session_id":run.session,"project_root":run.root,"run_id":run.id}),
        );
        Ok(())
    }
}

#[cfg(test)]
mod frequency_tests {
    use super::*;

    #[test]
    fn original_assistant_message_mode_uses_n_boundaries_and_preserves_token_mode() {
        let config = json!({"compaction_message_mode":true,"compaction_message_threshold":95,"max_context_tokens":1000});
        assert!(!ordinary_due(&config, 800, 94));
        assert!(ordinary_due(&config, 1, 95));
        assert!(ordinary_due(&config, 1, 96));
        assert!(compaction::needs_handoff(820, capacity(&config)));
        let disabled = json!({"compaction_message_mode":false,"compaction_message_threshold":1,"max_context_tokens":1000});
        assert!(!ordinary_due(&disabled, 699, 100));
        assert!(ordinary_due(&disabled, 700, 0));
    }
}
