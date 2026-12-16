use super::*;
use serde_json::json;
use std::{
    fs,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

struct Fixture {
    root: tempfile::TempDir,
    store: ViewStore,
    identity: ViewIdentity,
    view: ViewManifest,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("project")).unwrap();
        fs::write(
            root.path().join("project/answer.html"),
            "<html>original</html>",
        )
        .unwrap();
        let store = ViewStore::new(root.path().join("project"), root.path().join("data")).unwrap();
        let identity = store
            .identity("session", "run", "turn", "tool-call")
            .unwrap();
        let view = store
            .register(RegisterView {
                artifact_path: Path::new("answer.html"),
                execution_root: &root.path().join("project"),
                identity: &identity,
                title: "Test",
                summary: "Original",
                replaces_view_id: None,
                callable_tools: &["read_file".into()],
            })
            .unwrap();
        Self {
            root,
            store,
            identity,
            view,
        }
    }

    fn cancelled_store(&self, cancel: CancellationToken) -> ViewStore {
        ViewStore::new(
            self.root.path().join("project"),
            self.root.path().join("data"),
        )
        .unwrap()
        .with_cancellation(cancel)
    }
}

#[test]
fn stop_settles_while_the_view_store_lock_remains_held() {
    let fixture = Fixture::new();
    let held = fixture.store.lock().unwrap();
    let cancel = CancellationToken::new();
    let store = fixture.cancelled_store(cancel.clone());
    let view = fixture.view.view_id.clone();
    let (started, ready) = mpsc::sync_channel(0);
    let (done, completed) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        started.send(()).unwrap();
        let result = store.write_state("session", &view, None, &json!({"draft":true}), Some(0));
        done.send(result.map_err(|error| error.to_string()))
            .unwrap();
    });
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(completed.recv_timeout(Duration::from_millis(40)).is_err());
    cancel.cancel();
    let settled = completed.recv_timeout(Duration::from_secs(2));
    drop(held);
    worker.join().unwrap();
    let error = settled
        .expect("Stop must finish before the external lock is released")
        .unwrap_err();
    assert!(error.contains("cancelled"));
    assert!(
        fixture
            .store
            .read_state("session", &fixture.view.view_id, None)
            .unwrap()
            .is_none()
    );
}

#[test]
fn initially_cancelled_render_and_fork_publish_nothing() {
    let fixture = Fixture::new();
    let before = fixture.store.list_view_revisions("session").unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let store = fixture.cancelled_store(cancel);
    let rendered = render::render_approved(
        &store,
        &fixture.identity,
        &fixture.root.path().join("project"),
        &json!({"artifact_path":"answer.html","title":"Cancelled","summary":"Cancelled"}),
    );
    assert!(rendered.is_err());
    assert!(store.fork_session("session", "fork", &before).is_err());
    assert_eq!(
        fixture.store.list_view_revisions("session").unwrap(),
        before
    );
    assert!(!fixture.store.views_root().join("fork").exists());
    assert!(
        !fs::read_dir(fixture.store.views_root())
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".tmp"))
    );
}

#[test]
fn stop_after_a_durable_begin_retains_unknown_and_never_replays_the_call() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let store = fixture.cancelled_store(cancel.clone());
    let begin = store
        .begin_call(
            &fixture.identity,
            &fixture.view.view_id,
            1,
            "once",
            "read_file",
            &json!({"path":"answer.html"}),
        )
        .unwrap();
    let BeginCall::Execute(ticket) = begin else {
        panic!("first call must create its durable receipt")
    };
    cancel.cancel();
    assert!(
        store
            .finish_call(&ticket, &json!({"status":"success","result":"late"}))
            .is_err()
    );
    let repeated = fixture
        .store
        .begin_call(
            &fixture.identity,
            &fixture.view.view_id,
            1,
            "once",
            "read_file",
            &json!({"path":"answer.html"}),
        )
        .unwrap();
    let BeginCall::Duplicate(receipt) = repeated else {
        panic!("a committed callId must never execute twice")
    };
    assert_eq!(receipt["status"], "unknown");
    fixture
        .store
        .finish_call(&ticket, &json!({"status":"cancelled"}))
        .unwrap();
    assert_eq!(
        fixture
            .store
            .call_receipts("session", &fixture.view.view_id, 1)
            .unwrap()[0]["status"],
        "cancelled"
    );
}

#[test]
fn a_committed_revision_remains_resolvable_after_its_token_is_stopped() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let store = fixture.cancelled_store(cancel.clone());
    let view = store
        .register(RegisterView {
            artifact_path: Path::new("answer.html"),
            execution_root: &fixture.root.path().join("project"),
            identity: &fixture.identity,
            title: "Committed",
            summary: "Committed",
            replaces_view_id: None,
            callable_tools: &[],
        })
        .unwrap();
    cancel.cancel();
    assert_eq!(
        store
            .resolve_entry("session", &view.view_id, Some(1))
            .unwrap()
            .manifest
            .sha256,
        view.sha256
    );
    assert!(
        store
            .write_model_context("session", &view.view_id, None, "late", "component")
            .is_err()
    );
    assert!(
        fixture
            .store
            .read_model_context("session", &view.view_id)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        fixture.store.list_view_revisions("session").unwrap().len(),
        2
    );
}

#[test]
fn stop_during_fork_staging_leaves_no_destination_or_late_publication() {
    let fixture = Fixture::new();
    let revision = fixture
        .store
        .views_root()
        .join("session")
        .join(&fixture.view.view_id)
        .join("1");
    for index in 0..256 {
        fs::write(
            revision.join(format!("asset-{index:03}.txt")),
            vec![b'x'; 16 * 1024],
        )
        .unwrap();
    }
    let cancel = CancellationToken::new();
    let store = fixture.cancelled_store(cancel.clone());
    let selected = vec![(fixture.view.view_id.clone(), 1)];
    let (done, completed) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        done.send(
            store
                .fork_session("session", "fork", &selected)
                .map_err(|error| error.to_string()),
        )
        .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut staged = false;
    while Instant::now() < deadline {
        staged = fs::read_dir(fixture.store.views_root())
            .unwrap()
            .any(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".tmp-fork-")
            });
        if staged {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    cancel.cancel();
    let result = completed.recv_timeout(Duration::from_secs(2));
    worker.join().unwrap();
    assert!(
        staged,
        "the test must observe actual fork staging before Stop"
    );
    assert!(result.unwrap().unwrap_err().contains("cancelled"));
    assert!(!fixture.store.views_root().join("fork").exists());
    assert_eq!(
        fixture.store.list_view_revisions("session").unwrap(),
        [(fixture.view.view_id.clone(), 1)]
    );
    assert!(
        !fs::read_dir(fixture.store.views_root())
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".tmp-fork-"))
    );
}
