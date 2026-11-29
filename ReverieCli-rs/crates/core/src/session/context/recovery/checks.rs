use super::*;
use crate::session::context::tests::{fixture, ready};
use std::cell::Cell;

fn checkpoint_id(checkpoint: &ContextCheckpoint) -> &str {
    checkpoint.path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn restore_keeps_original_rows_and_current_configuration_across_restart() {
    let (directory, mut store, id) = fixture();
    let (original, checkpoint, prepared) = ready(&store, &id, CompactionKind::Compression);
    store
        .segment_context(&original, &checkpoint, &prepared, "compact-before-restore")
        .unwrap();
    store
        .append(
            &id,
            "later-originals",
            &[json!({"role":"user","content":"Later 原文\r\n😀"})],
        )
        .unwrap();
    let revision = store.context_snapshot(&id).unwrap().source.revision;
    store
        .update_metadata(
            &id,
            Map::from_iter([("runtime_config".into(), json!({"model":"current-model"}))]),
            revision,
        )
        .unwrap();
    store.rename(&id, "Current name").unwrap();
    let before = store.context_snapshot(&id).unwrap();
    let restored = store
        .restore_context(&before, &checkpoint, "restore-original")
        .unwrap();
    assert_eq!(restored.messages(), original.messages());
    assert_eq!(&restored.records[..before.records.len()], &before.records);
    assert_eq!(
        restored.source.message_count,
        before.source.message_count + 1
    );
    assert_eq!(restored.source.revision, before.source.revision + 1);
    assert_eq!(
        restored.metadata["runtime_config"],
        before.metadata["runtime_config"]
    );
    assert_eq!(restored.metadata["task_id"], before.metadata["task_id"]);
    assert_eq!(restored.conversation.name, "Current name");
    assert_eq!(store.history(&id).unwrap(), original.messages());
    let next = json!({"role":"user","content":"Next 原文\n😀","attachments":[{"path":"a b.png"}]});
    store
        .append(&id, "after-restore", std::slice::from_ref(&next))
        .unwrap();
    let mut expected = original.messages();
    expected.push(next);
    drop(store);
    let reopened = SessionStore::open(directory.path(), directory.path()).unwrap();
    assert_eq!(reopened.history(&id).unwrap(), expected);
    assert_eq!(reopened.context_snapshot(&id).unwrap().messages(), expected);
    assert_eq!(
        reopened
            .load_context_checkpoint(&id, checkpoint_id(&checkpoint))
            .unwrap(),
        checkpoint
    );
}

#[test]
fn restore_compacted_and_restored_checkpoints_preserves_the_exact_active_order() {
    let (_directory, mut store, id) = fixture();
    let (original, original_checkpoint, prepared) = ready(&store, &id, CompactionKind::Compression);
    let compacted = store
        .segment_context(&original, &original_checkpoint, &prepared, "compact-target")
        .unwrap();
    let checkpoint = store.checkpoint_context(&compacted).unwrap();
    assert!(
        compacted
            .active
            .windows(2)
            .any(|pair| pair[0].sequence > pair[1].sequence)
    );
    store
        .append(
            &id,
            "after-compact",
            &[json!({"role":"assistant","content":"Later"})],
        )
        .unwrap();
    let before = store.context_snapshot(&id).unwrap();
    let restored = store
        .restore_context(&before, &checkpoint, "restore-compacted")
        .unwrap();
    assert_eq!(restored.messages(), compacted.messages());
    assert_eq!(store.history(&id).unwrap(), compacted.messages());
    let restored_checkpoint = store.checkpoint_context(&restored).unwrap();
    store
        .restore_context(&restored, &original_checkpoint, "restore-original-again")
        .unwrap();
    let current = store.context_snapshot(&id).unwrap();
    let nested = store
        .restore_context(&current, &restored_checkpoint, "restore-restored")
        .unwrap();
    assert_eq!(nested.messages(), compacted.messages());
    assert_eq!(store.history(&id).unwrap(), compacted.messages());
}

#[test]
fn restore_retry_is_idempotent_and_conflicting_event_identity_is_rejected() {
    let (_directory, mut store, id) = fixture();
    let target = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&target).unwrap();
    store
        .append(
            &id,
            "new-message",
            &[json!({"role":"assistant","content":"Later"})],
        )
        .unwrap();
    let before = store.context_snapshot(&id).unwrap();
    let restored = store
        .restore_context(&before, &checkpoint, "restore-once")
        .unwrap();
    assert_eq!(
        store
            .restore_context(&before, &checkpoint, "restore-once")
            .unwrap()
            .source,
        restored.source
    );
    let another = store.checkpoint_context(&restored).unwrap();
    assert!(
        store
            .restore_context(&before, &another, "restore-once")
            .is_err()
    );
    assert_eq!(store.context_snapshot(&id).unwrap().source, restored.source);
}

#[test]
fn checkpoint_lookup_accepts_only_the_matching_managed_filename() {
    let (_directory, store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    assert_eq!(
        store
            .load_context_checkpoint(&id, checkpoint_id(&checkpoint))
            .unwrap(),
        checkpoint
    );
    for invalid in [
        "",
        ".",
        "..",
        "../checkpoint.json",
        "..\\checkpoint.json",
        "C:\\checkpoint.json",
        "/checkpoint.json",
    ] {
        assert!(
            store.load_context_checkpoint(&id, invalid).is_err(),
            "{invalid}"
        );
    }
    assert!(
        store
            .load_context_checkpoint("another-session", checkpoint_id(&checkpoint))
            .is_err()
    );
}

#[test]
fn damaged_checkpoint_documents_never_change_the_active_context() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let original = fs::read(&checkpoint.path).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    let mut damaged = Vec::new();
    let mut schema = value.clone();
    schema["schema_version"] = json!(99);
    damaged.push(schema);
    let mut source = value.clone();
    source["source"]["sha256"] = json!("0".repeat(64));
    damaged.push(source);
    let mut owner = value.clone();
    owner["conversation"]["id"] = json!("other-session");
    damaged.push(owner);
    let mut count = value.clone();
    count["conversation"]["message_count"] = json!(0);
    damaged.push(count);
    let mut payload = value.clone();
    payload["records"][0]["payload"] = json!("{\"role\":\"user\",\"content\":\"Changed\"}");
    damaged.push(payload);
    let mut sequence = value;
    sequence["records"][0]["sequence"] = json!(1);
    damaged.push(sequence);
    for (index, bad) in damaged.iter().enumerate() {
        fs::write(&checkpoint.path, serde_json::to_vec(bad).unwrap()).unwrap();
        assert!(
            store
                .load_context_checkpoint(&id, checkpoint_id(&checkpoint))
                .is_err()
        );
        assert!(
            store
                .restore_context(&snapshot, &checkpoint, &format!("damaged-{index}"))
                .is_err()
        );
        assert_eq!(store.context_snapshot(&id).unwrap().source, snapshot.source);
    }
    fs::write(&checkpoint.path, b"{\"schema_version\":").unwrap();
    assert!(
        store
            .load_context_checkpoint(&id, checkpoint_id(&checkpoint))
            .is_err()
    );
    fs::write(&checkpoint.path, original).unwrap();
    store
        .restore_context(&snapshot, &checkpoint, "valid-after-damage")
        .unwrap();
}

#[test]
fn restore_rejects_changed_receipts_and_missing_checkpoint_files() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let mut changed = checkpoint.clone();
    changed.sha256 = "0".repeat(64);
    assert!(
        store
            .restore_context(&snapshot, &changed, "changed-hash")
            .is_err()
    );
    changed = checkpoint.clone();
    changed.path = checkpoint.path.with_file_name("outside.json");
    assert!(
        store
            .restore_context(&snapshot, &changed, "changed-path")
            .is_err()
    );
    fs::remove_file(&checkpoint.path).unwrap();
    assert!(
        store
            .restore_context(&snapshot, &checkpoint, "missing-file")
            .is_err()
    );
    assert_eq!(store.context_snapshot(&id).unwrap().source, snapshot.source);
}

#[test]
fn restore_rejects_a_stale_source_changed_by_another_connection() {
    let (directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let mut other = SessionStore::open(directory.path(), directory.path()).unwrap();
    other
        .append(
            &id,
            "concurrent-message",
            &[json!({"role":"assistant","content":"Concurrent"})],
        )
        .unwrap();
    let current = other.context_snapshot(&id).unwrap();
    let error = store
        .restore_context(&snapshot, &checkpoint, "stale-restore")
        .unwrap_err();
    assert!(error.to_string().contains("revision conflict"));
    assert_eq!(store.context_snapshot(&id).unwrap().source, current.source);
}

#[test]
fn restore_rejects_checkpoint_rows_that_no_longer_match_the_original_transcript() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let payload = "{\"role\":\"system\",\"content\":\"Changed stored original\"}";
    store
        .db
        .execute(
            "UPDATE messages SET payload=?,digest=? WHERE session_id=? AND sequence=0",
            params![payload, digest(payload), id],
        )
        .unwrap();
    let current = store.context_snapshot(&id).unwrap();
    assert!(
        store
            .restore_context(&current, &checkpoint, "mismatched-originals")
            .unwrap_err()
            .to_string()
            .contains("immutable transcript")
    );
    assert_eq!(store.context_snapshot(&id).unwrap().source, current.source);
}

#[test]
fn restore_commit_denial_rolls_back_rows_projection_revision_and_event() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let called = Cell::new(false);
    let error = store
        .restore_context_checked(
            &snapshot,
            &checkpoint,
            "denied-restore",
            None,
            || -> Result<()> {
                called.set(true);
                Err("Cancelled before COMMIT.".into())
            },
        )
        .unwrap_err();
    assert!(called.get());
    assert!(error.to_string().contains("Cancelled before COMMIT"));
    assert_eq!(store.context_snapshot(&id).unwrap().source, snapshot.source);
    assert_eq!(store.history(&id).unwrap(), snapshot.messages());
    assert!(
        !store
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_events WHERE id='denied-restore')",
                [],
                |row| row.get::<_, bool>(0)
            )
            .unwrap()
    );
}

#[test]
fn restore_holds_commit_permission_until_its_transaction_is_visible() {
    struct Permission<'a>(&'a Connection, &'a Cell<bool>);
    impl Drop for Permission<'_> {
        fn drop(&mut self) {
            self.1.set(self.0.query_row("SELECT EXISTS(SELECT 1 FROM conversation_events WHERE id='guarded-restore')", [], |row| row.get::<_,bool>(0)).unwrap());
        }
    }
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let reader = Connection::open(&store.database_path).unwrap();
    let observed = Cell::new(false);
    store
        .restore_context_checked(&snapshot, &checkpoint, "guarded-restore", None, || {
            Ok(Permission(&reader, &observed))
        })
        .unwrap();
    assert!(observed.get());
}

#[test]
fn restore_rechecks_nonterminal_runs_and_allows_only_its_own_run() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
    store
        .register_run(
            &id,
            "own-restore-run",
            &snapshot.metadata["runtime_config"],
            snapshot.source.revision,
            &root,
            &json!({"prompt":"Restore"}),
        )
        .unwrap();
    for state in [
        "queued",
        "running",
        "stopping",
        "waiting_pause",
        "paused",
        "waiting_user",
        "verifying",
        "waiting_incorporation",
    ] {
        store
            .db
            .execute(
                "UPDATE task_runs SET state=? WHERE id='own-restore-run'",
                [state],
            )
            .unwrap();
        assert!(
            store
                .restore_context(&snapshot, &checkpoint, "blocked-restore")
                .is_err()
        );
        assert_eq!(store.context_snapshot(&id).unwrap().source, snapshot.source);
    }
    store
        .restore_context_checked(
            &snapshot,
            &checkpoint,
            "own-restore",
            Some("own-restore-run"),
            || Ok(()),
        )
        .unwrap();
}

#[test]
fn restore_sql_failure_rolls_back_the_entire_boundary() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    store.db.execute_batch("CREATE TRIGGER reject_restore BEFORE INSERT ON conversation_events WHEN new.id='sql-failure-restore' BEGIN SELECT RAISE(ABORT,'fixture event failure'); END;").unwrap();
    assert!(
        store
            .restore_context(&snapshot, &checkpoint, "sql-failure-restore")
            .is_err()
    );
    assert_eq!(store.context_snapshot(&id).unwrap().source, snapshot.source);
    assert_eq!(store.history(&id).unwrap(), snapshot.messages());
}

#[test]
fn corrupted_restore_projection_cannot_select_different_messages() {
    let (_directory, mut store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let restored = store
        .restore_context(&snapshot, &checkpoint, "projection-restore")
        .unwrap();
    let mut metadata = restored.metadata;
    metadata[PROJECTION_KEY]["prefix_sequences"] = json!([1]);
    store
        .db
        .execute(
            "UPDATE conversations SET metadata=? WHERE id=?",
            params![serde_json::to_string(&metadata).unwrap(), id],
        )
        .unwrap();
    assert!(store.history(&id).is_err());
    assert!(store.context_snapshot(&id).is_err());
}

#[cfg(unix)]
#[test]
fn checkpoint_lookup_rejects_a_symlink() {
    let (_directory, store, id) = fixture();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    let moved = checkpoint.path.with_extension("saved");
    fs::rename(&checkpoint.path, &moved).unwrap();
    std::os::unix::fs::symlink(moved, &checkpoint.path).unwrap();
    assert!(
        store
            .load_context_checkpoint(&id, checkpoint_id(&checkpoint))
            .is_err()
    );
}
