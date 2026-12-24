use super::*;
use crate::{Kernel, memory::MemoryItem};
use reverie_protocol::{Reply, Request};
use std::path::PathBuf;

fn fixture() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Arc<KernelHost>,
    PathBuf,
) {
    let project = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
    crate::config::atomic_json(&kernel.config.path, &json!({"mode":"reverie","auto_index":false,"security":{"permission_level":"full_control"}})).unwrap();
    let data = kernel.project_data_dir.clone();
    (project, app, Arc::new(KernelHost::new(kernel)), data)
}

async fn call(host: &KernelHost, action: &str, payload: Value) -> Reply {
    host.dispatch(
        Request {
            id: json!("management"),
            action: action.into(),
            payload,
        },
        Arc::new(|_| {}),
    )
    .await
}

fn item(store: &MemoryStore) -> MemoryItem {
    store
        .upsert(
            MemoryItem::new("  original\r\n😀  ", "fact", "user", "explicit_statement").unwrap(),
            &|| false,
        )
        .unwrap()
}

fn legacy(project: &std::path::Path, data: &std::path::Path) -> Vec<u8> {
    std::fs::create_dir_all(data.join("memory")).unwrap();
    let mut record =
        MemoryItem::new("  imported\r\n😀  ", "fact", "user", "explicit_statement").unwrap();
    record.metadata.insert(
        "workspace_id".into(),
        json!(crate::memory::identity(
            &crate::config::canonical_project(project).unwrap()
        )),
    );
    let bytes = serde_json::to_vec_pretty(&json!({"items":[record]})).unwrap();
    std::fs::write(data.join("memory/memory_items.json"), &bytes).unwrap();
    bytes
}

#[tokio::test]
async fn correction_and_deletion_are_real_cas_mutations_and_keep_stored_evidence() {
    let (project, _app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let original = item(&store);
    let revision = store.revision().unwrap();
    let corrected = call(&host, "correctMemory", json!({"projectRoot":project.path(),"operationId":"correct","memoryId":original.id,"expectedNativeRevision":revision,"content":"  replacement\r\n中😀  ","tags":["reviewed"],"confirmed":true})).await;
    assert_eq!(corrected.kind, "memory.mutation", "{corrected:?}");
    let replacement = &corrected.fields["memory"]["item"];
    assert_eq!(replacement["content"], "replacement\r\n中😀");
    let correction_event = store
        .get_event(
            replacement["source_event_ids"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .as_str()
                .unwrap(),
            &|| false,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        correction_event.payload["content"],
        "  replacement\r\n中😀  "
    );
    assert_eq!(
        store.get(&original.id, true).unwrap().unwrap().content,
        original.content
    );
    assert_eq!(
        store.get(&original.id, true).unwrap().unwrap().status,
        "superseded"
    );
    let next = corrected.fields["memory"]["native_revision"]
        .as_u64()
        .unwrap();
    assert_eq!(next, revision + 1);
    let replacement_id = replacement["id"].as_str().unwrap();
    let stale = call(&host, "deleteMemory", json!({"projectRoot":project.path(),"operationId":"stale","memoryId":replacement_id,"expectedNativeRevision":revision,"confirmed":true})).await;
    assert_eq!(stale.kind, "error");
    assert!(
        stale.fields["error"]
            .as_str()
            .unwrap()
            .contains("revision conflict"),
        "{stale:?}"
    );
    assert_eq!(store.revision().unwrap(), next);
    let deleted = call(&host, "deleteMemory", json!({"projectRoot":project.path(),"operationId":"soft-delete","memoryId":replacement_id,"expectedNativeRevision":next,"confirmed":true})).await;
    assert_eq!(deleted.kind, "memory.mutation", "{deleted:?}");
    assert_eq!(deleted.fields["memory"]["deleted"], true);
    let next = deleted.fields["memory"]["native_revision"]
        .as_u64()
        .unwrap();
    assert_eq!(
        store.get(replacement_id, true).unwrap().unwrap().status,
        "deleted"
    );
    let hard = call(&host, "deleteMemory", json!({"projectRoot":project.path(),"operationId":"hard-delete","memoryId":replacement_id,"expectedNativeRevision":next,"hard":true,"confirmed":true})).await;
    assert_eq!(hard.kind, "memory.mutation", "{hard:?}");
    assert!(store.get(replacement_id, true).unwrap().is_none());
    let snapshot = store.management_snapshot(&|| false).unwrap();
    assert!(snapshot.retained_event_links.iter().any(|link| {
        serde_json::to_value(link)
            .unwrap()
            .to_string()
            .contains(replacement_id)
    }));
    assert!(
        snapshot
            .linked_events
            .values()
            .all(|event| event.actor == "user")
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn concurrent_user_corrections_with_the_same_revision_have_one_committed_winner() {
    let (project, _app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let record = item(&store);
    let revision = store.revision().unwrap();
    let first = json!({"projectRoot":project.path(),"operationId":"race-one","memoryId":record.id,"expectedNativeRevision":revision,"content":"  first\r\n😀  ","confirmed":true});
    let second = json!({"projectRoot":project.path(),"operationId":"race-two","memoryId":record.id,"expectedNativeRevision":revision,"content":"  second\r\n😀  ","confirmed":true});
    let (first, second) = tokio::join!(
        call(&host, "correctMemory", first),
        call(&host, "correctMemory", second)
    );
    assert_eq!(
        [&first, &second]
            .iter()
            .filter(|reply| reply.kind == "memory.mutation")
            .count(),
        1,
        "{first:?} {second:?}"
    );
    let rejected = [&first, &second]
        .into_iter()
        .find(|reply| reply.kind == "error")
        .unwrap();
    assert!(
        rejected.fields["error"]
            .as_str()
            .unwrap()
            .contains("revision conflict")
    );
    assert_eq!(store.revision().unwrap(), revision + 1);
    let snapshot = store.management_snapshot(&|| false).unwrap();
    assert_eq!(
        snapshot
            .native_items
            .iter()
            .filter(|item| item.status == "active")
            .count(),
        1
    );
    assert_eq!(
        store.get(&record.id, true).unwrap().unwrap().content,
        record.content
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn read_only_confirmation_and_unknown_fields_fail_before_changing_memory() {
    let (project, app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let record = item(&store);
    let revision = store.revision().unwrap();
    let payload = json!({"projectRoot":project.path(),"operationId":"guard","memoryId":record.id,"expectedNativeRevision":revision,"content":"new","confirmed":true});
    let config = data.join("config.json");
    crate::config::atomic_json(
        &config,
        &json!({"use_workspace_config":true,"mode":"reverie","security":{"permission_level":"read_only"}}),
    )
    .unwrap();
    let before = std::fs::read(data.join("memory/rust-3.0.sqlite3")).unwrap();
    let denied = call(&host, "correctMemory", payload.clone()).await;
    assert_eq!(denied.kind, "error");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{denied:?}"
    );
    crate::config::atomic_json(
        &config,
        &json!({"use_workspace_config":true,"mode":"reverie","security":{"permission_level":"full_control"}}),
    )
    .unwrap();
    let global = crate::config::ConfigStore::new(app.path()).path;
    assert_ne!(global, config);
    crate::config::atomic_json(
        &global,
        &json!({"security":{"permission_level":"read_only"}}),
    )
    .unwrap();
    let denied = call(&host, "correctMemory", payload.clone()).await;
    assert_eq!(denied.kind, "error");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{denied:?}"
    );
    crate::config::atomic_json(
        &global,
        &json!({"security":{"permission_level":"full_control"}}),
    )
    .unwrap();
    for security in [
        json!(true),
        json!({"permission_level":null}),
        json!({"permission_level":7}),
        json!({"permission_level":"unknown"}),
    ] {
        crate::config::atomic_json(&global, &json!({"security":security})).unwrap();
        let denied = call(&host, "correctMemory", payload.clone()).await;
        assert_eq!(denied.kind, "error", "{denied:?}");
        assert!(
            denied.fields["error"]
                .as_str()
                .unwrap()
                .contains("Invalid configured"),
            "{denied:?}"
        );
    }
    crate::config::atomic_json(
        &global,
        &json!({"security":{"permission_level":"full_control"}}),
    )
    .unwrap();
    let mut unconfirmed = payload.clone();
    unconfirmed["confirmed"] = json!(false);
    let denied = call(&host, "correctMemory", unconfirmed).await;
    assert_eq!(denied.kind, "error");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("confirmation"),
        "{denied:?}"
    );
    for (key, value) in [
        ("actor", json!("user")),
        ("force", json!(true)),
        ("assistantId", json!("aio")),
        ("backupPath", json!("foreign")),
    ] {
        let mut invalid = payload.clone();
        invalid[key] = value;
        let denied = call(&host, "correctMemory", invalid).await;
        assert_eq!(denied.kind, "error", "{denied:?}");
    }
    assert_eq!(store.revision().unwrap(), revision);
    assert_eq!(
        std::fs::read(data.join("memory/rust-3.0.sqlite3")).unwrap(),
        before
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn legacy_plan_is_read_only_and_import_is_digest_bound_with_fixed_original_backup() {
    let (project, _app, host, data) = fixture();
    let bytes = legacy(project.path(), &data);
    let plan = call(
        &host,
        "previewLegacyMemoryImport",
        json!({"projectRoot":project.path(),"operationId":"preview"}),
    )
    .await;
    assert_eq!(plan.kind, "memory.import-plan", "{plan:?}");
    assert_eq!(plan.fields["memory"]["native_available"], false);
    assert_eq!(plan.fields["memory"]["plan"]["can_import"], true);
    assert_eq!(plan.fields["memory"]["write_allowed"], true);
    assert!(plan.fields["memory"].get("write_denial").is_none());
    let digest = plan.fields["memory"]["plan"]["diagnostic"]["source_digest"]
        .as_str()
        .unwrap();
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    assert!(!data.join("memory/.rust-3.0.lock").exists());
    let invalid = call(&host, "importLegacyMemory", json!({"projectRoot":project.path(),"operationId":"stale-import","sourceDigest":"0".repeat(64),"confirmed":true})).await;
    assert_eq!(invalid.kind, "error");
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    let imported = call(&host, "importLegacyMemory", json!({"projectRoot":project.path(),"operationId":"import","sourceDigest":digest,"confirmed":true})).await;
    assert_eq!(imported.kind, "memory.mutation", "{imported:?}");
    assert_eq!(imported.fields["memory"]["receipt"]["imported"], 1);
    let backup = PathBuf::from(
        imported.fields["memory"]["receipt"]["backup"]["backup_path"]
            .as_str()
            .unwrap(),
    );
    assert_eq!(backup.parent(), Some(data.join("memory").as_path()));
    assert_eq!(std::fs::read(backup).unwrap(), bytes);
    assert_eq!(
        std::fs::read(data.join("memory/memory_items.json")).unwrap(),
        bytes
    );
    let store = MemoryStore::open_existing(&data, project.path())
        .unwrap()
        .unwrap();
    assert_eq!(
        store
            .management_snapshot(&|| false)
            .unwrap()
            .native_items
            .len(),
        1
    );
    let duplicate = call(&host, "importLegacyMemory", json!({"projectRoot":project.path(),"operationId":"repeat-import","sourceDigest":digest,"confirmed":true})).await;
    assert_eq!(duplicate.kind, "error");
    assert_eq!(
        store
            .management_snapshot(&|| false)
            .unwrap()
            .native_items
            .len(),
        1
    );
}

#[tokio::test]
async fn import_without_explicit_confirmation_or_write_permission_never_initializes_native_store() {
    let (project, _app, host, data) = fixture();
    let bytes = legacy(project.path(), &data);
    let plan =
        MemoryStore::legacy_import_dry_run_without_native_store(&data, project.path(), &|| false)
            .unwrap();
    let payload = json!({"projectRoot":project.path(),"operationId":"no-confirm","sourceDigest":plan.diagnostic.source_digest,"confirmed":false});
    let denied = call(&host, "importLegacyMemory", payload.clone()).await;
    assert_eq!(denied.kind, "error");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("confirmation"),
        "{denied:?}"
    );
    let config = lock(&host.kernel).unwrap().config.path.clone();
    crate::config::atomic_json(
        &config,
        &json!({"mode":"reverie","security":{"permission_level":"read_only"}}),
    )
    .unwrap();
    let preview = call(
        &host,
        "previewLegacyMemoryImport",
        json!({"projectRoot":project.path(),"operationId":"read-only-preview"}),
    )
    .await;
    assert_eq!(preview.kind, "memory.import-plan", "{preview:?}");
    let memory = &preview.fields["memory"];
    assert_eq!(memory["plan"]["can_import"], true);
    assert_eq!(
        memory["plan"]["diagnostic"]["source_digest"].as_str(),
        Some(plan.diagnostic.source_digest.as_str())
    );
    assert_eq!(memory["write_allowed"], false);
    assert_eq!(memory["write_denial"], "permission_or_settings");
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    assert!(!data.join("memory/.rust-3.0.lock").exists());
    let mut payload = payload;
    payload["confirmed"] = json!(true);
    let denied = call(&host, "importLegacyMemory", payload).await;
    assert_eq!(denied.kind, "error");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{denied:?}"
    );
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    assert_eq!(std::fs::read_dir(data.join("memory")).unwrap().count(), 1);
    assert_eq!(
        std::fs::read(data.join("memory/memory_items.json")).unwrap(),
        bytes
    );
}

#[tokio::test]
async fn pending_memory_mutation_uses_original_project_control_and_cancels_before_commit() {
    let (project, _app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let record = item(&store);
    let revision = store.revision().unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(data.join("memory/.rust-3.0.lock"))
        .unwrap();
    held.lock().unwrap();
    let worker = host.clone();
    let root = project.path().to_path_buf();
    let record_id = record.id.clone();
    let task = tokio::spawn(async move {
        call(&worker,"deleteMemory",json!({"projectRoot":root,"operationId":"held-delete","memoryId":record_id,"expectedNativeRevision":revision,"confirmed":true})).await
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if lock(&host.context_jobs)
                .unwrap()
                .contains_key("held-delete")
            {
                break;
            }
            assert!(
                !task.is_finished(),
                "valid mutation returned before registration"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(!task.is_finished());
    let foreign = tempfile::tempdir().unwrap();
    assert!(
        host.stop_context_job(&json!({"projectRoot":foreign.path(),"operationId":"held-delete"}))
            .is_err()
    );
    host.stop_context_job(&json!({"projectRoot":project.path(),"operationId":"held-delete"}))
        .unwrap();
    let result = task.await.unwrap();
    assert_eq!(result.kind, "error", "{result:?}");
    assert!(
        result.fields["error"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("cancel")
    );
    drop(held);
    assert_eq!(store.revision().unwrap(), revision);
    assert_eq!(
        store.get(&record.id, true).unwrap().unwrap().status,
        "active"
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn permission_revoked_during_native_open_prevents_the_pending_memory_write() {
    let (project, _app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let record = item(&store);
    let revision = store.revision().unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(data.join("memory/.rust-3.0.lock"))
        .unwrap();
    held.lock().unwrap();
    let worker = host.clone();
    let root = project.path().to_path_buf();
    let record_id = record.id.clone();
    let task = tokio::spawn(async move {
        call(&worker, "deleteMemory", json!({"projectRoot":root,"operationId":"permission-change","memoryId":record_id,"expectedNativeRevision":revision,"confirmed":true})).await
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if lock(&host.context_jobs)
                .unwrap()
                .contains_key("permission-change")
            {
                break;
            }
            assert!(
                !task.is_finished(),
                "valid mutation returned before registration"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(!task.is_finished());
    let config = lock(&host.kernel).unwrap().config.path.clone();
    crate::config::atomic_json(
        &config,
        &json!({"mode":"reverie","security":{"permission_level":"read_only"}}),
    )
    .unwrap();
    drop(held);
    let denied = task.await.unwrap();
    assert_eq!(denied.kind, "error", "{denied:?}");
    assert!(
        denied.fields["error"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{denied:?}"
    );
    assert_eq!(store.revision().unwrap(), revision);
    assert_eq!(
        store.get(&record.id, true).unwrap().unwrap().status,
        "active"
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn managed_correction_redacts_credentials_in_source_events_without_trimming_other_bytes() {
    let (project, _app, host, data) = fixture();
    let store = MemoryStore::open(&data, project.path()).unwrap();
    let record = item(&store);
    let revision = store.revision().unwrap();
    let content = "  api_key=MEMORY_MANAGEMENT_SYNTHETIC_CREDENTIAL\r\n中😀  ";
    let reply = call(&host, "correctMemory", json!({"projectRoot":project.path(),"operationId":"safe-correction","memoryId":record.id,"expectedNativeRevision":revision,"content":content,"confirmed":true})).await;
    assert_eq!(reply.kind, "memory.mutation", "{reply:?}");
    assert_eq!(
        reply.fields["memory"]["item"]["content"],
        "[REDACTED]\r\n中😀"
    );
    let snapshot = store.management_snapshot(&|| false).unwrap();
    let event = snapshot
        .linked_events
        .values()
        .find(|event| event.event_type == "memory_corrected")
        .unwrap();
    assert_eq!(event.payload["content"], "  [REDACTED]\r\n中😀  ");
    assert!(
        !serde_json::to_string(&snapshot)
            .unwrap()
            .contains("MEMORY_MANAGEMENT_SYNTHETIC_CREDENTIAL")
    );
}
