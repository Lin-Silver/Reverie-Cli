use super::store::MutationGuard;
use super::*;

fn setup() -> (tempfile::TempDir, RecoveryStore, RecoveryOwner, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let root = dir.path().join("workspace");
    fs::create_dir_all(&root).unwrap();
    let db = dir.path().join("sessions.sqlite3");
    let sql = Connection::open(&db).unwrap();
    sql.pragma_update(None, "user_version", 7).unwrap();
    drop(sql);
    let owner = RecoveryOwner::new(&db, "same-id").unwrap();
    let store = RecoveryStore::open(&app).unwrap();
    (dir, store, owner, root)
}

#[test]
fn owner_uses_database_and_session_identity_and_preserves_v7() {
    let (dir, store, owner, _) = setup();
    let second_db = dir.path().join("other.sqlite3");
    fs::write(&second_db, b"").unwrap();
    assert_ne!(
        owner.key,
        RecoveryOwner::new(&second_db, "same-id").unwrap().key
    );
    let sql = Connection::open(&owner.database).unwrap();
    assert_eq!(
        sql.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        sql.query_row("SELECT count(*) FROM sqlite_master", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(store);
    let reopened = RecoveryStore::open(&dir.path().join("app")).unwrap();
    assert!(reopened.operations(&owner).unwrap().is_empty());
}

#[test]
fn shared_leases_block_exclusive_and_mutations_serialize() {
    let (_dir, store, _owner, root) = setup();
    let first = store.shared_lease(&root).unwrap();
    let second = store.shared_lease(&root).unwrap();
    assert!(store.exclusive_leases(std::slice::from_ref(&root)).is_err());
    drop(first);
    drop(second);
    let exclusive = store.exclusive_leases(&[root]).unwrap();
    assert!(store.shared_lease(exclusive[0].root()).is_err());
}

#[test]
fn snapshots_keep_binary_bytes_and_reject_unsafe_targets() {
    let (_dir, store, _owner, root) = setup();
    let lease = store.shared_lease(&root).unwrap();
    let bytes = [0, 0xff, b'\r', b'\n', 0x80];
    fs::write(root.join("raw.bin"), bytes).unwrap();
    assert_eq!(
        capture(&lease, Path::new("raw.bin")).unwrap().bytes,
        Some(bytes.to_vec())
    );
    assert_eq!(
        capture(&lease, Path::new("missing.bin")).unwrap(),
        FileSnapshot::absent()
    );
    assert!(capture(&lease, Path::new("../outside.bin")).is_err());
    assert!(capture(&lease, Path::new(".")).is_err());
    fs::create_dir(root.join("directory")).unwrap();
    assert!(capture(&lease, Path::new("directory")).is_err());
}

fn identity(owner: &RecoveryOwner, call: &str) -> OperationIdentity {
    OperationIdentity::new(
        owner.clone(),
        "run-1",
        call,
        &serde_json::json!({"path":"raw.bin","content":call}),
    )
}

fn prepare(
    store: &RecoveryStore,
    lease: &RootLease,
    owner: &RecoveryOwner,
    call: &str,
    path: &str,
    after: &[u8],
) -> MutationGuard {
    let before = capture(lease, Path::new(path)).unwrap();
    let permissions = before.permissions.clone().unwrap_or_else(|| {
        FilePermissions::from_native(
            &tempfile::tempfile()
                .unwrap()
                .metadata()
                .unwrap()
                .permissions(),
        )
    });
    match store
        .begin_mutation(
            lease,
            identity(owner, call),
            Path::new(path),
            before,
            FileSnapshot::present(after.to_vec(), permissions),
        )
        .unwrap()
    {
        MutationPreparation::Prepared(guard) => *guard,
        MutationPreparation::Existing(_) => panic!("unexpected retry"),
    }
}

#[test]
fn mutation_is_durable_before_write_and_retry_never_replays() {
    let (dir, store, owner, root) = setup();
    let lease = store.shared_lease(&root).unwrap();
    fs::write(root.join("raw.bin"), [0, 0xff, 1]).unwrap();
    let guard = prepare(&store, &lease, &owner, "call-1", "raw.bin", b"next\r\n");
    assert_eq!(store.operations(&owner).unwrap()[0].state, "prepared");
    guard.verify_before().unwrap();
    assert!(store.lock(lease.root(), "mutation", true).is_err());
    fs::write(root.join("raw.bin"), b"next\r\n").unwrap();
    let actual = capture(&lease, Path::new("raw.bin")).unwrap();
    let operation = guard.complete(actual.clone()).unwrap();
    assert_eq!(operation.state, "applied");
    assert_eq!(operation.before.bytes.unwrap(), [0, 0xff, 1]);
    let reopened = RecoveryStore::open(&dir.path().join("app")).unwrap();
    match reopened
        .begin_mutation(
            &lease,
            identity(&owner, "call-1"),
            Path::new("raw.bin"),
            actual.clone(),
            actual.clone(),
        )
        .unwrap()
    {
        MutationPreparation::Existing(record) => assert_eq!(record.id, operation.id),
        MutationPreparation::Prepared(_) => panic!("applied operation must not be rerun"),
    }
    let mut conflicting = identity(&owner, "call-1");
    conflicting.args_digest = digest(b"different arguments");
    assert!(
        store
            .begin_mutation(
                &lease,
                conflicting,
                Path::new("raw.bin"),
                actual.clone(),
                actual
            )
            .is_err()
    );
    assert_eq!(reopened.operations(&owner).unwrap().len(), 1);
}

#[test]
fn third_state_or_unfinished_mutation_blocks_new_writes_and_observation_never_replays() {
    let (dir, store, owner, root) = setup();
    let lease = store.shared_lease(&root).unwrap();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let guard = prepare(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    fs::write(root.join("raw.bin"), b"external").unwrap();
    assert!(guard.verify_before().is_err());
    let operation = guard.failed("write failed").unwrap();
    assert_eq!(operation.state, "unknown");
    assert_eq!(
        store
            .observe_operation(&owner, &operation.id)
            .unwrap()
            .position,
        "conflict"
    );
    let actual = capture(&lease, Path::new("raw.bin")).unwrap();
    assert!(
        store
            .begin_mutation(
                &lease,
                identity(&owner, "call-2"),
                Path::new("raw.bin"),
                actual.clone(),
                actual
            )
            .is_err()
    );
    let observer = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
    assert_eq!(observer.operations(&owner).unwrap()[0].state, "unknown");
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"external");
    assert!(observer.shared_lease(&root).is_err());
}

#[test]
fn dropped_prepared_record_is_observed_without_replay() {
    let (dir, store, owner, root) = setup();
    let lease = store.shared_lease(&root).unwrap();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    drop(prepare(
        &store, &lease, &owner, "call-1", "raw.bin", b"after",
    ));
    let observer = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
    assert_eq!(observer.operations(&owner).unwrap()[0].state, "prepared");
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"before");
}

#[test]
fn only_explicit_exclusive_reconciliation_closes_an_interrupted_write() {
    let (_dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let lease = store.shared_lease(&root).unwrap();
    drop(prepare(
        &store, &lease, &owner, "call-1", "raw.bin", b"after",
    ));
    let operation = store.operations(&owner).unwrap().remove(0);
    assert!(
        store
            .reconcile_operation(&lease, &owner, &operation.id)
            .is_err()
    );
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    fs::write(root.join("raw.bin"), b"external").unwrap();
    assert_eq!(
        store
            .reconcile_operation(&leases[0], &owner, &operation.id)
            .unwrap()
            .state,
        "unknown"
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"external");
    fs::write(root.join("raw.bin"), b"after").unwrap();
    let reconciled = store
        .reconcile_operation(&leases[0], &owner, &operation.id)
        .unwrap();
    assert_eq!(reconciled.state, "applied");
    assert_eq!(reconciled.after.unwrap().bytes.unwrap(), b"after");
    assert_eq!(store.operations(&owner).unwrap().len(), 1);
}

fn checkpoint(store: &RecoveryStore, owner: &RecoveryOwner) -> Checkpoint {
    let context_path = owner
        .database
        .parent()
        .unwrap()
        .join("context-checkpoint.json");
    fs::write(&context_path, b"{\"records\":[]}").unwrap();
    let context = serde_json::json!({"path":context_path,"sha256":digest(&fs::read(&context_path).unwrap()),"source":{"revision":0}});
    let checkpoint = store
        .prepare_checkpoint(owner, "run-1", context, "Before prompt", 0)
        .unwrap();
    store
        .bind_checkpoint(owner, &checkpoint.id, "run-1")
        .unwrap()
}

#[test]
fn prepared_checkpoints_are_hidden_until_session_run_binding_is_confirmed() {
    let (_dir, store, owner, _) = setup();
    let checkpoint = checkpoint(&store, &owner);
    assert_eq!(checkpoint.state, "bound");
    assert_eq!(store.checkpoints(&owner).unwrap().len(), 1);
    assert!(
        store
            .bind_checkpoint(&owner, &checkpoint.id, "other-run")
            .is_err()
    );
    let pending = store
        .prepare_checkpoint(&owner, "run-2", checkpoint.context.clone(), "Prepared", 0)
        .unwrap();
    assert_eq!(pending.state, "prepared");
    assert_eq!(store.checkpoints(&owner).unwrap().len(), 1);
    assert_eq!(
        store
            .checkpoint_for_run(&owner, "run-2")
            .unwrap()
            .unwrap()
            .id,
        pending.id
    );
    assert_eq!(
        store
            .prepare_checkpoint(&owner, "run-2", checkpoint.context, "Prepared", 0)
            .unwrap()
            .id,
        pending.id
    );
}

fn write_tracked(
    store: &RecoveryStore,
    lease: &RootLease,
    owner: &RecoveryOwner,
    call: &str,
    path: &str,
    after: &[u8],
) {
    let guard = prepare(store, lease, owner, call, path, after);
    guard.verify_before().unwrap();
    fs::write(lease.root().join(path), after).unwrap();
    guard
        .complete(capture(lease, Path::new(path)).unwrap())
        .unwrap();
}

#[test]
fn rollback_aggregates_paths_deletes_created_files_and_commits_once() {
    let (_dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), [0, 0xff, b'\r', b'\n']).unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"middle");
    write_tracked(&store, &lease, &owner, "call-2", "raw.bin", b"after");
    write_tracked(&store, &lease, &owner, "call-3", "created.bin", b"created");
    drop(lease);
    let roots = store.rollback_roots(&owner, &checkpoint.id).unwrap();
    let leases = store.exclusive_leases(&roots).unwrap();
    let source_digest = digest(b"source transcript");
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &source_digest, &leases)
        .unwrap();
    assert_eq!(plan.items.len(), 2);
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    let applied = store.apply_files(&owner, &journal.id, &leases).unwrap();
    assert_eq!(applied.state, "files_applied");
    assert_eq!(
        fs::read(root.join("raw.bin")).unwrap(),
        [0, 0xff, b'\r', b'\n']
    );
    assert!(!root.join("created.bin").exists());
    let committed = store
        .commit_journal(&owner, &journal.id, "event-1", &digest(b"event"), &leases)
        .unwrap();
    assert_eq!(committed.state, "committed");
    assert!(
        store
            .operations(&owner)
            .unwrap()
            .iter()
            .all(|operation| operation.state == "reverted")
    );
    let retry = store
        .plan_rollback(&owner, &checkpoint.id, 3, &source_digest, &leases)
        .unwrap();
    assert!(retry.items.is_empty());
    assert_eq!(
        store.prepare_rollback(retry, &leases).unwrap().id,
        journal.id
    );
    assert_eq!(store.journals(&owner).unwrap().len(), 1);
}

#[test]
fn conflict_preflight_changes_no_files_and_foreign_same_bytes_still_conflicts() {
    let (dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    fs::write(root.join("second.bin"), b"before-2").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    write_tracked(&store, &lease, &owner, "call-2", "second.bin", b"after-2");
    fs::write(root.join("second.bin"), b"external").unwrap();
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    assert!(
        store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
            .is_err()
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
    assert_eq!(fs::read(root.join("second.bin")).unwrap(), b"external");
    drop(leases);
    fs::write(root.join("second.bin"), b"after-2").unwrap();
    let second_db = dir.path().join("foreign.sqlite3");
    fs::write(&second_db, b"").unwrap();
    let foreign = RecoveryOwner::new(&second_db, "same-id").unwrap();
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(
        &store,
        &lease,
        &foreign,
        "foreign-call",
        "raw.bin",
        b"after",
    );
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    assert!(
        store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
            .is_err()
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
}

#[test]
fn compensation_restores_precise_source_and_refuses_a_third_state() {
    let (_dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
        .unwrap();
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    store.apply_files(&owner, &journal.id, &leases).unwrap();
    fs::write(root.join("raw.bin"), b"external").unwrap();
    let blocked = store
        .compensate_files(&owner, &journal.id, &leases)
        .unwrap();
    assert_eq!(blocked.state, "recovery_required");
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"external");
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let compensated = store
        .compensate_files(&owner, &journal.id, &leases)
        .unwrap();
    assert_eq!(compensated.state, "compensated");
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
    assert_eq!(store.operations(&owner).unwrap()[0].state, "applied");
}

#[test]
fn prepared_rollback_does_not_adopt_an_external_target() {
    let (_dir, store, owner, root) = setup();
    fs::write(root.join("a.bin"), b"original-a").unwrap();
    fs::write(root.join("b.bin"), b"original-b").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "new-a", "a.bin", b"new-a");
    write_tracked(&store, &lease, &owner, "new-b", "b.bin", b"new-b");
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
        .unwrap();
    let journal = store.prepare_rollback(plan, &leases).unwrap();

    // An untracked edit coincidentally restores exactly the intended bytes.
    // An entirely prepared journal has no authority to adopt that edit.
    fs::write(root.join("b.bin"), b"original-b").unwrap();
    let outcome = store.apply_files(&owner, &journal.id, &leases).unwrap();
    assert_eq!(outcome.state, "conflict");
    assert!(outcome.errors.iter().any(|error| error.contains("b.bin")));
    assert_eq!(fs::read(root.join("a.bin")).unwrap(), b"new-a");
    assert_eq!(fs::read(root.join("b.bin")).unwrap(), b"original-b");
    assert_eq!(
        store.observe_journal(&owner, &journal.id).unwrap().items,
        ["source", "conflict"]
    );
}

#[test]
fn rollback_process_exit_after_replacement_preserves_unowned_file_states() {
    const CHILD: &str = "REVERIE_R3_ROLLBACK_CRASH_FIXTURE";
    const TRIGGER: &str = "crash_before_first_item_receipt";
    if let Some(fixture) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(fixture);
        let store = RecoveryStore::open(&dir.join("app")).unwrap();
        let owner = RecoveryOwner::new(&dir.join("sessions.sqlite3"), "same-id").unwrap();
        let [journal]: [RollbackJournal; 1] = store
            .journals(&owner)
            .unwrap()
            .try_into()
            .expect("one isolated journal");
        let leases = store.exclusive_leases(&[dir.join("workspace")]).unwrap();
        // This connection affects only the fixture ledger. Abort persisting
        // the first receipt, not the restoration or its write-ahead marker.
        store.connect().unwrap().execute_batch(
            "CREATE TRIGGER crash_before_first_item_receipt BEFORE UPDATE ON rollback_journals
             WHEN NEW.state='applying' AND json_extract(NEW.record, '$.plan.items[0].state')='restored'
             BEGIN SELECT RAISE(ABORT, 'last checkpoint before first restored receipt'); END;",
        ).unwrap();
        let error = store.apply_files(&owner, &journal.id, &leases).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("last checkpoint before first restored receipt")
        );
        std::process::exit(23);
    }

    for retry_forward in [true, false] {
        let (dir, store, owner, root) = setup();
        fs::write(root.join("a.bin"), [0, 0xff, b'\r', b'\n']).unwrap();
        fs::write(root.join("b.bin"), b"original-b").unwrap();
        let checkpoint = checkpoint(&store, &owner);
        let lease = store.shared_lease(&root).unwrap();
        write_tracked(&store, &lease, &owner, "new-a", "a.bin", b"new-a");
        write_tracked(&store, &lease, &owner, "new-b", "b.bin", b"new-b");
        write_tracked(&store, &lease, &owner, "new-c", "c.bin", b"created-c");
        drop(lease);
        let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
        let plan = store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
            .unwrap();
        let journal = store.prepare_rollback(plan, &leases).unwrap();
        drop(leases);
        drop(store);

        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recovery::tests::rollback_process_exit_after_replacement_preserves_unowned_file_states", "--nocapture"])
            .env(CHILD, dir.path())
            .output().unwrap();
        assert_eq!(
            child.status.code(),
            Some(23),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        let readonly = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
        let observed = readonly.observe_journal(&owner, &journal.id).unwrap();
        assert_eq!(observed.journal.state, "applying");
        assert_eq!(observed.items, ["target", "source", "source"]);
        assert_eq!(
            observed
                .journal
                .plan
                .items
                .iter()
                .map(|item| item.state.as_str())
                .collect::<Vec<_>>(),
            ["restoring", "pending", "pending"],
        );
        assert_eq!(
            fs::read(root.join("a.bin")).unwrap(),
            [0, 0xff, b'\r', b'\n']
        );
        assert_eq!(fs::read(root.join("b.bin")).unwrap(), b"new-b");
        assert_eq!(fs::read(root.join("c.bin")).unwrap(), b"created-c");
        assert!(
            readonly
                .operations(&owner)
                .unwrap()
                .iter()
                .all(|op| op.state == "applied")
        );
        drop(readonly);

        let reopened = RecoveryStore::open(&dir.path().join("app")).unwrap();
        let ledger = reopened.connect().unwrap();
        ledger
            .execute_batch(&format!("DROP TRIGGER {TRIGGER}"))
            .unwrap();
        assert_eq!(
            ledger
                .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
        let leases = reopened
            .exclusive_leases(std::slice::from_ref(&root))
            .unwrap();
        let reconcile = || {
            if retry_forward {
                reopened.apply_files(&owner, &journal.id, &leases)
            } else {
                reopened.compensate_files(&owner, &journal.id, &leases)
            }
        };

        // A third-state edit, then a distinct external edit whose bytes match
        // the target of a pending item. Neither is ours to adopt or overwrite.
        fs::write(root.join("c.bin"), b"external").unwrap();
        let conflict = reconcile().unwrap();
        assert_eq!(conflict.state, "recovery_required");
        assert!(conflict.errors.iter().any(|e| e.contains("c.bin")));
        assert_eq!(fs::read(root.join("c.bin")).unwrap(), b"external");
        fs::write(root.join("c.bin"), b"created-c").unwrap();
        fs::write(root.join("b.bin"), b"original-b").unwrap();
        let conflict = reconcile().unwrap();
        assert_eq!(conflict.state, "recovery_required");
        assert!(conflict.errors.iter().any(|e| e.contains("b.bin")));
        assert_eq!(
            fs::read(root.join("a.bin")).unwrap(),
            [0, 0xff, b'\r', b'\n']
        );
        assert_eq!(fs::read(root.join("b.bin")).unwrap(), b"original-b");
        assert_eq!(fs::read(root.join("c.bin")).unwrap(), b"created-c");

        // An explicit retry after correcting the synthetic conflict may
        // consume the true unacknowledged replacement, but never the edit.
        fs::write(root.join("b.bin"), b"new-b").unwrap();
        let resolved = reconcile().unwrap();
        assert_eq!(
            resolved.state,
            if retry_forward {
                "files_applied"
            } else {
                "compensated"
            }
        );
        let expected = if retry_forward {
            ["target", "target", "target"]
        } else {
            ["source", "source", "source"]
        };
        assert_eq!(
            reopened.observe_journal(&owner, &journal.id).unwrap().items,
            expected
        );
        assert!(
            reopened
                .operations(&owner)
                .unwrap()
                .iter()
                .all(|op| op.state == "applied")
        );
        assert_eq!(reconcile().unwrap().id, journal.id);
    }
}

#[test]
fn observing_partially_applied_journal_after_restart_never_compensates() {
    let (dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
        .unwrap();
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    store.apply_files(&owner, &journal.id, &leases).unwrap();
    drop(leases);
    let observer = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
    let observed = observer.observe_journal(&owner, &journal.id).unwrap();
    assert_eq!(observed.journal.state, "files_applied");
    assert_eq!(observed.items, ["target"]);
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"before");
    let lease = store.shared_lease(&root).unwrap();
    let actual = capture(&lease, Path::new("raw.bin")).unwrap();
    assert!(
        store
            .begin_mutation(
                &lease,
                identity(&owner, "call-2"),
                Path::new("raw.bin"),
                actual.clone(),
                actual
            )
            .is_err()
    );
}

#[test]
fn independent_processes_obey_root_leases() {
    if let Ok(app) = std::env::var("REVERIE_RECOVERY_LEASE_APP") {
        let store = RecoveryStore::open(Path::new(&app)).unwrap();
        let root = PathBuf::from(std::env::var("REVERIE_RECOVERY_LEASE_ROOT").unwrap());
        let succeeds = std::env::var("REVERIE_RECOVERY_LEASE_EXPECT").unwrap() == "success";
        assert_eq!(store.exclusive_leases(&[root]).is_ok(), succeeds);
        return;
    }
    let (dir, store, _owner, root) = setup();
    let lease = store.shared_lease(&root).unwrap();
    let child = |expected: &str| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::tests::independent_processes_obey_root_leases",
                "--nocapture",
            ])
            .env("REVERIE_RECOVERY_LEASE_APP", dir.path().join("app"))
            .env("REVERIE_RECOVERY_LEASE_ROOT", &root)
            .env("REVERIE_RECOVERY_LEASE_EXPECT", expected)
            .output()
            .unwrap()
    };
    let blocked = child("blocked");
    assert!(
        blocked.status.success(),
        "{}",
        String::from_utf8_lossy(&blocked.stderr)
    );
    drop(lease);
    let available = child("success");
    assert!(
        available.status.success(),
        "{}",
        String::from_utf8_lossy(&available.stderr)
    );
}

#[test]
fn forced_process_exit_after_atomic_write_is_only_observed_on_restart() {
    if let Ok(app) = std::env::var("REVERIE_RECOVERY_CRASH_APP") {
        let store = RecoveryStore::open(Path::new(&app)).unwrap();
        let root = PathBuf::from(std::env::var("REVERIE_RECOVERY_CRASH_ROOT").unwrap());
        let owner = RecoveryOwner::new(
            Path::new(&std::env::var("REVERIE_RECOVERY_CRASH_DB").unwrap()),
            "same-id",
        )
        .unwrap();
        let lease = store.shared_lease(&root).unwrap();
        let guard = prepare(&store, &lease, &owner, "crashed-call", "raw.bin", b"after");
        guard.verify_before().unwrap();
        files::restore(
            &lease,
            Path::new("raw.bin"),
            &guard.operation.before,
            &guard.operation.intended_after,
            &guard.operation.parent_identity,
        )
        .unwrap();
        std::process::exit(23);
    }
    let (dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recovery::tests::forced_process_exit_after_atomic_write_is_only_observed_on_restart",
            "--nocapture",
        ])
        .env("REVERIE_RECOVERY_CRASH_APP", dir.path().join("app"))
        .env("REVERIE_RECOVERY_CRASH_ROOT", &root)
        .env("REVERIE_RECOVERY_CRASH_DB", &owner.database)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(23),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let observer = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
    let operation = observer.operations(&owner).unwrap().remove(0);
    assert_eq!(operation.state, "prepared");
    assert_eq!(
        observer
            .observe_operation(&owner, &operation.id)
            .unwrap()
            .position,
        "after"
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
    let reopened = RecoveryStore::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.operations(&owner).unwrap()[0].state, "prepared");
    assert_eq!(store.operations(&owner).unwrap()[0].state, "prepared");
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
}

#[test]
fn root_and_parent_replacements_are_conflicts_even_with_identical_bytes() {
    let (_dir, store, owner, root) = setup();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/raw.bin"), b"before").unwrap();
    let lease = store.shared_lease(&root).unwrap();
    let guard = prepare(&store, &lease, &owner, "call-1", "nested/raw.bin", b"after");
    fs::rename(root.join("nested"), root.join("old-nested")).unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/raw.bin"), b"before").unwrap();
    assert!(guard.verify_before().is_err());
    assert_eq!(guard.failed("parent changed").unwrap().state, "unknown");
    fs::rename(&root, root.with_extension("old")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(capture(&lease, Path::new("raw.bin")).is_err());
}

#[test]
fn junction_or_symlink_target_is_refused_without_reading_foreign_bytes() {
    let (dir, store, _owner, root) = setup();
    let foreign = dir.path().join("foreign");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("raw.bin"), b"foreign").unwrap();
    let linked = root.join("linked");
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&linked)
            .arg(&foreign)
            .output()
            .unwrap()
            .status
            .success()
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(&foreign, &linked).unwrap();
    let lease = store.shared_lease(&root).unwrap();
    assert!(capture(&lease, Path::new("linked/raw.bin")).is_err());
    assert!(store.shared_lease(&linked).is_err());
    assert_eq!(fs::read(foreign.join("raw.bin")).unwrap(), b"foreign");
}

#[test]
fn changed_permissions_and_corrupt_backup_are_preflight_conflicts() {
    let (_dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    let original_permissions = fs::metadata(root.join("raw.bin")).unwrap().permissions();
    let mut permissions = original_permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(root.join("raw.bin"), permissions).unwrap();
    assert!(
        store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
            .is_err()
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
    fs::set_permissions(root.join("raw.bin"), original_permissions).unwrap();
    let db = store.connect().unwrap();
    db.execute(
        "UPDATE file_operations SET record=replace(record,'after','corrupted')",
        [],
    )
    .unwrap();
    assert!(store.operations(&owner).is_err());
    assert!(
        store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
            .is_err()
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
}

#[test]
fn read_only_cannot_prepare_or_apply_even_with_held_exclusive_lease() {
    let (dir, store, owner, root) = setup();
    fs::write(root.join("raw.bin"), b"before").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let lease = store.shared_lease(&root).unwrap();
    write_tracked(&store, &lease, &owner, "call-1", "raw.bin", b"after");
    drop(lease);
    let leases = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
        .unwrap();
    let observer = RecoveryStore::open_read_only(&dir.path().join("app")).unwrap();
    assert!(observer.prepare_rollback(plan.clone(), &leases).is_err());
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    assert!(observer.apply_files(&owner, &journal.id, &leases).is_err());
    assert!(
        observer
            .compensate_files(&owner, &journal.id, &leases)
            .is_err()
    );
    assert!(
        observer
            .commit_journal(&owner, &journal.id, "event", &digest(b"event"), &leases)
            .is_err()
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"after");
}

#[test]
fn multiple_execution_roots_require_all_exclusive_leases() {
    let (dir, store, owner, root) = setup();
    let second = dir.path().join("second-workspace");
    fs::create_dir(&second).unwrap();
    fs::write(root.join("raw.bin"), b"first-before").unwrap();
    fs::write(second.join("raw.bin"), b"second-before").unwrap();
    let checkpoint = checkpoint(&store, &owner);
    let first_lease = store.shared_lease(&root).unwrap();
    let second_lease = store.shared_lease(&second).unwrap();
    write_tracked(
        &store,
        &first_lease,
        &owner,
        "call-1",
        "raw.bin",
        b"first-after",
    );
    write_tracked(
        &store,
        &second_lease,
        &owner,
        "call-2",
        "raw.bin",
        b"second-after",
    );
    drop(first_lease);
    drop(second_lease);
    let roots = store.rollback_roots(&owner, &checkpoint.id).unwrap();
    assert_eq!(roots.len(), 2);
    let incomplete = store.exclusive_leases(std::slice::from_ref(&root)).unwrap();
    assert!(
        store
            .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &incomplete)
            .is_err()
    );
    drop(incomplete);
    let leases = store.exclusive_leases(&roots).unwrap();
    let plan = store
        .plan_rollback(&owner, &checkpoint.id, 3, &digest(b"source"), &leases)
        .unwrap();
    assert_eq!(plan.items.len(), 2);
    let journal = store.prepare_rollback(plan, &leases).unwrap();
    assert_eq!(
        store
            .apply_files(&owner, &journal.id, &leases)
            .unwrap()
            .state,
        "files_applied"
    );
    assert_eq!(fs::read(root.join("raw.bin")).unwrap(), b"first-before");
    assert_eq!(fs::read(second.join("raw.bin")).unwrap(), b"second-before");
}
