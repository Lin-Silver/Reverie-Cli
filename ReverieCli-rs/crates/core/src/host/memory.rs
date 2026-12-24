use super::{KernelHost, Result, Run, RunControl, context, lock};
use crate::{compaction, memory, models, provider::ToolCall, session::context::ContextRecord};
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

struct SourceEvent {
    id: String,
    kind: &'static str,
    actor: &'static str,
    payload: Value,
}

fn package_budget(run: &Run, messages: &[Value], tools: &[Value]) -> Result<(usize, usize)> {
    let capacity = context::capacity(&run.config);
    let tokenizer = compaction::text_tokenizer()?;
    let schema_tokens = tokenizer.count_ordinary(&serde_json::to_string(tools)?);
    let base_tokens = compaction::count_messages(messages)
        .tokens
        .saturating_add(schema_tokens);
    let reserve = run.model["max_output_tokens"]
        .as_u64()
        .or(run.model["max_tokens"].as_u64())
        .or(run.model["max_completion_tokens"].as_u64())
        .unwrap_or_else(|| {
            if run.model["provider"] == "anthropic" {
                16_384
            } else {
                0
            }
        }) as usize;
    let total_budget = (capacity.saturating_mul(6) / 100).clamp(3500, 10_000);
    Ok((
        total_budget
            .min(capacity.saturating_sub(base_tokens.saturating_add(reserve).saturating_add(8))),
        total_budget,
    ))
}

fn append_package(messages: &mut Vec<Value>, content: &str) {
    if content.is_empty() {
        return;
    }
    if let Some(system) = messages
        .first_mut()
        .filter(|message| message["role"] == "system")
    {
        system["content"] = json!(format!(
            "{}\n\n{}",
            system["content"].as_str().unwrap_or_default(),
            content
        ));
    } else {
        messages.insert(0, json!({"role":"system","content":content}));
    }
}

fn sources(
    records: &[ContextRecord],
    user_id: &str,
    database: &str,
    session: &str,
    steering_message_ids: &std::collections::HashSet<String>,
) -> Result<Vec<SourceEvent>> {
    let start = records
        .iter()
        .position(|record| record.id == user_id)
        .ok_or("The original user message is unavailable for project memory capture.")?;
    let user: Value = serde_json::from_str(&records[start].payload)?;
    if user["role"] != "user" {
        return Err("Project memory capture requires the original user message identity.".into());
    }
    let mut calls = HashMap::new();
    let mut result = Vec::new();
    for record in &records[start..] {
        let message: Value = serde_json::from_str(&record.payload)?;
        if let Some(tool_calls) = message["tool_calls"].as_array() {
            for call in tool_calls {
                if let Some(id) = call["id"].as_str() {
                    calls.insert(id.to_owned(), call.clone());
                }
            }
        }
        let (kind, actor, mut payload) = if message["role"] == "user" {
            if record.id != user_id && !steering_message_ids.contains(&record.id) {
                return Err(
                    "Another user turn appeared while capturing this run's memory evidence.".into(),
                );
            }
            (
                "user_message",
                "user",
                json!({"content":message.get("raw_prompt").unwrap_or(&message["content"]),"original_message":message}),
            )
        } else if message["role"] == "tool" {
            let tool: Value = message["content"]
                .as_str()
                .and_then(|content| serde_json::from_str(content).ok())
                .unwrap_or_else(|| json!({"output":message["content"]}));
            if matches!(
                tool["status"].as_str(),
                Some("pending_approval" | "approval_delivering")
            ) {
                continue;
            }
            let call_id = message["tool_call_id"].as_str().unwrap_or_default();
            let call = calls.get(call_id);
            let arguments = call
                .and_then(|call| call["function"]["arguments"].as_str())
                .and_then(|arguments| serde_json::from_str::<Value>(arguments).ok());
            (
                "tool_result",
                "tool",
                json!({"tool_name":message["name"],"call_id":call_id,
                "arguments":arguments,"arguments_available":arguments.is_some(),
                "success":tool["success"],"output":tool["output"],"error":tool["error"],
                "status":tool["status"],"delivery":tool["data"]["delivery"],"result":tool}),
            )
        } else {
            continue;
        };
        payload["source_record_id"] = json!(record.id);
        payload["source_sequence"] = json!(record.sequence);
        payload["source_digest"] = json!(record.digest);
        payload["timestamp_source"] = json!("event_recorded_at");
        payload["source_timestamp"] = message.get("timestamp").cloned().unwrap_or(Value::Null);
        let identity = serde_json::to_vec(&(database, session, &record.id, &record.digest))?;
        result.push(SourceEvent {
            id: format!(
                "native_{}",
                Sha256::digest(identity)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            ),
            kind,
            actor,
            payload: models::without_secrets(&payload),
        });
    }
    Ok(result)
}

impl KernelHost {
    async fn refresh_writer_memory(
        &self,
        run: &Run,
        control: &RunControl,
        mut messages: Vec<Value>,
        tools: &[Value],
        emit: &impl Fn(Value),
    ) -> Result<Vec<Value>> {
        let (budget, total_budget) = package_budget(run, &messages, tools)?;
        let (data, root, execution, session, query, cancel) = (
            run.data.clone(),
            run.root.clone(),
            run.execution_root.clone(),
            run.session.clone(),
            run.prompt.clone(),
            control.cancel.clone(),
        );
        let projector = super::memory_projection::projector(run)?;
        let package = tokio::task::spawn_blocking(move || {
            let tokenizer = compaction::text_tokenizer()?;
            crate::modes::writer_project_memory(
                crate::modes::WriterMemoryRoots {
                    project_data_dir: &data,
                    original_project_root: &root,
                    execution_root: &execution,
                    event_projector: &projector,
                },
                &session,
                &query,
                budget,
                &|text| tokenizer.count_ordinary(text),
                &|| cancel.is_cancelled(),
            )
        })
        .await??;
        if let Some(package) = package {
            emit(
                json!({"type":"memory.context","source":"writer_project_memory","workspace_id":package.workspace_id,"project_root":package.project_root,
                "execution_root":package.context.execution_root,"revision":package.context.revision,"memory_ids":package.context.records.iter().map(|record|&record.id).collect::<Vec<_>>(),
                "tokens":package.context.token_estimate,"budget":budget,"total_package_budget":total_budget,"diagnostics":package.context.diagnostics}),
            );
            append_package(&mut messages, &package.context.content);
        }
        Ok(messages)
    }

    pub(super) async fn memory_tool(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        if run.assistant {
            return Err(
                "AiO application memory is separate from ordinary project MemoryOS.".into(),
            );
        }
        let name = memory::canonical_tool(&call.name).ok_or("Unknown project memory tool.")?;
        let force = match args.get("force") {
            None => false,
            Some(value) => value.as_bool().ok_or("force must be a boolean.")?,
        };
        let mut confirmed = None;
        if name == "evolution_feedback" && args["action"] == "apply" && force {
            let data = run.data.clone();
            let root = run.root.clone();
            let session = run.session.clone();
            let cancel = control.cancel.clone();
            let projector = super::memory_projection::projector(run)?;
            let proposals = tokio::task::spawn_blocking(move || {
                memory::MemoryOs::open_with_cancel(&data, &root, &|| cancel.is_cancelled())?
                    .with_event_projector(projector)
                    .evolve(&json!({"action":"list"}), &session, false, &|| {
                        cancel.is_cancelled()
                    })
            })
            .await??;
            let proposal = proposals["proposals"]
                .as_array()
                .and_then(|proposals| {
                    proposals
                        .iter()
                        .find(|proposal| proposal["id"] == args["proposal_id"])
                })
                .cloned()
                .ok_or("LearningProposal not found.")?;
            let option_ids = vec!["apply_proposal".to_owned(), "decline".to_owned()];
            let decision = self.user_question_with_options(run,control,&json!({
                "question":"Apply this exact learning proposal despite its current validation status?",
                "reason":serde_json::to_string_pretty(&proposal)?,
                "options":["Apply this proposal","Decline"]
            }),Some(&option_ids),emit).await?;
            if !decision.success {
                return Ok(decision);
            }
            if decision.data["selectedOptionId"] != "apply_proposal" {
                return Err("The user declined forced learning-proposal application.".into());
            }
            let approval = memory::UserConfirmationEvidence::for_proposal(
                decision.data["question_id"]
                    .as_str()
                    .ok_or("The answered question has no trusted identity.")?,
                &run.id,
                &run.session,
                decision.data["selectedOptionId"]
                    .as_str()
                    .ok_or("The answered question has no explicit option selection.")?,
                &proposal,
            )?;
            confirmed = Some((proposal, approval));
        }
        let data = run.data.clone();
        let root = run.root.clone();
        let session = run.session.clone();
        let arguments = args.clone();
        let cancel = control.cancel.clone();
        let projector = super::memory_projection::projector(run)?;
        let value = tokio::task::spawn_blocking(move || {
            if cancel.is_cancelled() {
                return Err("Run cancelled before project memory operation.".into());
            }
            let memory =
                memory::MemoryOs::open_with_cancel(&data, &root, &|| cancel.is_cancelled())?
                    .with_event_projector(projector);
            match name {
                "memory_manager" => memory.manage(&arguments, &session, &|| cancel.is_cancelled()),
                "memory_retrieval" => {
                    memory.retrieve(&arguments, &session, &|| cancel.is_cancelled())
                }
                "evolution_feedback" => match confirmed.as_ref() {
                    Some((proposal, approval)) => memory.evolve_confirmed_with_approval(
                        &arguments,
                        &session,
                        proposal,
                        approval,
                        &|| cancel.is_cancelled(),
                    ),
                    None => memory.evolve(&arguments, &session, false, &|| cancel.is_cancelled()),
                },
                _ => unreachable!("Canonical MemoryOS tool name"),
            }
        })
        .await??;
        Ok(ToolResult::ok(serde_json::to_string_pretty(&value)?, value))
    }

    pub(super) async fn refresh_project_memory(
        &self,
        run: &Run,
        control: &RunControl,
        mut messages: Vec<Value>,
        tools: &[Value],
        emit: &impl Fn(Value),
    ) -> Result<Vec<Value>> {
        if run.child.is_some() {
            return Ok(messages);
        }
        if !run.assistant && run.config["mode"] == "writer" {
            return self
                .refresh_writer_memory(run, control, messages, tools, emit)
                .await;
        }
        let Some(user_id) = run.memory_user.as_deref().filter(|_| !run.assistant) else {
            return Ok(messages);
        };
        let (snapshot, database) = {
            let store = lock(&run.store)?;
            (
                store.context_snapshot(&run.session)?,
                store.database_path.canonicalize()?,
            )
        };
        let mut source = sources(
            &snapshot.records,
            user_id,
            database
                .to_str()
                .ok_or("Memory source database path must be Unicode.")?,
            &run.session,
            &run.steering_message_ids,
        )?;
        let seen = lock(&run.memory_seen)?.clone();
        source.retain(|event| !seen.contains(&event.id));
        let (budget, total_budget) = package_budget(run, &messages, tools)?;
        let tokenizer = compaction::text_tokenizer()?;
        let data = run.data.clone();
        let root = run.root.clone();
        let execution_root = run.execution_root.clone();
        let code_evidence = run.memory_code.clone();
        let mut recent_messages =
            super::mcp_content::project(&run.messages, &HashMap::new(), "openai-chat");
        crate::skills::project_skill_history(
            run.config["mode"].as_str().unwrap_or_default(),
            &mut recent_messages,
        )?;
        let session = run.session.clone();
        let query = run.prompt.clone();
        let cancel = control.cancel.clone();
        let projector = super::memory_projection::projector(run)?;
        let (package, captured) = tokio::task::spawn_blocking(move || {
            let memory =
                memory::MemoryOs::open_with_cancel(&data, &root, &|| cancel.is_cancelled())?
                    .with_event_projector(projector);
            let mut captured = Vec::new();
            for source in source {
                let event = match memory
                    .store
                    .get_event(&source.id, &|| cancel.is_cancelled())?
                {
                    Some(event) => {
                        if event.id != source.id
                            || event.session_id != session
                            || event.event_type != source.kind
                            || event.actor != source.actor
                            || event.payload["source_record_id"]
                                != source.payload["source_record_id"]
                            || event.payload["source_digest"] != source.payload["source_digest"]
                        {
                            return Err(
                                "Persisted memory source event has a conflicting identity.".into(),
                            );
                        }
                        event
                    }
                    None => {
                        let mut event = memory::MemoryEvent::new(
                            source.kind,
                            source.payload,
                            source.actor,
                            &session,
                            &memory.store.workspace_id,
                        );
                        event.id = source.id;
                        event
                    }
                };
                let event = memory.record_event(event, true, &|| cancel.is_cancelled())?;
                captured.push(event.id);
            }
            let package = memory.assemble_at(
                memory::AssemblyInput {
                    query: &query,
                    session_id: &session,
                    code_evidence: &code_evidence,
                    recent_messages: &recent_messages,
                    max_tokens: budget,
                },
                &execution_root,
                &|text| tokenizer.count_ordinary(text),
                &|| cancel.is_cancelled(),
            )?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>((package, captured))
        })
        .await??;
        lock(&run.memory_seen)?.extend(captured);
        emit(
            json!({"type":"memory.context","revision":package.revision,"memory_ids":package.records.iter().map(|record|&record.id).collect::<Vec<_>>(),
            "tokens":package.token_estimate,"budget":budget,"total_package_budget":total_budget,
            "tokenizer":"cl100k_base","text_exact":true,"envelope_estimated":true,
            "execution_root":package.execution_root,"code_evidence_count":package.code_evidence.len(),
            "legacy_digest":package.legacy_digest,"diagnostics":package.diagnostics}),
        );
        append_package(&mut messages, &package.content);
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn fixture(level: &str) -> (tempfile::TempDir, tempfile::TempDir, KernelHost) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel =
            crate::Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        crate::config::atomic_json(&kernel.config.path,&json!({"auto_index":false,
            "models":[{"model":"fixture","profile_id":"fixture","provider":"openai-chat","base_url":"http://127.0.0.1:1"}],
            "active_model_source":"standard","active_model_index":0,
            "security":{"permission_level":level,"permission_mode":"full_access"}})).unwrap();
        (project, app, KernelHost::new(kernel))
    }

    fn call(name: &str, args: &Value) -> ToolCall {
        ToolCall {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: name.into(),
            arguments: args.to_string(),
        }
    }

    #[tokio::test]
    async fn writer_requests_read_existing_project_memory_without_automatically_capturing_prose() {
        let (_project, _app, host) = fixture("full_control");
        let pending = host
            .begin_prompt(
                &json!({"prompt":"WRITER_PROJECT_INSTRUCTION","mode":"writer","noIndex":true}),
            )
            .unwrap();
        let base = vec![
            json!({"role":"system","content":"Writer rules"}),
            json!({"role":"user","content":"WRITER_PROJECT_INSTRUCTION"}),
        ];
        let missing = host
            .refresh_project_memory(&pending.run, &pending.control, base.clone(), &[], &|_| {})
            .await
            .unwrap();
        assert_eq!(missing, base);
        assert!(!pending.run.data.join("memory/rust-3.0.sqlite3").exists());
        let memory = memory::MemoryOs::open(&pending.run.data, &pending.run.root).unwrap();
        memory.manage(&json!({"action":"remember","memory_type":"instruction","content":"WRITER_PROJECT_INSTRUCTION Keep the confirmed chronology."}),&pending.run.session,&||false).unwrap();
        let events_before = memory.store.events_tail(500, &|| false).unwrap();
        for _ in 0..2 {
            let current = host
                .refresh_project_memory(&pending.run, &pending.control, base.clone(), &[], &|_| {})
                .await
                .unwrap();
            assert_eq!(
                current[0]["content"]
                    .as_str()
                    .unwrap()
                    .matches("Keep the confirmed chronology.")
                    .count(),
                1
            );
            assert_eq!(
                memory.store.events_tail(500, &|| false).unwrap(),
                events_before
            );
        }
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .context_snapshot(&pending.run.session)
                .unwrap()
                .records
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn manager_alias_cannot_bypass_explicit_read_only_even_with_full_access() {
        let (_project, _app, host) = fixture("read_only");
        let pending = host
            .begin_prompt(&json!({"prompt":"compiler preference","noIndex":true}))
            .unwrap();
        let args =
            json!({"action":"remember","content":"Compiler uses stable Rust","confirmed":true});
        let error = host
            .start_tool(
                &pending.run,
                &pending.control,
                &call("manage_memory", &args),
                &args,
                None,
                &mut VecDeque::new(),
                &|_| {},
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("permission"));
        assert!(!pending.run.data.join("memory/rust-3.0.sqlite3").exists());
    }

    #[tokio::test]
    async fn every_request_reads_current_memory_without_accumulating_stale_blocks_or_events() {
        let (_project, _app, host) = fixture("full_control");
        let pending = host
            .begin_prompt(&json!({"prompt":"compiler settings","noIndex":true}))
            .unwrap();
        let base = vec![
            json!({"role":"system","content":"Original rules"}),
            json!({"role":"user","content":"compiler settings"}),
        ];
        let remember = json!({"action":"remember","content":"Compiler target is ORIGINAL_TARGET","memory_type":"instruction"});
        let result = host
            .memory_tool(
                &pending.run,
                &pending.control,
                &call("memory_manager", &remember),
                &remember,
                &|_| {},
            )
            .await
            .unwrap();
        let id = result.data["memory"]["id"].as_str().unwrap();
        let first = host
            .refresh_project_memory(&pending.run, &pending.control, base.clone(), &[], &|_| {})
            .await
            .unwrap();
        assert!(
            first[0]["content"]
                .as_str()
                .unwrap()
                .contains("ORIGINAL_TARGET")
        );
        let memory = memory::MemoryOs::open(&pending.run.data, &pending.run.root).unwrap();
        let events = memory.store.events_tail(500, &|| false).unwrap();
        let original = events
            .iter()
            .find(|event| event.event_type == "user_message")
            .unwrap()
            .clone();
        let correct = json!({"action":"correct","memory_id":id,"content":"Compiler target is CORRECTED_TARGET"});
        let corrected = host
            .memory_tool(
                &pending.run,
                &pending.control,
                &call("memory-manager", &correct),
                &correct,
                &|_| {},
            )
            .await
            .unwrap();
        let corrected_id = corrected.data["memory"]["id"].as_str().unwrap();
        assert_ne!(corrected_id, id);
        let second = host
            .refresh_project_memory(&pending.run, &pending.control, base.clone(), &[], &|_| {})
            .await
            .unwrap();
        let system = second[0]["content"].as_str().unwrap();
        assert!(system.contains("CORRECTED_TARGET"));
        assert!(!system.contains("ORIGINAL_TARGET"));
        let delete = json!({"action":"delete","memory_id":corrected_id});
        host.memory_tool(
            &pending.run,
            &pending.control,
            &call("memory_manager", &delete),
            &delete,
            &|_| {},
        )
        .await
        .unwrap();
        let third = host
            .refresh_project_memory(&pending.run, &pending.control, base.clone(), &[], &|_| {})
            .await
            .unwrap();
        assert!(
            !third[0]["content"]
                .as_str()
                .unwrap()
                .contains("CORRECTED_TARGET")
        );
        let events = memory.store.events_tail(500, &|| false).unwrap();
        let users = events
            .iter()
            .filter(|event| event.event_type == "user_message")
            .collect::<Vec<_>>();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0], &original);
        assert_eq!(base[0]["content"], "Original rules");
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .context_snapshot(&pending.run.session)
                .unwrap()
                .records
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn forced_feedback_requires_a_real_answer_and_rejects_changed_proposals() {
        let (_project, _app, host) = fixture("full_control");
        let pending = host
            .begin_prompt(&json!({"prompt":"review compiler feedback","noIndex":true}))
            .unwrap();
        let memory = memory::MemoryOs::open(&pending.run.data, &pending.run.root).unwrap();
        let proposal = memory
            .evolve(
                &json!({"action":"propose","feedback":"Check compiler errors first"}),
                &pending.run.session,
                false,
                &|| false,
            )
            .unwrap()["proposal"]
            .clone();
        let args = json!({"action":"apply","proposal_id":proposal["id"],"force":true,"confirmed":true,"approved":true});
        let tool = call("evolution_feedback", &args);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let emit = |event| {
            sender.send(event).unwrap();
        };
        let apply = host.memory_tool(&pending.run, &pending.control, &tool, &args, &emit);
        let answer = async {
            let event = receiver.recv().await.unwrap();
            assert_eq!(event["type"], "user.question");
            memory.evolve(&json!({"action":"evaluate","proposal_id":proposal["id"],"approved":false,"score":0.1}),&pending.run.session,false,&||false).unwrap();
            host.resolve(&json!({"sessionId":pending.run.session,"runId":pending.run.id,"questionId":event["question_id"],"selectedOptionId":"apply_proposal"}),true).unwrap();
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(apply, answer)
        })
        .await
        .unwrap();
        assert!(
            result
                .unwrap_err()
                .to_string()
                .to_lowercase()
                .contains("changed")
        );
        assert!(
            memory
                .store
                .load_items(&memory::MemoryFilter::default(), &|| false)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn persisted_mcp_failure_is_projected_from_its_verified_row_without_rewriting_raw_memory()
    {
        let (_project, _app, host) = fixture("full_control");
        let mut pending = host
            .begin_prompt(&json!({"prompt":"MODEL_VISIBLE failure","noIndex":true}))
            .unwrap();
        let raw = json!({"success":false,"status":"error","output":"MODEL_VISIBLE failure USER_ONLY_PRIVATE",
            "error":"MODEL_VISIBLE failure USER_ONLY_PRIVATE","data":{"server_id":"manual:fixture","generation":"fixed-generation","delivery":"completed",
            "mcp":{"isError":true,"content":[{"type":"text","text":"MODEL_VISIBLE failure"},
                {"type":"text","text":"USER_ONLY_PRIVATE","annotations":{"audience":["user"]}}]}}});
        let additions = vec![
            json!({"role":"assistant","tool_calls":[{"id":"fixture-mcp-call","function":{"name":"mcp_fixture_failure","arguments":"{}"}}]}),
            json!({"role":"tool","name":"mcp_fixture_failure","tool_call_id":"fixture-mcp-call","content":raw.to_string()}),
        ];
        lock(&pending.run.store)
            .unwrap()
            .append(&pending.run.session, "mcp-fixture-event", &additions)
            .unwrap();
        pending.run.messages.extend(additions);
        let (snapshot, database) = {
            let store = lock(&pending.run.store).unwrap();
            (
                store.context_snapshot(&pending.run.session).unwrap(),
                store.database_path.canonicalize().unwrap(),
            )
        };
        let source = sources(
            &snapshot.records,
            pending.run.memory_user.as_ref().unwrap(),
            database.to_str().unwrap(),
            &pending.run.session,
            &Default::default(),
        )
        .unwrap()
        .into_iter()
        .find(|source| source.kind == "tool_result")
        .unwrap();
        let previous = memory::MemoryOs::open(&pending.run.data, &pending.run.root)
            .unwrap()
            .with_event_projector(std::sync::Arc::new(|event| Ok(Some(event.clone()))));
        let mut event = memory::MemoryEvent::new(
            source.kind,
            source.payload,
            source.actor,
            &pending.run.session,
            &previous.store.workspace_id,
        );
        event.id = source.id;
        previous
            .record_event(event.clone(), true, &|| false)
            .unwrap();
        let original = previous
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .pop()
            .unwrap();
        assert!(original.content.contains("USER_ONLY_PRIVATE"));
        let args = json!({"query":"MODEL_VISIBLE failure","memory_type":"failure_experience"});
        let result = host
            .memory_tool(
                &pending.run,
                &pending.control,
                &call("memory_retrieval", &args),
                &args,
                &|_| {},
            )
            .await
            .unwrap();
        let visible = result.data.to_string();
        assert!(visible.contains("MODEL_VISIBLE"));
        assert!(!visible.contains("USER_ONLY_PRIVATE"), "{visible}");
        let base = vec![
            json!({"role":"system","content":"Local rules"}),
            json!({"role":"user","content":"MODEL_VISIBLE failure"}),
        ];
        let package = host
            .refresh_project_memory(&pending.run, &pending.control, base, &[], &|_| {})
            .await
            .unwrap();
        assert!(
            !serde_json::to_string(&package)
                .unwrap()
                .contains("USER_ONLY_PRIVATE")
        );
        let unchanged = previous.store.get(&original.id, true).unwrap().unwrap();
        assert_eq!(unchanged.content, original.content);
        assert_eq!(unchanged.version, original.version);
        assert_eq!(unchanged.evidence, original.evidence);
        assert_eq!(unchanged.source_event_ids, original.source_event_ids);
        assert_eq!(
            previous
                .store
                .get_event(&event.id, &|| false)
                .unwrap()
                .unwrap(),
            event
        );
        let projector = super::super::memory_projection::projector(&pending.run).unwrap();
        let mut wrong = event.clone();
        wrong.payload["source_digest"] = json!("unverified-digest");
        assert!(projector(&wrong).unwrap().is_none());
        wrong = event.clone();
        wrong.session_id = "another-session".into();
        assert!(projector(&wrong).unwrap().is_none());
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .context_snapshot(&pending.run.session)
                .unwrap()
                .records,
            snapshot.records
        );
    }

    #[tokio::test]
    async fn forced_feedback_does_not_treat_matching_free_text_as_an_option_click() {
        let (_project, _app, host) = fixture("full_control");
        let pending = host
            .begin_prompt(&json!({"prompt":"review compiler feedback","noIndex":true}))
            .unwrap();
        let memory = memory::MemoryOs::open(&pending.run.data, &pending.run.root).unwrap();
        let proposal = memory
            .evolve(
                &json!({"action":"propose","feedback":"Check compiler errors first"}),
                &pending.run.session,
                false,
                &|| false,
            )
            .unwrap()["proposal"]
            .clone();
        let args =
            json!({"action":"apply","proposal_id":proposal["id"],"force":true,"confirmed":true});
        let tool = call("evolution_feedback", &args);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let emit = |event| {
            sender.send(event).unwrap();
        };
        let apply = host.memory_tool(&pending.run, &pending.control, &tool, &args, &emit);
        let answer = async {
            let event = receiver.recv().await.unwrap();
            assert_eq!(event["type"], "user.question");
            host.resolve(&json!({"sessionId":pending.run.session,"runId":pending.run.id,"questionId":event["question_id"],"answer":"Apply this proposal"}),true).unwrap();
        };
        let (result, ()) = tokio::join!(apply, answer);
        assert!(
            result.is_err(),
            "Matching free text must not authorize forced feedback: {result:?}"
        );
        assert!(
            memory
                .store
                .load_items(&memory::MemoryFilter::default(), &|| false)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn raw_event_projection_keeps_source_identity_arguments_and_terminal_delivery() {
        let messages = [
            json!({"role":"user","content":"expanded","raw_prompt":"  原文\r\n"}),
            json!({"role":"assistant","tool_calls":[{"id":"call","function":{"name":"create_file","arguments":"{\"path\":\"file.txt\",\"content\":\"exact\",\"api_key\":\"secret\"}"}}]}),
            json!({"role":"tool","name":"create_file","tool_call_id":"call","content":json!({"success":true,"status":"completed","output":"saved","data":{"delivery":"completed"}}).to_string()}),
        ];
        let records = messages
            .iter()
            .enumerate()
            .map(|(index, message)| ContextRecord {
                sequence: index as i64,
                id: format!("row-{index}"),
                payload: message.to_string(),
                digest: format!("digest-{index}"),
            })
            .collect::<Vec<_>>();
        let projected = sources(
            &records,
            "row-0",
            "database",
            "session",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(projected.len(), 2);
        assert_eq!(projected[0].payload["content"], "  原文\r\n");
        assert_eq!(
            projected[0].payload["timestamp_source"],
            "event_recorded_at"
        );
        assert_eq!(projected[1].payload["arguments"]["path"], "file.txt");
        assert!(projected[1].payload["arguments"].get("api_key").is_none());
        assert_eq!(projected[1].payload["tool_name"], "create_file");
        assert_eq!(projected[1].payload["success"], true);
        assert_eq!(
            projected[1].id,
            sources(
                &records,
                "row-0",
                "database",
                "session",
                &Default::default()
            )
            .unwrap()[1]
                .id
        );
        assert_ne!(
            projected[1].id,
            sources(&records, "row-0", "foreign", "session", &Default::default()).unwrap()[1].id
        );
        assert_ne!(
            projected[1].id,
            sources(
                &records,
                "row-0",
                "database",
                "foreign",
                &Default::default()
            )
            .unwrap()[1]
                .id
        );
    }
}
