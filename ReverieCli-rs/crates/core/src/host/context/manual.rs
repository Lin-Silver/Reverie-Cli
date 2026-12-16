use super::{KernelHost, ReductionTarget, Run, RunControl, lock};
use crate::{Result, compaction, provider::ToolCall};
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub(in crate::host) struct DeferredContext {
    call: ToolCall,
    operation: Operation,
}

pub(super) struct Operation {
    action: String,
    keep: usize,
    args: Value,
}

impl Operation {
    pub(super) fn parse(args: &Value) -> Result<Self> {
        if !args.is_object() {
            return Err("Context arguments must be an object.".into());
        }
        let action = match args.get("action") {
            None => "compress",
            Some(Value::String(action)) => action,
            _ => return Err("Context action must be text.".into()),
        };
        if ![
            "compress",
            "truncate_history",
            "summarize_history",
            "summarize_game_context",
            "checkpoint",
            "restore",
        ]
        .contains(&action)
        {
            return Err("Unknown context management action.".into());
        }
        let keep = match args.get("keep_last_messages") {
            None | Some(Value::Null) => {
                if action == "compress" {
                    8
                } else {
                    20
                }
            }
            Some(value) => value
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| *value > 0)
                .ok_or("keep_last_messages must be a positive integer.")?,
        };
        for field in [
            "focus",
            "summary",
            "checkpoint_id",
            "gdd_path",
            "asset_manifest_path",
            "task_list_path",
        ] {
            if args
                .get(field)
                .is_some_and(|value| !value.is_null() && !value.is_string())
            {
                return Err(format!("{field} must be text.").into());
            }
        }
        if action == "summarize_history"
            && args["summary"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .is_empty()
        {
            return Err("Summary text is required for summarize_history.".into());
        }
        if action == "restore"
            && args["checkpoint_id"]
                .as_str()
                .unwrap_or_default()
                .is_empty()
        {
            return Err("A managed checkpoint_id is required for restore.".into());
        }
        Ok(Self {
            action: action.into(),
            keep,
            args: args.clone(),
        })
    }

    pub(super) fn needs_model(&self) -> bool {
        self.action == "compress"
    }
}

pub(in crate::host) fn is_tool(name: &str) -> bool {
    ["context_management", "manage_context", "compress_context"].contains(&name)
}

pub(in crate::host) fn tool_definition() -> Value {
    json!({"type":"function","function":{"name":"context_management",
        "description":"Manage your conversation context: compress, truncate, summarize, checkpoint or restore. Original messages remain stored. A call is applied after its complete tool group and pending approvals; read the subsequent context result before claiming success. Checkpoint restore changes only the managed conversation view, never workspace files.",
        "parameters":{"type":"object","properties":{
            "action":{"type":"string","enum":["compress","truncate_history","summarize_history","summarize_game_context","checkpoint","restore"]},
            "keep_last_messages":{"type":"integer","minimum":1},"focus":{"type":"string"},"summary":{"type":"string"},
            "checkpoint_id":{"type":"string"},"gdd_path":{"type":"string"},"asset_manifest_path":{"type":"string"},"task_list_path":{"type":"string"}
        },"required":["action"],"additionalProperties":false}}})
}

impl KernelHost {
    pub(in crate::host) fn queue_context_tool(
        &self,
        run: &Run,
        call: &ToolCall,
        args: &Value,
    ) -> Result<ToolResult> {
        if args["action"].as_str().is_none() {
            return Err("A context action is required.".into());
        }
        let operation = Operation::parse(args)?;
        let mut queued = lock(&run.context_operations)?;
        if queued.iter().any(|pending| pending.call.id == call.id) {
            return Err("This context operation is already queued.".into());
        }
        queued.push_back(DeferredContext {
            call: call.clone(),
            operation,
        });
        Ok(ToolResult {
            success: false,
            output: "Context operation accepted but not yet applied. Its actual result follows after all tool results and approvals are complete.".into(),
            error: None,
            data: json!({"action":args["action"],"applied":false,"tool_call_id":call.id}),
            status: "context_pending".into(),
        })
    }

    pub(in crate::host) async fn flush_context_tools(
        &self,
        run: &mut Run,
        control: &RunControl,
        sink: &super::EventSink,
    ) -> Result<()> {
        loop {
            if control.cancel.is_cancelled() {
                return Err("Run cancelled before context management.".into());
            }
            let Some(pending) = lock(&run.context_operations)?.pop_front() else {
                return Ok(());
            };
            let system = run
                .messages
                .first()
                .filter(|message| message["role"] == "system")
                .cloned();
            let result = self
                .manage_context(
                    ReductionTarget {
                        store: &run.store,
                        model: &run.model,
                        config: &run.config,
                        control,
                        run_id: &run.id,
                        current_task: true,
                        system: system
                            .as_ref()
                            .and_then(|message| message["content"].as_str())
                            .unwrap_or_default(),
                        execution_root: &run.execution_root,
                        keep_last_messages: None,
                        plugin_command: run.plugin_command.as_ref(),
                    },
                    &pending.operation,
                    sink,
                )
                .await;
            if control.cancel.is_cancelled() {
                return Err("Run cancelled during context management.".into());
            }
            let report = match result {
                Ok((_, report)) => report,
                Err(error) => {
                    json!({"success":false,"changed":false,"action":pending.operation.action,"message":error.to_string()})
                }
            };
            let success = report
                .get("success")
                .and_then(Value::as_bool)
                .unwrap_or(report["changed"] == true);
            // Persist the actual outcome separately; never rewrite rows included in a checkpoint.
            let message = json!({"role":"system",
                "content":format!("Context management result for tool call {}: {}", pending.call.id, report),
                "context_management_result":{"tool_call_id":pending.call.id,"report":report}});
            {
                let _gate = lock(&control.commit_gate)?;
                if control.cancel.is_cancelled() {
                    return Err("Run cancelled before recording context result.".into());
                }
                let mut store = lock(&run.store)?;
                store.append(
                    &run.session,
                    &format!("{}:context-result:{}", run.id, pending.call.id),
                    &[message],
                )?;
                run.messages = store.context_snapshot(&run.session)?.messages();
            }
            if let Some(system) = system {
                run.messages.insert(0, system);
            }
            let event = json!({"event":"tool_result","type":"tool_result","tool_name":pending.call.name,
                "tool_call_id":pending.call.id,"success":success,"status":if success {"success"} else {"error"},
                "output":report["message"],"error":if success {Value::Null} else {report["message"].clone()},"data":report});
            let root = run.root.clone();
            let session = run.session.clone();
            let id = run.id.clone();
            run.tool_activity(event, &|mut event| {
                event["project_root"] = json!(root);
                event["session_id"] = json!(session);
                event["run_id"] = json!(id);
                sink(event);
            });
        }
    }

    pub(super) async fn manage_context(
        &self,
        mut target: ReductionTarget<'_>,
        operation: &Operation,
        sink: &super::EventSink,
    ) -> Result<(Vec<Value>, Value)> {
        if operation.action == "compress" {
            target.keep_last_messages = Some(operation.keep);
            return self
                .reduce_context(
                    target,
                    compaction::CompactionKind::Compression,
                    operation.args["focus"].as_str().unwrap_or_default(),
                    sink,
                )
                .await;
        }
        let (snapshot, checkpoint) = {
            let _gate = lock(&target.control.commit_gate)?;
            if target.control.cancel.is_cancelled() {
                return Err("Context operation was cancelled.".into());
            }
            let store = lock(target.store)?;
            store.ensure_reduction_run(
                &target.control.session_id,
                target.current_task.then_some(target.run_id),
            )?;
            let snapshot = store.context_snapshot(&target.control.session_id)?;
            let checkpoint = store.checkpoint_context(&snapshot)?;
            (snapshot, checkpoint)
        };
        let checkpoint_id = checkpoint
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if operation.action == "checkpoint" {
            return Ok((
                snapshot.messages(),
                json!({"success":true,"changed":false,"action":"checkpoint",
                "message":"Verified context checkpoint created; original transcript and active view retained.","checkpoint_id":checkpoint_id,"checkpoint":checkpoint}),
            ));
        }
        let guard = || {
            let gate = lock(&target.control.commit_gate)?;
            if target.control.cancel.is_cancelled() {
                return Err("Context operation was cancelled before commit.".into());
            }
            Ok(gate)
        };
        let current = if operation.action == "restore" {
            let saved = lock(target.store)?.load_context_checkpoint(
                &target.control.session_id,
                operation.args["checkpoint_id"].as_str().unwrap_or_default(),
            )?;
            lock(target.store)?.restore_context_checked(
                &snapshot,
                &saved,
                &format!("{}:restore:{}", target.run_id, snapshot.source.revision),
                target.current_task.then_some(target.run_id),
                guard,
            )?
        } else {
            let summary = match operation.action.as_str() {
                "truncate_history" => {
                    "Older context was explicitly omitted from this managed view.".into()
                }
                "summarize_history" => operation.args["summary"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                "summarize_game_context" => game_summary(target.execution_root, &operation.args)?,
                _ => unreachable!(),
            };
            let Some(prepared) =
                compaction::prepare_manual(&snapshot, &checkpoint, operation.keep, &summary)?
            else {
                return Ok((
                    snapshot.messages(),
                    json!({"success":true,"changed":false,"action":operation.action,
                    "message":"The active history already fits the requested complete-message window.","checkpoint_id":checkpoint_id,"checkpoint":checkpoint}),
                ));
            };
            lock(target.store)?.segment_context_checked(
                &snapshot,
                &checkpoint,
                &prepared,
                &format!(
                    "{}:manual-context:{}",
                    target.run_id, snapshot.source.revision
                ),
                target.current_task.then_some(target.run_id),
                guard,
            )?
        };
        let report = json!({"success":true,"changed":true,"action":operation.action,
            "message":"Managed context updated; every original transcript row remains stored.",
            "checkpoint_id":checkpoint_id,"checkpoint":checkpoint,"restored_checkpoint_id":operation.args["checkpoint_id"],
            "usage_before":compaction::count_messages(&snapshot.messages()),"usage_after":compaction::count_messages(&current.messages())});
        Ok((current.messages(), report))
    }
}

fn game_summary(root: &Path, args: &Value) -> Result<String> {
    let read = |key: &str| -> Result<Option<String>> {
        let Some(path) = args[key].as_str().filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let path = reverie_platform::workspace_path(root, path)?;
        if std::fs::metadata(&path)?.len() > 1_048_576 {
            return Err("Game context source exceeds the 1 MiB workspace read limit.".into());
        }
        Ok(Some(std::fs::read_to_string(path)?))
    };
    let mut parts = vec!["Game Context Summary:".to_owned()];
    if let Some(gdd) = read("gdd_path")? {
        parts.push("GDD:".into());
        parts.extend(
            gdd.lines()
                .map(str::trim)
                .filter(|line| {
                    line.starts_with("# ")
                        || line.to_ascii_lowercase().starts_with("genre")
                        || line.to_ascii_lowercase().starts_with("engine")
                })
                .take(5)
                .map(|line| format!("- {}", line.strip_prefix("# ").unwrap_or(line))),
        );
    }
    if let Some(tasks) = read("task_list_path")? {
        let tasks: Value = serde_json::from_str(&tasks)?;
        let items = tasks["tasks"]
            .as_array()
            .ok_or("Game task list requires a tasks array.")?;
        parts.push(format!(
            "Task Progress: Total {}, In Progress {}, Completed {}",
            items.len(),
            items
                .iter()
                .filter(|task| task["state"] == "IN_PROGRESS")
                .count(),
            items
                .iter()
                .filter(|task| task["state"] == "COMPLETED")
                .count()
        ));
    }
    if let Some(assets) = read("asset_manifest_path")? {
        let assets: Value = serde_json::from_str(&assets)?;
        let assets = match &assets["assets"] {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            Value::Object(groups) => groups
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .collect(),
            _ => return Err("Game asset manifest requires assets groups or an array.".into()),
        };
        let mut counts = BTreeMap::new();
        for asset in assets.iter().filter(|asset| asset.is_object()) {
            let kind = asset["type"]
                .as_str()
                .filter(|kind| !kind.is_empty())
                .or_else(|| asset["category"].as_str())
                .unwrap_or("unknown");
            *counts.entry(kind).or_insert(0usize) += 1;
        }
        parts.push("Assets:".into());
        parts.extend(
            counts
                .iter()
                .take(8)
                .map(|(kind, count)| format!("- {kind}: {count}")),
        );
    }
    Ok(parts.join("\n"))
}

#[cfg(test)]
mod tests;
