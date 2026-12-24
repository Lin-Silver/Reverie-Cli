use super::*;
use crate::recovery::{
    FilePermissions, FileSnapshot, MutationPreparation, OperationIdentity, capture,
};
use serde_json::Map;
use std::{fs, io::Write, path::PathBuf};

struct Fixture {
    _directory: tempfile::TempDir,
    app: PathBuf,
    root: PathBuf,
    sessions: SessionStore,
    id: String,
    checkpoint: String,
    run: Option<RecoveryRun>,
}

#[test]
fn mixed_recovery_result_is_reported_as_partial() {
    assert_eq!(
        journal_failure_status("recovery_required", true, true),
        "partial"
    );
    assert_eq!(
        journal_failure_status("recovery_required", true, false),
        "recovery_required"
    );
    assert_eq!(journal_failure_status("conflict", true, true), "conflict");
    assert_eq!(
        journal_failure_status("compensated", true, true),
        "compensated"
    );
}

#[test]
fn journal_failure_reports_partial_from_mixed_file_observations() {
    let mut fixture = fixture();
    fs::write(fixture.root.join("a.txt"), b"original-a").unwrap();
    fs::write(fixture.root.join("b.txt"), b"original-b").unwrap();
    let run = fixture.run.as_ref().unwrap();
    tracked_write(run, "call-a", "a.txt", b"changed-a");
    tracked_write(run, "call-b", "b.txt", b"changed-b");
    let store = run.store.clone();
    let owner = run.owner.clone();
    drop(fixture.run.take());

    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let roots = store.rollback_roots(&owner, &fixture.checkpoint).unwrap();
    let leases = store.exclusive_leases(&roots).unwrap();
    let plan = store
        .plan_rollback(
            &owner,
            &fixture.checkpoint,
            source.source.revision,
            &source.source.sha256,
            &leases,
        )
        .unwrap();
    let mut journal = store.prepare_rollback(plan, &leases).unwrap();
    assert_eq!(journal.plan.items[0].relative_path, Path::new("a.txt"));
    assert_eq!(journal.plan.items[1].relative_path, Path::new("b.txt"));

    // Model a durable mixed journal: a.txt's restoration receipt was written,
    // while b.txt remains pending. The files agree with those recorded states.
    fs::write(fixture.root.join("a.txt"), b"original-a").unwrap();
    journal.state = "recovery_required".into();
    journal.plan.items[0].state = "restored".into();
    let record = serde_json::to_string(&journal).unwrap();
    let checksum = crate::recovery::digest(record.as_bytes());
    let database = fixture.app.join(".reverie/recovery/recovery.sqlite3");
    let connection = Connection::open(database).unwrap();
    assert_eq!(
        connection
            .execute(
                "UPDATE rollback_journals SET state=?1,record=?2,sha256=?3 WHERE id=?4",
                params![journal.state, record, checksum, journal.id],
            )
            .unwrap(),
        1
    );
    drop(connection);

    let observer = RecoveryStore::open_read_only(&fixture.app).unwrap();
    let observation = observer.observe_journal(&owner, &journal.id).unwrap();
    assert_eq!(observation.items, ["target", "source"]);
    let result = journal_failure(
        &observer,
        &owner,
        &observation.journal,
        "tracked files require reconciliation",
    );
    assert_eq!(result["success"], false);
    assert_eq!(result["status"], "partial");
    assert_eq!(result["restored_files"], json!(["a.txt"]));
    assert_eq!(result["pending_paths"], json!(["b.txt"]));
}

#[test]
fn multi_file_mixed_rollback_reports_partial_and_completes_after_reconciliation() {
    let mut fixture = fixture();
    fs::write(fixture.root.join("a.txt"), b"original-a").unwrap();
    fs::write(fixture.root.join("b.txt"), b"original-b").unwrap();
    let run = fixture.run.as_ref().unwrap();
    tracked_write(run, "call-a", "a.txt", b"changed-a");
    tracked_write(run, "call-b", "b.txt", b"changed-b");
    let store = run.store.clone();
    let owner = run.owner.clone();
    drop(fixture.run.take());

    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let roots = store.rollback_roots(&owner, &fixture.checkpoint).unwrap();
    let leases = store.exclusive_leases(&roots).unwrap();
    let plan = store
        .plan_rollback(
            &owner,
            &fixture.checkpoint,
            source.source.revision,
            &source.source.sha256,
            &leases,
        )
        .unwrap();
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    assert_eq!(journal.plan.items.len(), 2);
    assert_eq!(journal.plan.items[0].relative_path, Path::new("a.txt"));
    assert_eq!(journal.plan.items[1].relative_path, Path::new("b.txt"));

    // Interrupt a real multi-file apply_files run after a.txt is durably restored
    // and just before b.txt enters restoring, leaving a true mixed journal.
    let database = fixture.app.join(".reverie/recovery/recovery.sqlite3");
    let connection = Connection::open(&database).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER abort_before_second_item_restore BEFORE UPDATE ON rollback_journals
             WHEN NEW.state='applying' AND json_extract(NEW.record, '$.plan.items[1].state')='restoring'
             BEGIN SELECT RAISE(ABORT, 'injected mid-rollback interruption before b.txt'); END;",
        )
        .unwrap();
    let interrupted = store.apply_files(&owner, &journal.id, &leases).unwrap_err();
    assert!(
        interrupted
            .to_string()
            .contains("injected mid-rollback interruption before b.txt")
    );
    connection
        .execute_batch("DROP TRIGGER abort_before_second_item_restore")
        .unwrap();
    drop(connection);
    drop(leases);
    drop(store);

    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"original-a");
    assert_eq!(fs::read(fixture.root.join("b.txt")).unwrap(), b"changed-b");

    // Introduce an external edit on the still-pending file and run the real rollback coordinator.
    fs::write(fixture.root.join("b.txt"), b"external-b").unwrap();
    let partial = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(partial["success"], false, "{partial}");
    assert_eq!(partial["status"], "partial", "{partial}");
    assert_eq!(partial["journal_id"], journal.id);
    assert_eq!(partial["restored_files"], json!(["a.txt"]));
    assert_eq!(partial["pending_paths"], json!(["b.txt"]));
    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"original-a");
    assert_eq!(fs::read(fixture.root.join("b.txt")).unwrap(), b"external-b");
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        source.source
    );

    let observer = RecoveryStore::open_read_only(&fixture.app).unwrap();
    let observation = observer.observe_journal(&owner, &journal.id).unwrap();
    assert_eq!(observation.journal.state, "recovery_required");
    assert_eq!(observation.items, ["target", "conflict"]);
    drop(observer);

    // Once the external conflict on b.txt is resolved back to its recorded source state,
    // re-running rollback resumes the same journal and completes both files and the session.
    fs::write(fixture.root.join("b.txt"), b"changed-b").unwrap();
    let completed = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(completed["success"], true, "{completed}");
    assert_eq!(completed["status"], "completed", "{completed}");
    assert_eq!(completed["journal_id"], journal.id);
    assert_eq!(completed["restored_files"], json!(["a.txt", "b.txt"]));
    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"original-a");
    assert_eq!(fs::read(fixture.root.join("b.txt")).unwrap(), b"original-b");
    assert_eq!(fixture.sessions.history(&fixture.id).unwrap().len(), 2);

    let observer = RecoveryStore::open_read_only(&fixture.app).unwrap();
    let journals = observer.journals(&owner).unwrap();
    assert_eq!(journals.len(), 1);
    assert_eq!(journals[0].state, "committed");
    assert!(
        observer
            .operations(&owner)
            .unwrap()
            .iter()
            .all(|operation| operation.state == "reverted")
    );
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let app = directory.path().join("app");
    let root = directory.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let mut sessions = SessionStore::open(&app.join("session"), &root).unwrap();
    let id = sessions
        .create(
            Some("native recovery"),
            Map::from_iter([
                ("runtime_config".into(), json!({"model":"kept"})),
                ("private_unrelated".into(), json!({"kept":true})),
            ]),
        )
        .unwrap()
        .id;
    sessions
        .append(
            &id,
            "before",
            &[
                json!({"role":"user","content":"before 中文😀\r\n"}),
                json!({"role":"assistant","content":"answer before"}),
            ],
        )
        .unwrap();
    let request = json!({"prompt":"after checkpoint","executionRoot":root});
    let run = RecoveryRun::prepare(&app, &sessions, &id, "run-1", &root, &request, false).unwrap();
    let checkpoint = run.checkpoint_id().to_owned();
    let request = run.request_with_checkpoint(&request).unwrap();
    let revision = sessions.context_snapshot(&id).unwrap().source.revision;
    sessions
        .register_run(
            &id,
            "run-1",
            &json!({"model":"kept"}),
            revision,
            root.to_str().unwrap(),
            &request,
        )
        .unwrap();
    sessions
        .append(
            &id,
            "after",
            &[
                json!({"role":"user","content":"after checkpoint"}),
                json!({"role":"assistant","content":"answer after"}),
            ],
        )
        .unwrap();
    run.bind(&sessions).unwrap();
    sessions
        .update_run(&id, "run-1", "completed", 1, None, None)
        .unwrap();
    Fixture {
        _directory: directory,
        app,
        root,
        sessions,
        id,
        checkpoint,
        run: Some(run),
    }
}

fn tracked_write(run: &RecoveryRun, call: &str, relative: &str, bytes: &[u8]) {
    let path = run.lease.root().join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let before = capture(&run.lease, Path::new(relative)).unwrap();
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    staged.write_all(bytes).unwrap();
    if path.exists() {
        staged
            .as_file()
            .set_permissions(path.metadata().unwrap().permissions())
            .unwrap();
    }
    staged.as_file().sync_all().unwrap();
    let after = FileSnapshot::present(
        bytes.to_vec(),
        FilePermissions::from_native(&staged.as_file().metadata().unwrap().permissions()),
    );
    let identity = OperationIdentity::new(
        run.owner.clone(),
        &run.run_id,
        call,
        &json!({"path":relative,"content_sha256":crate::recovery::digest(bytes)}),
    );
    let MutationPreparation::Prepared(guard) = run
        .store
        .begin_mutation(
            &run.lease,
            identity,
            Path::new(relative),
            before.clone(),
            after,
        )
        .unwrap()
    else {
        panic!("new operation expected");
    };
    guard.verify_before().unwrap();
    if before.bytes.is_some() {
        staged.persist(&path).unwrap();
    } else {
        staged.persist_noclobber(&path).unwrap();
    }
    guard
        .complete(capture(&run.lease, Path::new(relative)).unwrap())
        .unwrap();
}

fn recover(fixture: &mut Fixture, revision: Option<i64>) -> Value {
    let cancel = CancellationToken::new();
    rollback(
        &fixture.app,
        &mut fixture.sessions,
        RollbackRequest {
            session_id: &fixture.id,
            checkpoint_id: &fixture.checkpoint,
            expected_revision: revision,
            confirmed: true,
            writable: true,
            cancel: &cancel,
        },
    )
    .unwrap()
}

#[test]
fn prepared_reference_binds_only_after_the_actual_session_run_commit_and_resumes_once() {
    let mut fixture = fixture();
    let run = fixture.run.as_ref().unwrap();
    let (request, _) = run_request(&fixture.sessions, &fixture.id, "run-1")
        .unwrap()
        .unwrap();
    let before = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let resumed = RecoveryRun::prepare(
        &fixture.app,
        &fixture.sessions,
        &fixture.id,
        "run-1",
        &fixture.root,
        &request,
        true,
    )
    .unwrap();
    assert_eq!(resumed.checkpoint_id(), fixture.checkpoint);
    resumed.bind(&fixture.sessions).unwrap();
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        before.source
    );
    assert_eq!(run.store.checkpoints(&run.owner).unwrap().len(), 1);
    assert!(
        RecoveryRun::prepare(
            &fixture.app,
            &fixture.sessions,
            &fixture.id,
            "run-1",
            &fixture.root,
            &json!({}),
            true
        )
        .is_err()
    );
    let other_root = fixture.app.join("other-root");
    fs::create_dir_all(&other_root).unwrap();
    assert!(
        RecoveryRun::prepare(
            &fixture.app,
            &fixture.sessions,
            &fixture.id,
            "run-1",
            &other_root,
            &request,
            true
        )
        .is_err()
    );
    let mut invalidated = request.clone();
    invalidated["_native_recovery_invalidated"] = json!("old event");
    assert!(
        RecoveryRun::prepare(
            &fixture.app,
            &fixture.sessions,
            &fixture.id,
            "run-1",
            &fixture.root,
            &invalidated,
            true
        )
        .is_err()
    );
    drop(resumed);
    let pending = RecoveryRun::prepare(
        &fixture.app,
        &fixture.sessions,
        &fixture.id,
        "not-committed",
        &fixture.root,
        &json!({}),
        false,
    )
    .unwrap();
    assert!(pending.bind(&fixture.sessions).is_err());
    assert_eq!(pending.store.checkpoints(&pending.owner).unwrap().len(), 1);
    assert_eq!(
        snapshot(&pending.store, &fixture.sessions, &pending.owner).unwrap()["checkpoints"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        pending
            .store
            .exclusive_leases(std::slice::from_ref(&fixture.root))
            .is_err()
    );
    drop(pending);
    drop(fixture.run.take());
}

#[test]
fn public_projection_does_not_expose_backup_bytes_native_paths_or_private_records() {
    let fixture = fixture();
    let run = fixture.run.as_ref().unwrap();
    fs::write(
        fixture.root.join("a.bin"),
        b"SENSITIVE_NATIVE_BACKUP_CONTENT",
    )
    .unwrap();
    tracked_write(run, "write", "a.bin", &[0, 255, 13, 10]);
    let public = snapshot(&run.store, &fixture.sessions, &run.owner).unwrap();
    assert_eq!(public["summary"]["total_operations"], 1);
    assert_eq!(
        public["summary"]["operation_counts"]["file_modification"],
        1
    );
    assert_eq!(
        public["operations"][0]["file_operation"]["file_path"],
        "a.bin"
    );
    let encoded = public.to_string();
    for forbidden in [
        "SENSITIVE_NATIVE_BACKUP_CONTENT",
        "\"bytes\"",
        "\"before\"",
        "\"intended_after\"",
        "\"context\"",
        "recovery.sqlite3",
    ] {
        assert!(!encoded.contains(forbidden), "{forbidden}: {encoded}");
    }
    assert!(!encoded.contains(&serde_json::to_string(&run.owner.database).unwrap()));
    assert!(!encoded.contains(&serde_json::to_string(&run.lease.root()).unwrap()));
}

#[test]
fn complete_recovery_restores_binary_deletes_created_files_archives_and_is_idempotent() {
    let mut fixture = fixture();
    fs::write(fixture.root.join("binary.bin"), [0, 255, 13, 10, 128]).unwrap();
    let run = fixture.run.as_ref().unwrap();
    tracked_write(run, "edit-binary", "binary.bin", "after\r\n中文".as_bytes());
    tracked_write(run, "new-file", "nested/new.txt", b"new file");
    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    drop(fixture.run.take());
    let result = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(result["success"], true, "{result}");
    assert_eq!(result["status"], "completed");
    assert_eq!(result["restored_messages"].as_array().unwrap().len(), 2);
    assert_eq!(
        fs::read(fixture.root.join("binary.bin")).unwrap(),
        [0, 255, 13, 10, 128]
    );
    assert!(!fixture.root.join("nested/new.txt").exists());
    assert!(fixture.root.join("nested").is_dir());
    let after = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    assert_eq!(after.records, source.records[..2]);
    assert_eq!(
        after.metadata["runtime_config"],
        source.metadata["runtime_config"]
    );
    assert_eq!(
        after.metadata["private_unrelated"],
        source.metadata["private_unrelated"]
    );
    let repeated = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(repeated["success"], true, "{repeated}");
    assert_eq!(repeated["journal_id"], result["journal_id"]);
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        after.source
    );
    let db = read_session(&fixture.sessions).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM history_versions", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM conversation_events WHERE id LIKE 'disk-recovery-%'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn full_conflict_preflight_changes_no_file_or_session() {
    let mut fixture = fixture();
    fs::write(fixture.root.join("a.txt"), "a before").unwrap();
    fs::write(fixture.root.join("z.txt"), "z before").unwrap();
    let run = fixture.run.as_ref().unwrap();
    tracked_write(run, "a", "a.txt", b"a after");
    tracked_write(run, "z", "z.txt", b"z after");
    fs::write(fixture.root.join("z.txt"), "external conflict").unwrap();
    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    drop(fixture.run.take());
    let result = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(result["success"], false);
    assert_eq!(result["status"], "conflict");
    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"a after");
    assert_eq!(
        fs::read(fixture.root.join("z.txt")).unwrap(),
        b"external conflict"
    );
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        source.source
    );
}

#[test]
fn session_transaction_failure_compensates_all_files_without_false_success() {
    let mut fixture = fixture();
    fs::write(fixture.root.join("a.txt"), "before").unwrap();
    tracked_write(fixture.run.as_ref().unwrap(), "a", "a.txt", b"after");
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "new",
        "new.txt",
        b"new after",
    );
    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let db = Connection::open(&fixture.sessions.database_path).unwrap();
    db.execute_batch("CREATE TRIGGER reject_restore BEFORE UPDATE ON conversations BEGIN SELECT RAISE(ABORT,'injected session failure'); END;").unwrap();
    drop(db);
    drop(fixture.run.take());
    let result = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(result["success"], false);
    assert_eq!(result["status"], "compensated", "{result}");
    assert_eq!(result["restored_files"], json!([]));
    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"after");
    assert_eq!(
        fs::read(fixture.root.join("new.txt")).unwrap(),
        b"new after"
    );
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        source.source
    );
}

#[test]
fn confirmation_permission_cancellation_stale_revision_and_shared_roots_refuse() {
    let mut fixture = fixture();
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "new",
        "new.txt",
        b"must stay",
    );
    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    for (confirmed, writable, cancelled, status) in [
        (false, true, false, "unconfirmed"),
        (true, false, false, "denied"),
        (true, true, true, "cancelled"),
    ] {
        let cancel = CancellationToken::new();
        if cancelled {
            cancel.cancel();
        }
        let result = rollback(
            &fixture.app,
            &mut fixture.sessions,
            RollbackRequest {
                session_id: &fixture.id,
                checkpoint_id: &fixture.checkpoint,
                expected_revision: Some(source.source.revision),
                confirmed,
                writable,
                cancel: &cancel,
            },
        )
        .unwrap();
        assert_eq!(result["success"], false);
        assert_eq!(result["status"], status);
    }
    let result = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(result["status"], "conflict");
    drop(fixture.run.take());
    let result = recover(&mut fixture, Some(source.source.revision - 1));
    assert_eq!(result["status"], "conflict");
    assert_eq!(
        fs::read(fixture.root.join("new.txt")).unwrap(),
        b"must stay"
    );
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        source.source
    );
}

#[test]
fn the_original_run_root_is_locked_even_when_no_file_operation_was_recorded() {
    let mut fixture = fixture();
    let before = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let blocked = recover(&mut fixture, Some(before.source.revision));
    assert_eq!(blocked["success"], false);
    assert_eq!(blocked["status"], "conflict");
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        before.source
    );
    drop(fixture.run.take());
    let completed = recover(&mut fixture, Some(before.source.revision));
    assert_eq!(completed["success"], true, "{completed}");
    assert_eq!(completed["restored_files"], json!([]));
    assert_eq!(fixture.sessions.history(&fixture.id).unwrap().len(), 2);
}

#[test]
fn an_unqualified_saved_execution_root_is_not_guessed_from_the_current_directory() {
    let mut fixture = fixture();
    let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    Connection::open(&fixture.sessions.database_path)
        .unwrap()
        .execute(
            "UPDATE task_runs SET execution_root='.' WHERE id='run-1'",
            [],
        )
        .unwrap();
    drop(fixture.run.take());
    let result = recover(&mut fixture, Some(source.source.revision));
    assert_eq!(result["success"], false, "{result}");
    assert_eq!(result["status"], "conflict");
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        source.source
    );
}

#[test]
fn interrupted_writes_are_observed_without_replay_and_explicitly_reconciled() {
    for third_state in [false, true] {
        let mut fixture = fixture();
        fs::write(fixture.root.join("a.txt"), "original").unwrap();
        let run = fixture.run.as_ref().unwrap();
        let before = capture(&run.lease, Path::new("a.txt")).unwrap();
        let intended =
            FileSnapshot::present(b"intended".to_vec(), before.permissions.clone().unwrap());
        let identity = OperationIdentity::new(
            run.owner.clone(),
            &run.run_id,
            "interrupted",
            &json!({"path":"a.txt"}),
        );
        let MutationPreparation::Prepared(guard) = run
            .store
            .begin_mutation(&run.lease, identity, Path::new("a.txt"), before, intended)
            .unwrap()
        else {
            panic!("new operation expected");
        };
        guard.verify_before().unwrap();
        fs::write(
            fixture.root.join("a.txt"),
            if third_state {
                "external third state"
            } else {
                "intended"
            },
        )
        .unwrap();
        drop(guard);
        assert_eq!(
            run.store.operations(&run.owner).unwrap()[0].state,
            "prepared"
        );
        let observed = snapshot(&run.store, &fixture.sessions, &run.owner).unwrap();
        assert_eq!(observed["summary"]["unresolved_operations"], 1);
        assert_eq!(
            run.store.operations(&run.owner).unwrap()[0].state,
            "prepared"
        );
        let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
        drop(fixture.run.take());
        let result = recover(&mut fixture, Some(source.source.revision));
        if third_state {
            assert_eq!(result["success"], false);
            assert_eq!(result["status"], "recovery_required");
            assert_eq!(
                fs::read(fixture.root.join("a.txt")).unwrap(),
                b"external third state"
            );
            assert_eq!(
                fixture
                    .sessions
                    .context_snapshot(&fixture.id)
                    .unwrap()
                    .source,
                source.source
            );
        } else {
            assert_eq!(result["success"], true, "{result}");
            assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"original");
        }
    }
}

#[test]
fn a_checkpoint_from_another_session_is_never_used_for_the_selected_owner() {
    let mut fixture = fixture();
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "a",
        "a.txt",
        b"original owner work",
    );
    let other = fixture
        .sessions
        .create(Some("different owner"), Map::new())
        .unwrap()
        .id;
    let revision = fixture
        .sessions
        .context_snapshot(&other)
        .unwrap()
        .source
        .revision;
    let cancel = CancellationToken::new();
    let result = rollback(
        &fixture.app,
        &mut fixture.sessions,
        RollbackRequest {
            session_id: &other,
            checkpoint_id: &fixture.checkpoint,
            expected_revision: Some(revision),
            confirmed: true,
            writable: true,
            cancel: &cancel,
        },
    )
    .unwrap();
    assert_eq!(result["success"], false);
    assert_eq!(result["status"], "conflict");
    assert_eq!(
        fs::read(fixture.root.join("a.txt")).unwrap(),
        b"original owner work"
    );
}

#[test]
fn new_session_work_requires_a_new_plan_and_old_success_cannot_hide_it() {
    let mut fixture = fixture();
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "first",
        "first.txt",
        b"first work",
    );
    let before = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    drop(fixture.run.take());
    assert_eq!(
        recover(&mut fixture, Some(before.source.revision))["success"],
        true
    );
    fixture
        .sessions
        .append(
            &fixture.id,
            "new-work",
            &[json!({"role":"user","content":"new user work"})],
        )
        .unwrap();
    let later = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    assert_eq!(
        recover(&mut fixture, Some(before.source.revision))["success"],
        false
    );
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        later.source
    );
    let result = recover(&mut fixture, Some(later.source.revision));
    assert_eq!(result["success"], true, "{result}");
    assert_eq!(fixture.sessions.history(&fixture.id).unwrap().len(), 2);
    let owner = RecoveryOwner::new(&fixture.sessions.database_path, &fixture.id).unwrap();
    assert_eq!(
        RecoveryStore::open_read_only(&fixture.app)
            .unwrap()
            .journals(&owner)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_new_file_boundary_without_session_revision_cannot_reuse_an_old_success() {
    let mut fixture = fixture();
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "first",
        "first.txt",
        b"first work",
    );
    let before = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    drop(fixture.run.take());
    assert_eq!(
        recover(&mut fixture, Some(before.source.revision))["success"],
        true
    );
    let restored = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let request =
        json!({"prompt":"write without another conversation append","executionRoot":fixture.root});
    let run = RecoveryRun::prepare(
        &fixture.app,
        &fixture.sessions,
        &fixture.id,
        "same-revision",
        &fixture.root,
        &request,
        false,
    )
    .unwrap();
    let request = run.request_with_checkpoint(&request).unwrap();
    fixture
        .sessions
        .register_run(
            &fixture.id,
            "same-revision",
            &json!({"model":"kept"}),
            restored.source.revision,
            fixture.root.to_str().unwrap(),
            &request,
        )
        .unwrap();
    run.bind(&fixture.sessions).unwrap();
    tracked_write(
        &run,
        "new-boundary",
        "new-boundary.txt",
        b"new tracked work",
    );
    fixture
        .sessions
        .update_run(&fixture.id, "same-revision", "completed", 1, None, None)
        .unwrap();
    drop(run);
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .source,
        restored.source
    );
    let stale = recover(&mut fixture, Some(before.source.revision));
    assert_eq!(stale["success"], false);
    assert_eq!(stale["status"], "conflict", "{stale}");
    assert_eq!(
        fs::read(fixture.root.join("new-boundary.txt")).unwrap(),
        b"new tracked work"
    );
    let fresh = recover(&mut fixture, Some(restored.source.revision));
    assert_eq!(fresh["success"], true, "{fresh}");
    assert!(!fixture.root.join("new-boundary.txt").exists());
}

#[test]
fn queued_session_work_and_same_revision_raw_edits_do_not_replay_old_results() {
    let mut fixture = fixture();
    tracked_write(
        fixture.run.as_ref().unwrap(),
        "first",
        "first.txt",
        b"first work",
    );
    let before = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    drop(fixture.run.take());
    assert_eq!(
        recover(&mut fixture, Some(before.source.revision))["success"],
        true
    );
    let restored = fixture.sessions.context_snapshot(&fixture.id).unwrap();
    let db = Connection::open(&fixture.sessions.database_path).unwrap();
    db.execute("UPDATE task_runs SET state='queued' WHERE id='run-1'", [])
        .unwrap();
    assert_eq!(
        recover(&mut fixture, Some(before.source.revision))["success"],
        false
    );
    db.execute(
        "UPDATE task_runs SET state='completed' WHERE id='run-1'",
        [],
    )
    .unwrap();
    let payload = json!({"role":"user","content":"changed without revision"}).to_string();
    db.execute(
        "UPDATE messages SET payload=?1,digest=?2 WHERE session_id=?3 AND sequence=0",
        params![
            payload,
            crate::recovery::digest(payload.as_bytes()),
            fixture.id
        ],
    )
    .unwrap();
    assert_eq!(
        recover(&mut fixture, Some(restored.source.revision))["success"],
        false
    );
    assert_eq!(
        fixture
            .sessions
            .context_snapshot(&fixture.id)
            .unwrap()
            .records[0]
            .payload,
        payload
    );
}

#[test]
fn forced_recovery_crash_child() {
    let Ok(stage) = std::env::var("REVERIE_ADAPTER_CRASH_STAGE") else {
        return;
    };
    let app = PathBuf::from(std::env::var_os("REVERIE_ADAPTER_CRASH_APP").unwrap());
    let root = PathBuf::from(std::env::var_os("REVERIE_ADAPTER_CRASH_ROOT").unwrap());
    let id = std::env::var("REVERIE_ADAPTER_CRASH_SESSION").unwrap();
    let checkpoint_id = std::env::var("REVERIE_ADAPTER_CRASH_CHECKPOINT").unwrap();
    let mut sessions = SessionStore::open(&app.join("session"), &root).unwrap();
    let store = RecoveryStore::open(&app).unwrap();
    let owner = RecoveryOwner::new(&sessions.database_path, &id).unwrap();
    let checkpoint = store
        .checkpoints(&owner)
        .unwrap()
        .into_iter()
        .find(|checkpoint| checkpoint.id == checkpoint_id)
        .unwrap();
    let target = managed_checkpoint(&sessions, &owner, &checkpoint).unwrap();
    let source = sessions.context_snapshot(&id).unwrap();
    let prepared = sessions
        .prepare_disk_recovery(&target, &source.source)
        .unwrap();
    let roots = store.rollback_roots(&owner, &checkpoint_id).unwrap();
    let leases = store.exclusive_leases(&roots).unwrap();
    let plan = store
        .plan_rollback(
            &owner,
            &checkpoint_id,
            source.source.revision,
            &source.source.sha256,
            &leases,
        )
        .unwrap();
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    assert_eq!(
        store
            .apply_files(&owner, &journal.id, &leases)
            .unwrap()
            .state,
        "files_applied"
    );
    if stage == "session" {
        sessions
            .commit_disk_recovery(&prepared, &journal.id)
            .unwrap();
    }
    std::process::exit(29);
}

#[test]
fn process_crashes_after_files_and_session_are_observed_then_explicitly_finished_once() {
    for stage in ["files", "session"] {
        let mut fixture = fixture();
        fs::write(fixture.root.join("a.txt"), "before").unwrap();
        tracked_write(fixture.run.as_ref().unwrap(), "a", "a.txt", b"after");
        let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
        drop(fixture.run.take());
        crash_at(&fixture, stage);
        let store = RecoveryStore::open_read_only(&fixture.app).unwrap();
        let owner = RecoveryOwner::new(&fixture.sessions.database_path, &fixture.id).unwrap();
        assert_eq!(store.journals(&owner).unwrap()[0].state, "files_applied");
        let observed = fixture.sessions.context_snapshot(&fixture.id).unwrap();
        snapshot(&store, &fixture.sessions, &owner).unwrap();
        assert_eq!(store.journals(&owner).unwrap()[0].state, "files_applied");
        assert_eq!(
            fixture
                .sessions
                .context_snapshot(&fixture.id)
                .unwrap()
                .source,
            observed.source
        );
        assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"before");
        let result = recover(&mut fixture, Some(source.source.revision));
        assert_eq!(result["success"], true, "{stage}: {result}");
        assert_eq!(store.journals(&owner).unwrap().len(), 1);
        assert_eq!(store.journals(&owner).unwrap()[0].state, "committed");
        assert_eq!(fixture.sessions.history(&fixture.id).unwrap().len(), 2);
        let db = read_session(&fixture.sessions).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM conversation_events WHERE id LIKE 'disk-recovery-%'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        println!(
            "verified crash stage={stage}, child exit=29, initial journal=files_applied, final journal=committed, unique session events=1"
        );
    }
}

fn crash_at(fixture: &Fixture, stage: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("forced_recovery_crash_child")
        .arg("--nocapture")
        .env("REVERIE_ADAPTER_CRASH_STAGE", stage)
        .env("REVERIE_ADAPTER_CRASH_APP", &fixture.app)
        .env("REVERIE_ADAPTER_CRASH_ROOT", &fixture.root)
        .env("REVERIE_ADAPTER_CRASH_SESSION", &fixture.id)
        .env("REVERIE_ADAPTER_CRASH_CHECKPOINT", &fixture.checkpoint)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(29),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
fn a_third_file_state_after_a_process_crash_does_not_commit_an_unrestored_session() {
    for stage in ["files", "session"] {
        let mut fixture = fixture();
        fs::write(fixture.root.join("a.txt"), "before").unwrap();
        tracked_write(fixture.run.as_ref().unwrap(), "a", "a.txt", b"after");
        let source = fixture.sessions.context_snapshot(&fixture.id).unwrap();
        drop(fixture.run.take());
        crash_at(&fixture, stage);
        let observed = fixture.sessions.context_snapshot(&fixture.id).unwrap();
        fs::write(
            fixture.root.join("a.txt"),
            "external third state after crash",
        )
        .unwrap();
        let result = recover(&mut fixture, Some(source.source.revision));
        assert_eq!(result["success"], false);
        assert_eq!(result["status"], "recovery_required", "{stage}: {result}");
        assert_eq!(
            fs::read(fixture.root.join("a.txt")).unwrap(),
            b"external third state after crash"
        );
        assert_eq!(
            fixture
                .sessions
                .context_snapshot(&fixture.id)
                .unwrap()
                .source,
            observed.source,
            "{stage}"
        );
        let owner = RecoveryOwner::new(&fixture.sessions.database_path, &fixture.id).unwrap();
        let store = RecoveryStore::open_read_only(&fixture.app).unwrap();
        let journal = store.journals(&owner).unwrap().remove(0);
        assert_eq!(journal.session_event_id.is_some(), stage == "session");
        let db = read_session(&fixture.sessions).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM conversation_events WHERE id LIKE 'disk-recovery-%'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            i64::from(stage == "session")
        );
    }
}
