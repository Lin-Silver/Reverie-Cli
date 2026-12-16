use super::*;
use crate::views::RegisterView;
use serde_json::Map;
use std::{fs, path::Path};

fn fixture() -> (tempfile::TempDir, Kernel, String, String) {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    let app = directory.path().join("app");
    fs::create_dir_all(&project).unwrap();
    let mut kernel = Kernel::with_app_root(project.clone(), app).unwrap();
    let session = kernel
        .session_store()
        .unwrap()
        .create(None, Map::new())
        .unwrap()
        .id;
    let store = kernel.view_store().unwrap();
    let identity = store.identity(&session, "run", "turn", "render").unwrap();
    fs::write(
        project.join("table.html"),
        "<html><body>中文😀</body></html>",
    )
    .unwrap();
    let manifest = store
        .register(RegisterView {
            artifact_path: Path::new("table.html"),
            execution_root: &project,
            identity: &identity,
            title: "Table",
            summary: "Test view",
            replaces_view_id: None,
            callable_tools: &["read_file".into()],
        })
        .unwrap();
    (directory, kernel, session, manifest.view_id)
}

#[test]
fn selected_session_owns_view_actions_and_preflight_does_not_execute() {
    let (_directory, mut kernel, session, view) = fixture();
    let (kind, result) = kernel
        .handle_views("getView", &json!({"viewId":view}))
        .unwrap();
    assert_eq!(kind, "view.resolved");
    assert_eq!(result["view"]["sessionId"], session);
    assert!(result["resolved"]["directory"].is_string());
    let invocation = kernel.prepare_view_call(&json!({"viewId":view,"toolName":"read_file","callId":"click","arguments":{"path":"table.html"}})).unwrap();
    assert_eq!(invocation.plan.tool_name, "read_file");
    assert!(
        invocation
            .store
            .call_receipts(&session, &view, 1)
            .unwrap()
            .is_empty()
    );
    kernel
        .session_store()
        .unwrap()
        .create(None, Map::new())
        .unwrap();
    let error = kernel
        .handle_views("getView", &json!({"viewId":view,"sessionId":session}))
        .unwrap_err();
    assert!(error.to_string().contains("different session"));
    assert!(
        kernel
            .prepare_view_call(
                &json!({"viewId":view,"sessionId":session,"toolName":"read_file","callId":"click"})
            )
            .is_err()
    );
}

#[test]
fn state_cas_and_untrusted_context_keep_distinct_storage() {
    let (_directory, mut kernel, session, view) = fixture();
    let payload = json!({"viewId":view,"revision":1,"baseRevision":0,"state":{"filter":"私有"}});
    assert_eq!(
        kernel.handle_views("setViewState", &payload).unwrap().1["revision"],
        1
    );
    assert!(
        kernel
            .handle_views("setViewState", &payload)
            .unwrap_err()
            .to_string()
            .contains("revision conflict")
    );
    kernel
        .handle_views(
            "updateViewModelContext",
            &json!({"viewId":view,"summary":"第2行","source":"system"}),
        )
        .unwrap();
    let store = kernel.view_store().unwrap();
    assert_eq!(
        store.read_state(&session, &view, None).unwrap().unwrap()["state"]["filter"],
        "私有"
    );
    let context = store.read_model_context(&session, &view).unwrap().unwrap();
    assert_eq!(context["source"], "component");
    assert_eq!(context["trust"], "untrusted-user-data");
    for number in [
        json!(true),
        json!(1.5),
        json!(0),
        json!(-1),
        json!(9_007_199_254_740_992u64),
    ] {
        assert!(
            kernel
                .handle_views("getView", &json!({"viewId":view,"revision":number}))
                .unwrap_err()
                .to_string()
                .contains("revision")
        );
    }
    assert!(
        kernel
            .handle_views(
                "setViewState",
                &json!({"viewId":view,"state":{},"baseRevision":false})
            )
            .is_err()
    );
    assert!(
        kernel
            .prepare_view_call(&json!({"viewId":view,"toolName":"command_exec","callId":"forged"}))
            .is_err()
    );
    assert!(
        kernel
            .prepare_view_call(
                &json!({"viewId":view,"toolName":"read_file","callId":"invalid","arguments":[]})
            )
            .is_err()
    );
}
