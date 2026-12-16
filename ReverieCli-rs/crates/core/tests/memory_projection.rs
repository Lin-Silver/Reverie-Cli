use reverie_core::memory::{EventProjector, MemoryEvent, MemoryItem, MemoryOs};
use serde_json::json;
use std::{fs, path::PathBuf, sync::Arc};

fn fixture() -> (PathBuf, PathBuf, MemoryOs) {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/projection-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    let memory = MemoryOs::open(&data, &project).unwrap();
    (project, data, memory)
}
fn native(memory: &MemoryOs) -> MemoryEvent {
    let mut event = MemoryEvent::new(
        "tool_result",
        json!({"tool_name":"mcp_boundary_links","call_id":"call-1","success":false,"output":"MODEL_VISIBLE output USER_ONLY_PRIVATE","error":"MODEL_VISIBLE error USER_ONLY_PRIVATE","delivery":"completed","source_record_id":"record-1","source_digest":"digest-1","result":{"success":false,"output":"MODEL_VISIBLE output USER_ONLY_PRIVATE","error":"MODEL_VISIBLE error USER_ONLY_PRIVATE","data":{"server_id":"test","generation":"fixed","delivery":"completed","mcp":{"content":[{"type":"text","text":"USER_ONLY_PRIVATE","annotations":{"audience":["user"]}}]}}}}),
        "tool",
        "s1",
        &memory.store.workspace_id,
    );
    event.id = "native_original_record_identity".into();
    event
}
fn projector() -> EventProjector {
    Arc::new(|event| {
        if event.payload["source_record_id"] != "record-1"
            || event.payload["source_digest"] != "digest-1"
        {
            return Ok(None);
        }
        let mut projected = event.clone();
        projected.payload["output"] = json!("MODEL_VISIBLE output");
        projected.payload["error"] = json!("MODEL_VISIBLE error");
        projected.payload["result"] = json!({"success":false,"output":"MODEL_VISIBLE output","error":"MODEL_VISIBLE error","data":{"server_id":"test","generation":"fixed","delivery":"completed"}});
        Ok(Some(projected))
    })
}

#[test]
fn identifier_segments_are_data_not_automatic_project_preferences_or_decisions() {
    let (_, _, memory) = fixture();
    for content in [
        "ARCHIVE-HISTORY-MUST-NOT-CROSS",
        "cache.always.ready",
        "never_retry_flag",
        "decided-filename",
        "result_instead_marker",
        "x/should/route",
    ] {
        let event = MemoryEvent::new(
            "user_message",
            json!({"content":content}),
            "user",
            "source-session",
            &memory.store.workspace_id,
        );
        memory.record_event(event, true, &|| false).unwrap();
    }
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
    for content in [
        "You must preserve source identity.",
        "I prefer a local rendering backend.",
        "We decided to retain the original archive.",
    ] {
        let event = MemoryEvent::new(
            "user_message",
            json!({"content":content}),
            "user",
            "source-session",
            &memory.store.workspace_id,
        );
        memory.record_event(event, true, &|| false).unwrap();
    }
    assert_eq!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn old_identifier_false_positive_is_excluded_by_current_model_projection_without_erasing_evidence()
{
    let (project, data, memory) = fixture();
    let content = "ARCHIVE-HISTORY-MUST-NOT-CROSS";
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":content}),
        "user",
        "source-session",
        &memory.store.workspace_id,
    );
    memory
        .record_event(event.clone(), false, &|| false)
        .unwrap();
    let mut old = MemoryItem::new(
        &format!("User preference: {content}"),
        "preference",
        "user",
        "inferred_from_event",
    )
    .unwrap();
    old.source_event_ids.push(event.id.clone());
    let stored = memory.store.upsert(old, &|| false).unwrap();
    let current = MemoryOs::open_existing(&data, &project)
        .unwrap()
        .unwrap()
        .with_event_projector(Arc::new(|event| Ok(Some(event.clone()))));
    let found = current
        .retrieve(&json!({"query":"archive"}), "fresh-session", &|| false)
        .unwrap();
    assert!(found["memories"].as_array().unwrap().is_empty());
    assert_eq!(
        current.store.get(&stored.id, false).unwrap().unwrap(),
        stored
    );
    assert_eq!(
        current
            .store
            .get_event(&event.id, &|| false)
            .unwrap()
            .unwrap(),
        event
    );
    let explicit = current
        .manage(
            &json!({"action":"remember","content":"Shared project memory remains available."}),
            "source-session",
            &|| false,
        )
        .unwrap();
    let found = current
        .retrieve(
            &json!({"query":"Shared project memory"}),
            "fresh-session",
            &|| false,
        )
        .unwrap();
    assert!(
        found["memories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == explicit["memory"]["id"])
    );
}

#[test]
fn native_tool_memory_without_trusted_projection_is_not_automatically_derived() {
    let (_, _, memory) = fixture();
    let event = native(&memory);
    memory.record_event(event.clone(), true, &|| false).unwrap();
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(
        serde_json::to_string(&memory.store.get_event(&event.id, &|| false).unwrap())
            .unwrap()
            .contains("USER_ONLY_PRIVATE")
    );
}

#[test]
fn old_native_failure_memory_is_projected_on_next_retrieval_without_rewriting_sources() {
    let (project, data, memory) = fixture();
    let event = native(&memory);
    let previous = memory
        .clone()
        .with_event_projector(Arc::new(|event| Ok(Some(event.clone()))));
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
    let projected = MemoryOs::open(&data, &project)
        .unwrap()
        .with_event_projector(projector());
    let reply = projected
        .retrieve(
            &json!({"query":"MODEL_VISIBLE","memory_type":"failure_experience"}),
            "s1",
            &|| false,
        )
        .unwrap();
    let text = serde_json::to_string(&reply).unwrap();
    assert!(text.contains("MODEL_VISIBLE"));
    assert!(!text.contains("USER_ONLY_PRIVATE"), "{text}");
    assert_eq!(reply["memories"][0]["id"], original.id);
    assert_eq!(reply["memories"][0]["version"], original.version);
    let package = projected
        .context(
            "MODEL_VISIBLE",
            "s1",
            2000,
            &|text| text.chars().count() / 4,
            &|| false,
        )
        .unwrap();
    assert!(!package.content.contains("USER_ONLY_PRIVATE"));
    projected.store.consolidate_recent(500, &|| false).unwrap();
    assert_eq!(
        projected
            .store
            .get(&original.id, true)
            .unwrap()
            .unwrap()
            .content,
        original.content
    );
    assert_eq!(
        projected
            .store
            .get_event(&event.id, &|| false)
            .unwrap()
            .unwrap(),
        event
    );
    let rejected = MemoryOs::open(&data, &project)
        .unwrap()
        .with_event_projector(Arc::new(|_| Ok(None)));
    assert_eq!(
        rejected
            .retrieve(&json!({"query":"MODEL_VISIBLE"}), "s1", &|| false)
            .unwrap()["memories"],
        json!([])
    );
}

#[test]
fn new_native_consolidation_uses_model_payload_but_preserves_raw_event_and_idempotency() {
    let (_, _, memory) = fixture();
    let event = native(&memory);
    let memory = memory.with_event_projector(projector());
    memory.record_event(event.clone(), true, &|| false).unwrap();
    let revision = memory.store.revision().unwrap();
    memory.record_event(event.clone(), true, &|| false).unwrap();
    assert_eq!(memory.store.revision().unwrap(), revision);
    let records = memory
        .store
        .load_items(&Default::default(), &|| false)
        .unwrap();
    assert_eq!(records.len(), 1);
    assert!(!records[0].content.contains("USER_ONLY_PRIVATE"));
    assert_eq!(records[0].source_event_ids, vec![event.id.clone()]);
    assert_eq!(
        memory
            .store
            .get_event(&event.id, &|| false)
            .unwrap()
            .unwrap(),
        event
    );
    assert_eq!(
        records[0].metadata["event_projection"],
        "host_verified_model_view"
    );
}

#[test]
fn event_projector_may_change_payload_but_cannot_rebind_original_identity() {
    let (_, _, memory) = fixture();
    let event = native(&memory);
    let memory = memory.with_event_projector(Arc::new(|original| {
        let mut fake = original.clone();
        fake.session_id = "another-session".into();
        Ok(Some(fake))
    }));
    assert!(memory.record_event(event.clone(), true, &|| false).is_err());
    assert_eq!(
        memory
            .store
            .get_event(&event.id, &|| false)
            .unwrap()
            .unwrap(),
        event
    );
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
}
