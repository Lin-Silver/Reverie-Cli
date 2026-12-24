use reverie_core::memory::{MemoryEvent, MemoryOs};
use serde_json::json;
use std::fs;

fn fixture() -> (
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    MemoryOs,
) {
    let directory = std::path::PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/memoryos-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = directory.join("project");
    let data = directory.join("data");
    fs::create_dir_all(&project).unwrap();
    let memory = MemoryOs::open(&data, &project).unwrap();
    (directory, project, data, memory)
}

#[test]
fn actual_events_are_consolidated_once_with_original_evidence_and_owner() {
    let (_, _, _, memory) = fixture();
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"I prefer Vulkan for rendering."}),
        "user",
        "s1",
        &memory.store.workspace_id,
    );
    memory.record_event(event.clone(), true, &|| false).unwrap();
    let revision = memory.store.revision().unwrap();
    memory.record_event(event.clone(), true, &|| false).unwrap();
    assert_eq!(memory.store.revision().unwrap(), revision);
    let records = memory
        .store
        .load_items(&Default::default(), &|| false)
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].source_event_ids, vec![event.id]);
    assert_eq!(records[0].provenance, "inferred_from_event");
    assert_eq!(
        records[0].metadata["workspace_id"],
        memory.store.workspace_id
    );
}

#[test]
fn facade_tools_correct_delete_and_refresh_the_next_context_after_restart() {
    let (_, project, data, memory) = fixture();
    let saved = memory
        .manage(
            &json!({"action":"remember","content":"Use Vulkan.","memory_type":"preference"}),
            "s1",
            &|| false,
        )
        .unwrap();
    let original = saved["memory"]["id"].as_str().unwrap();
    assert_eq!(saved["searchable_immediately"], true);
    let count = |text: &str| text.chars().count() / 4;
    let before = memory
        .context("renderer", "s1", 2000, &count, &|| false)
        .unwrap();
    assert!(before.content.contains("Use Vulkan."));
    let changed = memory
        .manage(
            &json!({"action":"correct","memory_id":original,"content":"Use Direct3D 12."}),
            "s1",
            &|| false,
        )
        .unwrap();
    let replacement = changed["memory"]["id"].as_str().unwrap();
    assert_eq!(changed["memory"]["version"], 2);
    let after = memory
        .context("renderer", "s1", 2000, &count, &|| false)
        .unwrap();
    assert!(after.content.contains("Use Direct3D 12."));
    assert!(!after.content.contains("Use Vulkan."));
    memory
        .manage(
            &json!({"action":"delete","memory_id":replacement}),
            "s1",
            &|| false,
        )
        .unwrap();
    drop(memory);
    let restarted = MemoryOs::open(&data, &project).unwrap();
    assert!(
        restarted
            .context("renderer", "s2", 2000, &count, &|| false)
            .unwrap()
            .records
            .is_empty()
    );
    let events = restarted.store.events_tail(20, &|| false).unwrap();
    for kind in ["memory_remembered", "memory_corrected", "memory_deleted"] {
        assert!(events.iter().any(|event| event.event_type == kind));
    }
}

#[test]
fn scoped_recall_and_extractive_answer_keep_versions_sources_and_secret_redaction() {
    let (_, _, _, memory) = fixture();
    memory
        .manage(
            &json!({"action":"remember","content":"Private renderer decision.","scope":"session"}),
            "s1",
            &|| false,
        )
        .unwrap();
    let other = memory
        .retrieve(&json!({"query":"renderer"}), "s2", &|| false)
        .unwrap();
    assert_eq!(other["memories"], json!([]));
    let saved = memory.manage(&json!({"action":"remember","content":"Renderer api_key=synthetic-secret-12345; use Vulkan."}), "s1", &|| false).unwrap();
    assert!(!saved.to_string().contains("synthetic-secret-12345"));
    let answer = memory
        .retrieve(
            &json!({"action":"answer","query":"renderer"}),
            "s2",
            &|| false,
        )
        .unwrap();
    assert_eq!(answer["grounded"], true);
    assert!(
        answer["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|source| source["version"].as_u64().unwrap() > 0)
    );
    assert!(
        memory
            .retrieve(
                &json!({"query":"renderer","min_confidence":2}),
                "s1",
                &|| false
            )
            .is_err()
    );
}

#[test]
fn cancellation_does_not_commit_a_facade_tool_or_unowned_event() {
    let (_, _, _, memory) = fixture();
    let initial = memory.store.revision().unwrap();
    assert!(
        memory
            .manage(
                &json!({"action":"remember","content":"Do not save."}),
                "s1",
                &|| true
            )
            .is_err()
    );
    assert_eq!(memory.store.revision().unwrap(), initial);
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"I prefer foreign data."}),
        "user",
        "s1",
        "foreign",
    );
    assert!(memory.record_event(event, true, &|| false).is_err());
    assert!(memory.store.events_tail(20, &|| false).unwrap().is_empty());
    assert!(
        memory
            .manage(&json!({"action":"unknown"}), "s1", &|| false)
            .is_err()
    );
}

#[test]
fn session_private_records_cannot_be_corrected_or_deleted_from_another_session() {
    let (_, _, _, memory) = fixture();
    let record = memory
        .manage(
            &json!({"action":"remember","content":"Private statement.","scope":"session"}),
            "s1",
            &|| false,
        )
        .unwrap();
    let id = &record["memory"]["id"];
    for arguments in [
        json!({"action":"correct","memory_id":id,"content":"Forged replacement."}),
        json!({"action":"delete","memory_id":id}),
    ] {
        assert!(memory.manage(&arguments, "s2", &|| false).is_err());
    }
    assert_eq!(
        memory
            .store
            .get(id.as_str().unwrap(), true)
            .unwrap()
            .unwrap()
            .content,
        "Private statement."
    );
}

#[test]
fn structured_secrets_in_real_tool_event_payload_are_redacted_recursively() {
    let (_, _, _, memory) = fixture();
    let event = MemoryEvent::new(
        "tool_result",
        json!({"name":"fixture","success":false,
        "arguments":{"api_key":"STRUCTURED_SECRET_12345"},
        "result":{"headers":{"Authorization":"Bearer STRUCTURED_SECRET_67890"},"password":"STRUCTURED_PASSWORD_12345"}}),
        "tool",
        "s1",
        &memory.store.workspace_id,
    );
    memory.record_event(event, false, &|| false).unwrap();
    let bytes = serde_json::to_string(&memory.store.events_tail(10, &|| false).unwrap()).unwrap();
    assert!(!bytes.contains("STRUCTURED_SECRET"));
    assert!(!bytes.contains("STRUCTURED_PASSWORD"));
}

#[test]
fn frozen_polarity_conflicts_are_reported_without_a_shared_explicit_topic() {
    let (_, _, _, memory) = fixture();
    memory.manage(&json!({"action":"remember","content":"Use Vulkan backend.","memory_type":"preference"}),"s1",&||false).unwrap();
    let other = memory.manage(&json!({"action":"remember","content":"Avoid Vulkan backend.","memory_type":"instruction"}),"s1",&||false).unwrap();
    assert_eq!(other["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn durable_event_identity_can_be_read_back_before_retrying_recorded_time() {
    let (_, project, data, memory) = fixture();
    let mut event = MemoryEvent::new(
        "user_message",
        json!({"content":"I prefer native tests.",
        "timestamp_source":"event_recorded_at","source_timestamp":null}),
        "user",
        "s1",
        &memory.store.workspace_id,
    );
    event.id = "user:owner:s1:immutable-message-id".into();
    memory.record_event(event.clone(), true, &|| false).unwrap();
    drop(memory);
    let memory = MemoryOs::open(&data, &project).unwrap();
    assert_eq!(
        memory.store.get_event(&event.id, &|| false).unwrap(),
        Some(event.clone())
    );
    let before = memory.store.revision().unwrap();
    memory
        .record_event(
            memory
                .store
                .get_event(&event.id, &|| false)
                .unwrap()
                .unwrap(),
            true,
            &|| false,
        )
        .unwrap();
    assert_eq!(memory.store.revision().unwrap(), before);
    assert!(
        memory
            .store
            .get_event("absent", &|| false)
            .unwrap()
            .is_none()
    );
    assert!(memory.store.get_event(&event.id, &|| true).is_err());
}

#[test]
fn frozen_empty_defaults_and_access_observation_do_not_change_memory_revision() {
    let (_, _, _, memory) = fixture();
    let saved = memory
        .manage(
            &json!({"action":"remember","content":"Use Vulkan renderer.","scope":"",
        "memory_type":"","source":"","provenance":""}),
            "s1",
            &|| false,
        )
        .unwrap();
    let id = saved["memory"]["id"].as_str().unwrap();
    let revision = memory.store.revision().unwrap();
    memory
        .retrieve(&json!({"query":"Vulkan"}), "s1", &|| false)
        .unwrap();
    let record = memory.store.get(id, false).unwrap().unwrap();
    assert_eq!(record.access_count, 1);
    assert!(!record.last_accessed_at.is_empty());
    assert_eq!(memory.store.revision().unwrap(), revision);
}

#[test]
fn undelivered_cancelled_pending_and_unknown_tool_results_remain_raw_facts() {
    let (_, _, _, memory) = fixture();
    for (status, delivery) in [
        ("failed", "not_started"),
        ("pending_approval", "completed"),
        ("approval_delivering", "completed"),
        ("cancelled", "completed"),
        ("failed", "unknown"),
    ] {
        let event = MemoryEvent::new(
            "tool_result",
            json!({"tool_name":"command_exec","success":false,
            "error":"No confirmed execution result.","status":status,"delivery":delivery}),
            "tool",
            "s1",
            &memory.store.workspace_id,
        );
        memory.record_event(event, true, &|| false).unwrap();
    }
    assert_eq!(memory.store.events_tail(20, &|| false).unwrap().len(), 5);
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn nested_tool_delivery_cannot_be_reinterpreted_as_an_executed_failure() {
    let (_, _, _, memory) = fixture();
    for result in [
        json!({"success":false,"status":"error","error":"Unconfirmed.","data":{"delivery":"unknown"}}),
        json!({"success":false,"status":"cancelled","error":"Stopped."}),
        json!({"success":false,"status":"pending_approval","data":{"delivery":"not_started"}}),
    ] {
        let event = MemoryEvent::new(
            "tool_result",
            json!({"name":"command_exec","result":result}),
            "tool",
            "s1",
            &memory.store.workspace_id,
        );
        memory.record_event(event, true, &|| false).unwrap();
    }
    assert_eq!(memory.store.events_tail(20, &|| false).unwrap().len(), 3);
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn open_existing_never_initializes_a_missing_or_concurrently_removed_store() {
    let (directory, project, data, memory) = fixture();
    let absent = directory.join("absent-data");
    assert!(
        MemoryOs::open_existing(&absent, &project)
            .unwrap()
            .is_none()
    );
    assert!(!absent.exists());
    let expected = memory
        .manage(
            &json!({"action":"remember","content":"Existing durable record."}),
            "s1",
            &|| false,
        )
        .unwrap();
    let existing = MemoryOs::open_existing(&data, &project).unwrap().unwrap();
    assert!(
        existing
            .store
            .get(expected["memory"]["id"].as_str().unwrap(), false)
            .unwrap()
            .is_some()
    );
    let database = memory.store.database_path.clone();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(database.parent().unwrap().join(".rust-3.0.lock"))
        .unwrap();
    lock.lock().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        sender
            .send(MemoryOs::open_existing(&data, &project).map(|store| store.is_none()))
            .unwrap();
    });
    assert!(matches!(
        receiver.recv_timeout(std::time::Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    fs::remove_file(&database).unwrap();
    drop(lock);
    assert!(
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap()
    );
    thread.join().unwrap();
    assert!(!database.exists());
}

#[test]
fn memory_initialization_and_existing_only_lock_waits_can_be_cancelled() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use std::time::Duration;
    let (root, project, data, memory) = fixture();
    let before = fs::read(&memory.store.database_path).unwrap();
    let missing = root.join("cancelled-before-create");
    assert!(MemoryOs::open_with_cancel(&missing, &project, &|| true).is_err());
    assert!(!missing.exists());
    for existing_only in [false, true] {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(data.join("memory/.rust-3.0.lock"))
            .unwrap();
        lock.lock().unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancelled.clone();
        let worker_data = data.clone();
        let worker_project = project.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let check = || {
                let _ = started_tx.send(());
                worker_cancel.load(Ordering::SeqCst)
            };
            let result = if existing_only {
                MemoryOs::open_existing_with_cancel(&worker_data, &worker_project, &check)
                    .map(|_| ())
            } else {
                MemoryOs::open_with_cancel(&worker_data, &worker_project, &check).map(|_| ())
            };
            done_tx.send(result).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        cancelled.store(true, Ordering::SeqCst);
        let stopped = done_rx.recv_timeout(Duration::from_secs(1));
        drop(lock);
        worker.join().unwrap();
        assert!(
            stopped
                .expect("Stop must finish while initialization lock remains held")
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert_eq!(before, fs::read(&memory.store.database_path).unwrap());
    }
}
