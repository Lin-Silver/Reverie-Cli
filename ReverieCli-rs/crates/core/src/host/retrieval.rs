//! Context-specific adapters. The host owns approval, configuration and lifetime.
use crate::{
    Result, lsp,
    memory::{HistorySnapshot, MemoryIndexer, MemoryOs},
};
use serde_json::{Value, json};
use std::path::Path;
use tokio_util::sync::CancellationToken;

/// project/data/session are supplied by the fixed Host run, never by tool arguments.
pub(super) fn merge_project_memory(
    details: &mut Value,
    arguments: &Value,
    memory: &MemoryOs,
    session: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let kind = arguments["query_type"]
        .as_str()
        .ok_or("Context query_type is required.")?;
    if !["task", "explore", "memory"].contains(&kind) {
        return Ok(());
    }
    let include = match arguments.get("include_memory") {
        None => true,
        Some(value) => value.as_bool().ok_or("include_memory must be boolean.")?,
    };
    if kind != "memory" && !include {
        details["memories"] = json!([]);
        details["memory"] = json!({"status":"not_requested"});
        return Ok(());
    }
    let query = arguments["query"]
        .as_str()
        .ok_or("Context query text is required.")?;
    let limit = if kind == "memory" {
        arguments.get("limit").cloned().unwrap_or_else(|| json!(20))
    } else {
        json!(4)
    };
    let result = memory.retrieve(&json!({"query":query,"limit":limit}), session, &|| {
        cancel.is_cancelled()
    })?;
    details["memories"] = result["memories"].clone();
    details["memory"] = json!({"status":if result["memories"].as_array().is_some_and(|items|items.is_empty()) {"empty"}else{"ready"},
        "revision":result["revision"],"workspace_id":memory.store.workspace_id,
        "project_root":memory.store.project_root,"source":"project_memory_os"});
    if kind == "memory" {
        details["query_type"] = json!(kind);
        details["query"] = json!(query);
        details["backend"] = json!("memory_os");
    } else {
        details["components"]["memory"] = json!(true);
        if let Some(unavailable) = details["unavailable_components"].as_array_mut() {
            unavailable.retain(|component| component != "memory");
        }
    }
    Ok(())
}

/// A separate fallback lane: include_history continues to mean Git history.
pub(super) fn merge_session_memory(
    details: &mut Value,
    arguments: &Value,
    memory: &MemoryOs,
    index: &MemoryIndexer,
    snapshots: &[HistorySnapshot],
    session: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    if cancel.is_cancelled() {
        return Err("Session memory lookup cancelled before execution.".into());
    }
    if arguments["query_type"] != "memory" {
        return Ok(());
    }
    let memories = details["memories"]
        .as_array()
        .ok_or("Project MemoryOS must be queried before the session fallback.")?;
    if !memories.is_empty() {
        return Ok(());
    }
    let result = memory.query_session_history(arguments, session, index, snapshots, &|| {
        cancel.is_cancelled()
    })?;
    details["session_history"] = result;
    details["backend"] = json!("session_memory_indexer");
    details["memory"]["fallback"] = json!("session_history");
    Ok(())
}

pub(super) fn lsp_request(arguments: &Value) -> Result<lsp::Query> {
    let query = arguments["query"]
        .as_str()
        .ok_or("Context query text is required.")?;
    let action = arguments
        .get("lsp_action")
        .cloned()
        .unwrap_or_else(|| json!("workspace_symbols"));
    let action: lsp::Action = serde_json::from_value(action)?;
    fn position(arguments: &Value, field: &str) -> Result<u32> {
        match arguments.get(field) {
            None => Ok(0),
            Some(value) => value
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| format!("LSP {field} must be a nonnegative 32-bit integer.").into()),
        }
    }
    let limit = match arguments.get("limit") {
        None => 20,
        Some(value) => value
            .as_u64()
            .filter(|value| (1..=200).contains(value))
            .ok_or("LSP limit must be an integer from 1 to 200.")? as usize,
    };
    let server_id = arguments
        .get("server_id")
        .map(|value| {
            value
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .ok_or("LSP server_id must be a nonempty string.")
        })
        .transpose()?;
    Ok(lsp::Query {
        action,
        query: query.to_owned(),
        line: position(arguments, "line")?,
        character: position(arguments, "character")?,
        limit,
        server_id,
    })
}

/// This function never discovers, trusts, installs or starts an unapproved server.
pub(super) async fn query_lsp(
    runtime: &lsp::LspRuntime,
    project: &Path,
    arguments: &Value,
    cancel: &CancellationToken,
) -> Result<Value> {
    let request = lsp_request(arguments)?;
    if cancel.is_cancelled() {
        return Err("Context LSP lookup cancelled before execution.".into());
    }
    let mut result = runtime.query(project, request, cancel).await?;
    result["query_type"] = json!("lsp");
    result["query"] = arguments["query"].clone();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_fallback_preserves_the_memory_lane_and_never_uses_the_git_history_flag() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let data = root.path().join("data");
        let memory = MemoryOs::open(&data, &project).unwrap();
        let index = MemoryIndexer::new(&data, &project).unwrap();
        let sources = vec![index.snapshot(
            "old-session",
            1,
            "2026-12-05T00:00:00Z",
            vec![json!({"role":"user","content":"An amber ferry reached the archive."})],
        )];
        let cancel = CancellationToken::new();
        let arguments = json!({"query_type":"memory","query":"amber ferry","include_history":false,"max_tokens":3000});
        let mut details = json!({});
        merge_project_memory(&mut details, &arguments, &memory, "current", &cancel).unwrap();
        merge_session_memory(
            &mut details,
            &arguments,
            &memory,
            &index,
            &sources,
            "current",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["backend"], "session_memory_indexer");
        assert_eq!(details["memories"], json!([]));
        assert_eq!(
            details["session_history"]["fragments"][0]["source_kind"],
            "session_history"
        );
        assert!(details["history"].is_null());
        assert!(!index.database_path.exists());
        memory
            .manage(
                &json!({"action":"remember","content":"An amber ferry durable decision."}),
                "current",
                &|| false,
            )
            .unwrap();
        let mut details = json!({});
        merge_project_memory(&mut details, &arguments, &memory, "current", &cancel).unwrap();
        merge_session_memory(
            &mut details,
            &arguments,
            &memory,
            &index,
            &sources,
            "current",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["backend"], "memory_os");
        assert!(details["session_history"].is_null());
        cancel.cancel();
        assert!(
            merge_session_memory(
                &mut details,
                &arguments,
                &memory,
                &index,
                &sources,
                "current",
                &cancel
            )
            .is_err()
        );
    }

    #[test]
    fn codebase_memory_is_scoped_versioned_flagged_and_fits_the_final_output_budget() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let memory = MemoryOs::open(&root.path().join("data"), &project).unwrap();
        let saved = memory.manage(&json!({"action":"remember","content":"Keep the journal source identity.","memory_type":"instruction"}),"s1",&||false).unwrap();
        let cancel = CancellationToken::new();
        let mut details = json!({"query_type":"task","components":{"memory":false},"unavailable_components":["memory","history"],"evidence":[]});
        merge_project_memory(
            &mut details,
            &json!({"query_type":"task","query":"journal","include_memory":false}),
            &memory,
            "s1",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["memory"]["status"], "not_requested");
        merge_project_memory(
            &mut details,
            &json!({"query_type":"task","query":"journal"}),
            &memory,
            "s1",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["memories"][0]["id"], saved["memory"]["id"]);
        assert_eq!(details["memories"][0]["version"], 1);
        assert_eq!(details["memory"]["workspace_id"], memory.store.workspace_id);
        assert_eq!(details["components"]["memory"], true);
        assert_eq!(details["unavailable_components"], json!(["history"]));
        let bounded = reverie_context::bounded_output(details, 500).unwrap();
        assert!(bounded.output.chars().count() / 4 <= 500);
        assert_eq!(
            serde_json::from_str::<Value>(&bounded.output).unwrap()["budget_scope"],
            "complete_output"
        );
        let mut details = json!({});
        merge_project_memory(
            &mut details,
            &json!({"query_type":"memory","query":"journal"}),
            &memory,
            "s1",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["backend"], "memory_os");
        memory
            .manage(
                &json!({"action":"delete","memory_id":saved["memory"]["id"]}),
                "s1",
                &|| false,
            )
            .unwrap();
        merge_project_memory(
            &mut details,
            &json!({"query_type":"memory","query":"journal"}),
            &memory,
            "s1",
            &cancel,
        )
        .unwrap();
        assert_eq!(details["memory"]["status"], "empty");
        cancel.cancel();
        assert!(
            merge_project_memory(
                &mut details,
                &json!({"query_type":"memory","query":"journal"}),
                &memory,
                "s1",
                &cancel
            )
            .is_err()
        );
    }

    #[test]
    fn frozen_actions_positions_and_limits_are_mapped_without_changing_trust() {
        for action in [
            "workspace_symbols",
            "document_symbols",
            "definitions",
            "diagnostics",
            "status",
        ] {
            let arguments = json!({"query":"源码😀.rs","lsp_action":action,"line":2,"character":7,"limit":16,"server_id":"manual:fixture"});
            let request = lsp_request(&arguments).unwrap();
            assert_eq!(serde_json::to_value(request.action).unwrap(), action);
            assert_eq!(request.query, "源码😀.rs");
            assert_eq!(request.line, 2);
            assert_eq!(request.character, 7);
            assert_eq!(request.limit, 16);
            assert_eq!(request.server_id.as_deref(), Some("manual:fixture"));
        }
        let defaults = lsp_request(&json!({"query":"Ship"})).unwrap();
        assert_eq!(defaults.action, lsp::Action::WorkspaceSymbols);
        assert_eq!(
            (defaults.line, defaults.character, defaults.limit),
            (0, 0, 20)
        );
    }

    #[test]
    fn invalid_lsp_fields_are_rejected_instead_of_silently_defaulted() {
        for field in ["line", "character"] {
            for invalid in [json!(-1), json!(1.5), json!(4294967296u64), json!("2")] {
                let mut arguments = json!({"query":"logic.rs"});
                arguments[field] = invalid;
                assert!(lsp_request(&arguments).is_err());
            }
        }
        for limit in [json!(0), json!(201), json!(-1), json!("20")] {
            assert!(lsp_request(&json!({"query":"Ship","limit":limit})).is_err());
        }
        assert!(lsp_request(&json!({"query":"Ship","lsp_action":"references"})).is_err());
        assert!(lsp_request(&json!({"query":"Ship","server_id":""})).is_err());
        assert!(lsp_request(&json!({"query":null})).is_err());
    }

    #[tokio::test]
    async fn status_and_unavailable_queries_are_honest_and_cancel_does_not_start_servers() {
        let project = tempfile::tempdir().unwrap();
        let runtime = lsp::LspRuntime::new();
        let cancel = CancellationToken::new();
        let status = query_lsp(
            &runtime,
            project.path(),
            &json!({"query":"","lsp_action":"status"}),
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(status["query_type"], "lsp");
        assert_eq!(status["source"], "lsp");
        assert_eq!(status["available"], false);
        assert_eq!(status["position_encoding"], "utf-16");
        assert!(
            query_lsp(&runtime, project.path(), &json!({"query":"Ship"}), &cancel)
                .await
                .is_err()
        );
        cancel.cancel();
        assert!(
            query_lsp(
                &runtime,
                project.path(),
                &json!({"query":"","lsp_action":"status"}),
                &cancel
            )
            .await
            .is_err()
        );
        assert_eq!(
            runtime.status(project.path()).unwrap()["servers"],
            json!([])
        );
        runtime.close().await;
    }
}
