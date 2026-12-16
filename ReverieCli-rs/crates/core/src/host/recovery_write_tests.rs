use super::*;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    store: RecoveryStore,
    owner: RecoveryOwner,
    lease: RootLease,
    gate: Mutex<()>,
    cancel: CancellationToken,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let database = temp.path().join("sessions.sqlite3");
        fs::write(&database, b"owned-session-database").unwrap();
        let store = RecoveryStore::open(&temp.path().join("app")).unwrap();
        let owner = RecoveryOwner::new(&database, "session").unwrap();
        let lease = store.shared_lease(&root).unwrap();
        Self {
            _temp: temp,
            root,
            store,
            owner,
            lease,
            gate: Mutex::new(()),
            cancel: CancellationToken::new(),
        }
    }
    fn observer<'a>(&'a self, args: &'a Value) -> TrackedWrite<'a> {
        TrackedWrite {
            store: &self.store,
            owner: &self.owner,
            lease: &self.lease,
            run_id: "run",
            call_id: "call",
            tool: "create_file",
            arguments: args,
            commit_gate: &self.gate,
            cancel: &self.cancel,
        }
    }
}

#[test]
fn real_platform_write_records_original_binary_and_exact_after_bytes() {
    let f = Fixture::new();
    let path = f.root.join("original.bin");
    let original = b"\xff\x00\xef\xbb\xbfkeep\r\n";
    fs::write(&path, original).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    let args = json!({"path":"original.bin","content":"  \u{feff}原文\r\n😀  ","overwrite":true});
    let observer = f.observer(&args);
    assert!(observer.previous().unwrap().is_none());
    let result = reverie_platform::execute_with_observer(
        "create_file",
        &args,
        &f.root,
        &f.root.join("backups"),
        &observer,
    );
    assert!(result.success, "{result:?}");
    let operations = f.store.operations(&f.owner).unwrap();
    assert_eq!(operations.len(), 1);
    let record = &operations[0];
    assert_eq!(record.state, "applied");
    assert_eq!(record.before.bytes.as_deref(), Some(original.as_slice()));
    assert_eq!(
        record.before.permissions,
        Some(FilePermissions::from_native(&permissions))
    );
    assert_eq!(
        record.after.as_ref().unwrap().bytes.as_deref(),
        Some(args["content"].as_str().unwrap().as_bytes())
    );
    assert_eq!(
        fs::read(path).unwrap(),
        args["content"].as_str().unwrap().as_bytes()
    );
    assert!(observer.previous().unwrap().is_some());
    let changed = json!({"path":"original.bin","content":"different","overwrite":true});
    assert!(f.observer(&changed).previous().is_err());
}

#[test]
fn cancelled_write_has_no_file_or_mutation_record() {
    let f = Fixture::new();
    f.cancel.cancel();
    let args = json!({"path":"new.txt","content":"must not land"});
    let result = reverie_platform::execute_with_observer(
        "create_file",
        &args,
        &f.root,
        &f.root.join("backups"),
        &f.observer(&args),
    );
    assert!(!result.success);
    assert!(!f.root.join("new.txt").exists());
    assert!(f.store.operations(&f.owner).unwrap().is_empty());
}

#[test]
fn cancellation_while_waiting_for_real_commit_gate_aborts_prepared_mutation() {
    let f = Fixture::new();
    let args = json!({"path":"new.txt","content":"must not land"});
    let gate = f.gate.lock().unwrap();
    std::thread::scope(|scope| {
        let task = scope.spawn(|| {
            reverie_platform::execute_with_observer(
                "create_file",
                &args,
                &f.root,
                &f.root.join("backups"),
                &f.observer(&args),
            )
        });
        let start = std::time::Instant::now();
        while f.store.operations(&f.owner).unwrap().is_empty() {
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        f.cancel.cancel();
        drop(gate);
        assert!(!task.join().unwrap().success);
    });
    assert!(!f.root.join("new.txt").exists());
    assert_eq!(f.store.operations(&f.owner).unwrap()[0].state, "aborted");
}

#[test]
fn publication_error_after_landing_preserves_applied_receipt_without_false_success() {
    let f = Fixture::new();
    let args = json!({"path":"new.txt","content":"landed"});
    let target = f.root.join("new.txt");
    let reference = f.root.join("permissions-reference.txt");
    fs::write(&reference, b"regular-file permissions").unwrap();
    let plan = FileWritePlan {
        root: f.root.clone(),
        path: target.clone(),
        before: None,
        after: reverie_platform::FileWriteState {
            bytes: b"landed".to_vec(),
            permissions: fs::metadata(&reference).unwrap().permissions(),
        },
    };
    let result = f.observer(&args).publish(&plan, &mut || {
        fs::write(&target, b"landed")?;
        Err("publication returned an error after landing".into())
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&target).unwrap(), b"landed");
    assert_eq!(f.store.operations(&f.owner).unwrap()[0].state, "applied");
}

#[test]
fn independent_preimage_disagreement_never_publishes_or_creates_a_record() {
    let f = Fixture::new();
    let target = f.root.join("before.txt");
    fs::write(&target, b"original").unwrap();
    let args = json!({"path":"before.txt","content":"after","overwrite":true});
    let count = AtomicUsize::new(0);
    let plan = FileWritePlan {
        root: f.root.clone(),
        path: target.clone(),
        before: None,
        after: reverie_platform::FileWriteState {
            bytes: b"after".to_vec(),
            permissions: fs::metadata(&target).unwrap().permissions(),
        },
    };
    assert!(
        f.observer(&args)
            .publish(&plan, &mut || {
                count.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
            .is_err()
    );
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read(target).unwrap(), b"original");
    assert!(f.store.operations(&f.owner).unwrap().is_empty());
}

#[test]
fn prepared_or_conflicting_previous_mutation_never_becomes_a_retry() {
    let f = Fixture::new();
    let args = json!({"path":"new.txt","content":"intended"});
    let observer = f.observer(&args);
    let permissions = fs::metadata(&f.root).unwrap().permissions();
    let guard = f
        .store
        .begin_mutation(
            &f.lease,
            observer.identity(),
            std::path::Path::new("new.txt"),
            FileSnapshot::absent(),
            FileSnapshot::present(
                b"intended".to_vec(),
                FilePermissions::from_native(&permissions),
            ),
        )
        .unwrap();
    drop(guard);
    assert!(observer.previous().is_err());
    assert!(!f.root.join("new.txt").exists());
    fs::write(f.root.join("new.txt"), b"third state").unwrap();
    assert!(observer.previous().is_err());
    assert_eq!(fs::read(f.root.join("new.txt")).unwrap(), b"third state");
}
