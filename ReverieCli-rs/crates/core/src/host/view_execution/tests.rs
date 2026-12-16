use super::*;
use crate::views::RegisterView;
use std::{fs, path::Path};

#[test]
fn view_schema_literal_reference_keyword_names_remain_data() {
    let schema = json!({
        "type":"object",
        "properties":{
            "$ref":{"type":"string"},
            "$dynamicRef":{"type":"integer"},
            "$recursiveRef":{"type":"boolean"}
        },
        "required":["$ref"]
    });
    validate_input(
        &schema,
        &json!({"$ref":"literal","$dynamicRef":3,"$recursiveRef":true}),
    )
    .unwrap();
    assert!(validate_input(&schema, &json!({"$ref":7})).is_err());
    assert_eq!(
        validate_input(
            &json!({
                "type":"object",
                "properties":{"$ref":{"$ref":"https://example.invalid/schema"}}
            }),
            &json!({"$ref":"literal"})
        )
        .err()
        .unwrap()
        .to_string(),
        "Tool schema must not reference external documents."
    );
    for name in ["$ref", "$dynamicRef", "$recursiveRef"] {
        let invalid = json!({"type":"object","properties":{(name):17}});
        assert_eq!(
            validate_input(&invalid, &json!({}))
                .err()
                .unwrap()
                .to_string(),
            "Tool input schema is not available for offline validation.",
            "An invalid schema value beneath the literal name {name} is a compilation error."
        );
    }
}

#[tokio::test]
async fn current_view_context_is_transient_private_and_refreshed_on_each_request() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    {
        let mut kernel = lock(&host.kernel).unwrap();
        kernel
            .session_store()
            .unwrap()
            .append(
                &session,
                "reference",
                &[json!({"role":"tool","content":format!("view_id={view}, revision=1")})],
            )
            .unwrap();
    }
    let pending = host
        .begin_prompt(
            &json!({"sessionId":session,"prompt":"Continue from the current view","noIndex":true}),
        )
        .unwrap();
    let store = ViewStore::new(&pending.run.root, &pending.run.data).unwrap();
    store
        .write_state(
            &session,
            &view,
            None,
            &json!({"private":"NEVER_IN_MODEL"}),
            Some(0),
        )
        .unwrap();
    let before = lock(&pending.run.store)
        .unwrap()
        .export_transcript(&session)
        .unwrap()["transcript_records"]
        .clone();
    let messages = vec![json!({"role":"user","content":"Original transient request"})];
    for summary in ["first selection", "corrected selection"] {
        store
            .write_model_context(&session, &view, None, summary, "component")
            .unwrap();
        let projected = host
            .refresh_view_context(&pending.run, &pending.control, messages.clone())
            .await
            .unwrap();
        assert_eq!(projected.len(), 2);
        assert_eq!(projected[1]["role"], "user");
        assert!(projected[1]["content"].as_str().unwrap().contains(summary));
        let encoded = serde_json::to_string(&projected).unwrap();
        assert!(!encoded.contains("NEVER_IN_MODEL"));
        assert!(!encoded.contains("Private HTML"));
        if summary.starts_with("corrected") {
            assert!(!encoded.contains("first selection"));
        }
    }
    assert_eq!(
        lock(&pending.run.store)
            .unwrap()
            .export_transcript(&session)
            .unwrap()["transcript_records"],
        before
    );
}

fn fixture(security: Value) -> (tempfile::TempDir, KernelHost, String, String) {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let kernel =
        crate::Kernel::with_app_root(project.clone(), directory.path().join("app")).unwrap();
    crate::config::atomic_json(&kernel.config.path, &json!({"auto_index":false,
        "models":[{"model":"fixture","profile_id":"fixture","provider":"openai-chat","base_url":"http://127.0.0.1:1/v1"}],
        "active_model_source":"standard","active_model_index":0,"security":security})).unwrap();
    let host = KernelHost::new(kernel);
    let run = host
        .prepare(
            &json!({"prompt":"Original user content","noIndex":true}),
            "origin-run".into(),
            None,
        )
        .unwrap();
    fs::write(
        project.join("table.html"),
        "<html><body>Private HTML 😀</body></html>",
    )
    .unwrap();
    fs::write(project.join("source.txt"), "original bytes\r\n").unwrap();
    let store = ViewStore::new(&run.root, &run.data).unwrap();
    let identity = store
        .identity(&run.session, &run.id, &run.id, "render")
        .unwrap();
    let view = store
        .register(RegisterView {
            artifact_path: Path::new("table.html"),
            execution_root: &run.execution_root,
            identity: &identity,
            title: "Table",
            summary: "Safe reference",
            replaces_view_id: None,
            callable_tools: &["file_ops".into(), "create_file".into(), "userInput".into()],
        })
        .unwrap();
    lock(&run.store)
        .unwrap()
        .finish_run(&run.session, &run.id, "completed", &json!({}))
        .unwrap();
    (directory, host, run.session, view.view_id)
}

fn payload(session: &str, view: &str, call: &str, tool: &str, arguments: Value) -> Value {
    json!({"sessionId":session,"viewId":view,"callId":call,"toolName":tool,"arguments":arguments,
        "runId":"untrusted-wire-run"})
}

async fn invoke(host: &KernelHost, payload: &Value) -> Value {
    let pending = host.begin_view_call(payload).unwrap();
    serde_json::to_value(
        host.complete_view_call(json!("callback"), pending, Arc::new(|_| {}))
            .await,
    )
    .unwrap()
}

#[tokio::test]
async fn callbacks_use_native_runs_preserve_raw_history_and_do_not_repeat_completed_calls() {
    let (directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let request = payload(
        &session,
        &view,
        "read-once",
        "file_ops",
        json!({"operation":"read","path":"source.txt"}),
    );
    let first = invoke(&host, &request).await;
    assert_eq!(first["type"], "view.tool_result", "{first}");
    assert_eq!(first["status"], "success", "{first}");
    assert!(first["output"].as_str().unwrap().contains("original bytes"));
    assert_ne!(first["run_id"], "untrusted-wire-run");
    fs::write(
        directory.path().join("project/source.txt"),
        "changed externally",
    )
    .unwrap();
    let repeated = invoke(&host, &request).await;
    assert_eq!(repeated["duplicate"], true, "{repeated}");
    assert_eq!(repeated["output"], first["output"]);
    let mut kernel = lock(&host.kernel).unwrap();
    let raw = kernel
        .session_store()
        .unwrap()
        .export_transcript(&session)
        .unwrap();
    assert_eq!(raw["messages"].as_array().unwrap().len(), 1);
    assert_eq!(raw["messages"][0]["content"], "Original user content");
    assert_eq!(raw["tasks"].as_array().unwrap().len(), 3);
    assert!(
        raw["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|task| task["state"] == "completed")
    );
    let receipts = kernel
        .view_store()
        .unwrap()
        .call_receipts(&session, &view, 1)
        .unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["status"], "success");
}

#[tokio::test]
async fn callback_unknown_delivery_is_not_replayed() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let arguments = json!({"operation":"read","path":"source.txt"});
    {
        let kernel = lock(&host.kernel).unwrap();
        let store = kernel.view_store().unwrap();
        let identity = store
            .identity(&session, "interrupted-run", "turn", "call")
            .unwrap();
        assert!(matches!(
            store
                .begin_call(&identity, &view, 1, "uncertain", "file_ops", &arguments)
                .unwrap(),
            BeginCall::Execute(_)
        ));
    }
    let result = invoke(
        &host,
        &payload(&session, &view, "uncertain", "file_ops", arguments),
    )
    .await;
    assert_eq!(result["status"], "unknown", "{result}");
    assert_eq!(result["duplicate"], true);
    assert!(result["output"].is_null());
}

#[tokio::test]
async fn callback_full_access_cannot_override_explicit_read_only() {
    let (directory, host, session, view) =
        fixture(json!({"permission_level":"read_only","permission_mode":"full_access"}));
    let result = invoke(
        &host,
        &payload(
            &session,
            &view,
            "blocked-write",
            "create_file",
            json!({"path":"forbidden.txt","content":"never"}),
        ),
    )
    .await;
    assert_eq!(result["status"], "error", "{result}");
    assert_eq!(result["data"]["delivery"], "not_started");
    assert!(!directory.path().join("project/forbidden.txt").exists());
    let kernel = lock(&host.kernel).unwrap();
    assert_eq!(
        kernel
            .view_store()
            .unwrap()
            .call_receipts(&session, &view, 1)
            .unwrap()[0]["status"],
        "error"
    );
}

#[tokio::test]
async fn strict_callback_stop_consumes_the_call_id_and_releases_the_real_approval() {
    let (directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"strict"}));
    let request = payload(
        &session,
        &view,
        "stop-once",
        "create_file",
        json!({"path":"stopped.txt","content":"never"}),
    );
    let pending = host.begin_view_call(&request).unwrap();
    let control = pending.pending.control.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let invoke = host.complete_view_call(
        json!(1),
        pending,
        Arc::new(move |event| {
            let _ = tx.send(event);
        }),
    );
    let stop = async {
        loop {
            let event = rx.recv().await.unwrap();
            if event["type"] == "approval.request" {
                control.request_cancel().unwrap();
                break;
            }
        }
    };
    let (reply, ()) =
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(invoke, stop) })
            .await
            .unwrap();
    let result = serde_json::to_value(reply).unwrap();
    assert_eq!(result["status"], "cancelled", "{result}");
    assert!(!directory.path().join("project/stopped.txt").exists());
    assert!(lock(&control.approvals).unwrap().is_empty());
    let duplicate = invoke_after_stop(&host, &request).await;
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["status"], "cancelled");
}

async fn invoke_after_stop(host: &KernelHost, request: &Value) -> Value {
    invoke(host, request).await
}

#[tokio::test]
async fn stopped_local_question_is_cancelled_and_its_call_id_is_consumed() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let request = payload(
        &session,
        &view,
        "local-stop",
        "userInput",
        json!({"question":"Choose explicitly","reason":"Test native cancellation","options":["A","B"]}),
    );
    let pending = host.begin_view_call(&request).unwrap();
    let control = pending.pending.control.clone();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let response = host.complete_view_call(
        json!("local-stop"),
        pending,
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    let stop = async {
        loop {
            if receiver.recv().await.unwrap()["type"] == "user.question" {
                control.request_cancel().unwrap();
                return;
            }
        }
    };
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(response, stop)
    })
    .await
    .unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    assert_eq!(reply["status"], "cancelled", "{reply}");
    assert!(lock(&control.questions).unwrap().is_empty());
    let original_run = reply["run_id"].clone();
    let repeated = invoke(&host, &request).await;
    assert_eq!(repeated["duplicate"], true);
    assert_eq!(repeated["status"], "cancelled");
    let raw = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .export_transcript(&session)
        .unwrap();
    let task = raw["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == original_run)
        .unwrap();
    assert_eq!(task["state"], "cancelled");
    assert_eq!(task["result"]["status"], "cancelled");
}

#[tokio::test]
async fn failed_durable_receipt_cannot_persist_a_completed_task_or_replay_the_question() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let data = lock(&host.kernel).unwrap().project_data_dir.clone();
    let request = payload(
        &session,
        &view,
        "settle-once",
        "userInput",
        json!({"question":"Choose explicitly","reason":"Test durable settlement","options":["A","B"]}),
    );
    let pending = host.begin_view_call(&request).unwrap();
    let run_id = pending.pending.run.id.clone();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let response = host.complete_view_call(
        json!("settle-once"),
        pending,
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    let answer = async {
        loop {
            let event = receiver.recv().await.unwrap();
            if event["type"] != "user.question" {
                continue;
            }
            let held = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(data.join("views/.store.lock"))
                .unwrap();
            held.lock().unwrap();
            host.resolve(
                &json!({"sessionId":session,"runId":run_id,
                "questionId":event["question_id"],"answer":"A"}),
                true,
            )
            .unwrap();
            return held;
        }
    };
    let (reply, held) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(response, answer)
    })
    .await
    .unwrap();
    assert_eq!(reply.kind, "error");
    let raw = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .export_transcript(&session)
        .unwrap();
    let task = raw["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == run_id)
        .unwrap();
    assert_eq!(task["state"], "failed", "{task}");
    assert_eq!(task["result"]["status"], "unknown");
    assert!(
        task["result"]["error"]
            .as_str()
            .unwrap()
            .contains("durable view receipt")
    );
    drop(held);
    let repeated = invoke(&host, &request).await;
    assert_eq!(repeated["duplicate"], true);
    assert_eq!(repeated["status"], "unknown");
}

#[tokio::test]
async fn shutdown_cancels_a_view_state_writer_while_the_store_lock_is_still_held() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let data = lock(&host.kernel).unwrap().project_data_dir.clone();
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("views/.store.lock"))
        .unwrap();
    held.lock().unwrap();
    let pending=host.begin_view_state("setViewState",&json!({"sessionId":session,"viewId":view,"baseRevision":0,"state":{"private":"never"}})).unwrap();
    let response = host.complete_view_state(json!("state"), pending);
    let stop = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        host.cancel_all();
    };
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(response, stop)
    })
    .await
    .unwrap();
    assert_eq!(reply.kind, "error");
    assert!(
        !data
            .join(format!("views/{session}/{view}/1-state.json"))
            .exists()
    );
    drop(held);
    assert!(
        lock(&host.kernel)
            .unwrap()
            .view_store()
            .unwrap()
            .read_state(&session, &view, None)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn shutdown_session_view_sync_reports_committed_transcript_without_claiming_rollback() {
    let (_directory, host, session, view) =
        fixture(json!({"permission_level":"full_control","permission_mode":"normal"}));
    let (data, revision) = {
        let mut kernel = lock(&host.kernel).unwrap();
        kernel
            .session_store()
            .unwrap()
            .append(
                &session,
                "reference",
                &[json!({"role":"tool","content":format!("view_id={view}, revision=1")})],
            )
            .unwrap();
        (
            kernel.project_data_dir.clone(),
            kernel
                .session_store()
                .unwrap()
                .page(&session, None, 1)
                .unwrap()
                .revision,
        )
    };
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("views/.store.lock"))
        .unwrap();
    held.lock().unwrap();
    let pending = host
        .begin_session_views(
            "rewindSession",
            &json!({"sessionId":session,"revision":revision,"messageCount":1,"confirmed":true}),
        )
        .unwrap();
    let response = host.complete_session_views(json!("rewind"), pending);
    let stop = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        host.cancel_all();
    };
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(response, stop)
    })
    .await
    .unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    assert_eq!(reply["type"], "error");
    assert!(reply.to_string().contains("already committed"), "{reply}");
    drop(held);
    let mut kernel = lock(&host.kernel).unwrap();
    assert_eq!(
        kernel
            .session_store()
            .unwrap()
            .page(&session, None, 1)
            .unwrap()
            .total,
        1
    );
}

use crate::schema_context_tests::schema_context_cases;

#[test]
fn schema_context_contract() {
    const MISMATCH: &str = "View tool arguments do not match the current tool schema.";

    schema_context_cases(
        |s, yes, no| {
            for instance in yes {
                assert!(validate_input(s, instance).is_ok());
            }
            for instance in no {
                assert_eq!(
                    validate_input(s, instance).err().unwrap().to_string(),
                    MISMATCH
                );
            }
        },
        |s| {
            assert_eq!(
                validate_input(s, &json!({})).err().unwrap().to_string(),
                "Tool schema must not reference external documents."
            )
        },
        |s| {
            assert_eq!(
                validate_input(s, &json!({})).err().unwrap().to_string(),
                "Tool input schema is not available for offline validation."
            )
        },
    );

    assert!(validate_input(&json!(true), &json!({})).is_ok());
    for arguments in [json!(null), json!([]), json!(7), json!("x"), json!(false)] {
        assert_eq!(
            validate_input(&json!(true), &arguments)
                .err()
                .unwrap()
                .to_string(),
            MISMATCH
        );
    }
    // Schema itself accepts 7; only the view's object gate rejects it.
    assert_eq!(
        validate_input(&json!({"type": "integer"}), &json!(7))
            .err()
            .unwrap()
            .to_string(),
        MISMATCH
    );

    // Diagnostic precedence: policy, then compilation, then argument/object gate.
    assert_eq!(
        validate_input(
            &json!({"$ref": "https://reference.invalid/schema", "type": "unknown"}),
            &json!([])
        )
        .err()
        .unwrap()
        .to_string(),
        "Tool schema must not reference external documents."
    );
    assert_eq!(
        validate_input(&json!({"type": "unknown"}), &json!([]))
            .err()
            .unwrap()
            .to_string(),
        "Tool input schema is not available for offline validation."
    );
}
