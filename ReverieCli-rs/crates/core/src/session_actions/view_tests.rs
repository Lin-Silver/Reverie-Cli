use super::*;
use crate::views::{RegisterView, ViewStore};
use serde_json::Map;
use std::{fs, path::Path};

fn fixture() -> (tempfile::TempDir, Kernel, String, String) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let mut kernel = Kernel::with_app_root(project.clone(), root.path().join("app")).unwrap();
    let session = kernel
        .session_store()
        .unwrap()
        .create(None, Map::new())
        .unwrap()
        .id;
    fs::write(project.join("table.html"), "<html>Original bytes</html>").unwrap();
    let store = kernel.view_store().unwrap();
    let identity = store
        .identity(&session, "origin", "turn", "render")
        .unwrap();
    let view = store
        .register(RegisterView {
            artifact_path: Path::new("table.html"),
            execution_root: &project,
            identity: &identity,
            title: "Table",
            summary: "Reference",
            replaces_view_id: None,
            callable_tools: &[],
        })
        .unwrap();
    kernel.session_store().unwrap().append(&session,"seed",&[
        json!({"role":"user","content":"Keep original"}),
        json!({"role":"tool","name":"render_view","content":format!("view_id={}, revision=1",view.view_id)}),
    ]).unwrap();
    (root, kernel, session, view.view_id)
}

#[test]
fn view_lifecycle_fork_and_rewind_follow_the_complete_raw_transcript() {
    let (_root, mut kernel, session, view) = fixture();
    let revision = kernel
        .session_store()
        .unwrap()
        .page(&session, None, 1)
        .unwrap()
        .revision;
    let forked = kernel
        .handle_transcript(
            "forkSession",
            &json!({"sessionId":session,"revision":revision,"messageCount":2}),
        )
        .unwrap()
        .1;
    let target = forked["session"]["id"].as_str().unwrap();
    let store = kernel.view_store().unwrap();
    assert!(
        store.resolve_view(target, &view, Some(1)).is_ok(),
        "The fork lost a view referenced by its raw transcript"
    );
    kernel
        .handle_transcript(
            "rewindSession",
            &json!({"sessionId":session,"revision":revision,"messageCount":1,"confirmed":true}),
        )
        .unwrap();
    assert!(
        store.resolve_view(&session, &view, None).is_err(),
        "A rewound-away view remains visible"
    );
    assert!(
        store.resolve_view(target, &view, None).is_ok(),
        "Rewinding source changed the independent fork"
    );
}

#[test]
fn view_lifecycle_deleted_session_cannot_resolve_retained_view_bytes() {
    let (_root, mut kernel, session, view) = fixture();
    let store = ViewStore::new(&kernel.project_root, &kernel.project_data_dir).unwrap();
    let reply = kernel.dispatch(reverie_protocol::Request {
        id: json!(1),
        action: "deleteSession".into(),
        payload: json!({"sessionId":session,"confirmed":true}),
    });
    assert_ne!(reply.kind, "error", "{reply:?}");
    assert!(
        store.resolve_view(&session, &view, None).is_err(),
        "Deleted session still exposes a view"
    );
}

#[test]
fn deletion_initialization_failure_discloses_the_committed_database_boundary() {
    let (_root, mut kernel, session, _view) = fixture();
    let views = kernel.project_data_dir.join("views");
    let preserved = kernel.project_data_dir.join("views-preserved");
    fs::rename(&views, &preserved).unwrap();
    fs::write(&views, "Preserve the conflicting original bytes").unwrap();
    let error = kernel
        .handle_delete_sessions(
            "deleteSession",
            &json!({"sessionId":session,"confirmed":true}),
            &CancellationToken::new(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("already committed"), "{error}");
    assert_eq!(
        kernel
            .session_store()
            .unwrap()
            .db
            .query_row(
                "SELECT deleted FROM conversations WHERE id=?",
                [&session],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        fs::read_to_string(&views).unwrap(),
        "Preserve the conflicting original bytes"
    );
    assert!(preserved.join(session).is_dir());
}
