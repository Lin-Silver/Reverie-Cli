use super::*;
use crate::session::SessionStore;

fn seed(store: &mut SessionStore, prefix: &str) -> (String, Vec<Value>) {
    let configuration = json!({"settings":{},"rules":"  原文😀\r\n  "});
    let page = store
        .create(
            Some(prefix),
            serde_json::Map::from_iter([("runtime_config".into(), configuration.clone())]),
        )
        .unwrap();
    for (suffix, state) in [("queued", "queued"), ("lost", "running")] {
        let run = format!("{prefix}-{suffix}");
        store
            .register_run(
                &page.id,
                &run,
                &configuration,
                page.revision,
                "synthetic-execution-root",
                &json!({"prompt":"  exact request 原文😀\r\n  ","owner":prefix}),
            )
            .unwrap();
        if state == "running" {
            store
                .update_run(&page.id, &run, state, 1, None, None)
                .unwrap();
        }
    }
    let runs = store.list_runs(&page.id, 60).unwrap();
    (page.id, runs)
}

async fn recover(host: &KernelHost, payload: Value) -> Reply {
    host.dispatch(
        Request {
            id: json!("recovery-scope"),
            action: "recoverConversationRuns".into(),
            payload,
        },
        Arc::new(|_| {}),
    )
    .await
}

#[tokio::test]
async fn ordinary_recovery_after_assistant_inspection_uses_only_project_storage() {
    let (project, _app, host) = fixture();
    let (project_session, project_runs, project_database) = {
        let mut kernel = lock(&host.kernel).unwrap();
        let store = kernel.session_store().unwrap();
        let (session, runs) = seed(store, "project");
        (session, runs, store.database_path.clone())
    };
    let (assistant_session, assistant_runs, assistant_database) = {
        let mut kernel = lock(&host.kernel).unwrap();
        kernel
            .configure_assistant(&json!({"assistantId":"aio"}))
            .unwrap();
        let store = kernel.session_store().unwrap();
        let (session, runs) = seed(store, "assistant");
        (session, runs, store.database_path.clone())
    };
    let reply = recover(&host, json!({"projectRoot":project.path()})).await;
    assert_eq!(reply.kind, "conversation.runs", "{reply:?}");
    assert_eq!(reply.fields["runs"][0]["id"], "project-queued");
    assert_eq!(reply.fields["runs"].as_array().unwrap().len(), 1);
    let project_read = rusqlite::Connection::open_with_flags(
        project_database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let assistant_read = rusqlite::Connection::open_with_flags(
        assistant_database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let state = |db: &rusqlite::Connection, id: &str| {
        db.query_row("SELECT state FROM task_runs WHERE id=?", [id], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
    };
    assert_eq!(state(&project_read, "project-lost"), "interrupted");
    assert_eq!(state(&assistant_read, "assistant-lost"), "running");
    let mut kernel = lock(&host.kernel).unwrap();
    let store = kernel.session_store().unwrap();
    let recovered = store.list_runs(&project_session, 60).unwrap();
    assert_eq!(
        recovered.iter().find(|run| run["id"] == "project-queued"),
        project_runs
            .iter()
            .find(|run| run["id"] == "project-queued")
    );
    kernel
        .configure_assistant(&json!({"assistantId":"aio"}))
        .unwrap();
    assert_eq!(
        kernel
            .session_store()
            .unwrap()
            .list_runs(&assistant_session, 60)
            .unwrap(),
        assistant_runs
    );
}

#[tokio::test]
async fn explicit_assistant_recovery_does_not_recover_the_last_project_store() {
    let (project, _app, host) = fixture();
    let (assistant_session, assistant_runs) = {
        let mut kernel = lock(&host.kernel).unwrap();
        kernel
            .configure_assistant(&json!({"assistantId":"aio"}))
            .unwrap();
        seed(kernel.session_store().unwrap(), "assistant")
    };
    let (project_session, project_runs) = {
        let mut kernel = lock(&host.kernel).unwrap();
        kernel.configure_assistant(&json!({})).unwrap();
        seed(kernel.session_store().unwrap(), "project")
    };
    let reply = recover(
        &host,
        json!({"assistantId":"aio","projectRoot":project.path()}),
    )
    .await;
    assert_eq!(reply.kind, "conversation.runs", "{reply:?}");
    assert_eq!(reply.fields["runs"][0]["id"], "assistant-queued");
    assert_eq!(reply.fields["runs"].as_array().unwrap().len(), 1);
    let mut kernel = lock(&host.kernel).unwrap();
    let runs = kernel
        .session_store()
        .unwrap()
        .list_runs(&assistant_session, 60)
        .unwrap();
    assert_eq!(
        runs.iter().find(|run| run["id"] == "assistant-queued"),
        assistant_runs
            .iter()
            .find(|run| run["id"] == "assistant-queued")
    );
    assert_eq!(
        runs.iter()
            .find(|run| run["id"] == "assistant-lost")
            .unwrap()["state"],
        "interrupted"
    );
    kernel.configure_assistant(&json!({})).unwrap();
    assert_eq!(
        kernel
            .session_store()
            .unwrap()
            .list_runs(&project_session, 60)
            .unwrap(),
        project_runs
    );
}

#[tokio::test]
async fn unknown_assistant_recovery_rejects_before_mutating_durable_runs() {
    let (_project, _app, host) = fixture();
    let (session, before) = seed(
        lock(&host.kernel).unwrap().session_store().unwrap(),
        "project",
    );
    let reply = recover(&host, json!({"assistantId":"unknown-assistant"})).await;
    assert_eq!(
        reply.kind, "error",
        "Unknown assistant must not recover any store: {reply:?}"
    );
    assert_eq!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .list_runs(&session, 60)
            .unwrap(),
        before
    );
}

#[tokio::test]
async fn assistant_recovery_in_another_workspace_preserves_live_application_runs() {
    let (project, app, host) = fixture();
    let other = tempfile::tempdir().unwrap();
    let snapshot = models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
    crate::modes::aio::AioStore::open(app.path())
        .unwrap()
        .enable(&snapshot)
        .unwrap();
    let pending = host
        .begin_prompt(
            &json!({"assistantId":"aio","sessionId":crate::modes::aio::MAINLINE,
            "projectRoot":project.path(),"runId":"assistant-live-workspace-a",
            "prompt":"  keep live AiO request 原文😀\r\n  ","noIndex":true}),
        )
        .unwrap();
    let (before, database, orphan_session) = {
        let mut store = lock(&pending.run.store).unwrap();
        store
            .set_running_state(&pending.run.session, &pending.run.id, "running")
            .unwrap();
        let (orphan_session, _) = seed(&mut store, "assistant-orphan");
        (
            store.list_runs(&pending.run.session, 60).unwrap(),
            store.database_path.clone(),
            orphan_session,
        )
    };
    let reply = recover(
        &host,
        json!({"assistantId":"aio","projectRoot":other.path()}),
    )
    .await;
    assert_eq!(reply.kind, "conversation.runs", "{reply:?}");
    assert_eq!(reply.fields["runs"].as_array().unwrap().len(), 1);
    assert_eq!(reply.fields["runs"][0]["id"], "assistant-orphan-queued");
    assert_eq!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .database_path,
        database,
        "AiO uses application storage even after the selected workspace changes"
    );
    assert_eq!(
        lock(&pending.run.store)
            .unwrap()
            .list_runs(&pending.run.session, 60)
            .unwrap(),
        before,
        "Recovery in workspace B cannot interrupt the live AiO run owned in workspace A"
    );
    let orphan_runs = lock(&pending.run.store)
        .unwrap()
        .list_runs(&orphan_session, 60)
        .unwrap();
    assert_eq!(
        orphan_runs
            .iter()
            .find(|run| run["id"] == "assistant-orphan-lost")
            .unwrap()["state"],
        "interrupted"
    );
    assert!(!pending.control.cancel.is_cancelled());
    lock(&pending.run.store)
        .unwrap()
        .finish_run(
            &pending.run.session,
            &pending.run.id,
            "cancelled",
            &json!({}),
        )
        .unwrap();
    lock(&host.active).unwrap().remove(&pending.run.id);
}

#[tokio::test]
async fn project_recovery_preserves_live_runs_without_adopting_foreign_run_ids() {
    let (project, _app, host) = fixture();
    let other = tempfile::tempdir().unwrap();
    let (session, _) = seed(
        lock(&host.kernel).unwrap().session_store().unwrap(),
        "project",
    );
    let local = host
        .begin_prompt(
            &json!({"projectRoot":project.path(),"runId":"project-active",
            "prompt":"  local live run 原文\r\n  ","noIndex":true}),
        )
        .unwrap();
    let foreign = host
        .begin_prompt(&json!({"projectRoot":other.path(),"runId":"project-lost",
            "prompt":"  other project live run 原文\r\n  ","noIndex":true}))
        .unwrap();
    let local_before = lock(&local.run.store)
        .unwrap()
        .list_runs(&local.run.session, 60)
        .unwrap();
    let foreign_before = lock(&foreign.run.store)
        .unwrap()
        .list_runs(&foreign.run.session, 60)
        .unwrap();
    let reply = recover(&host, json!({"projectRoot":project.path()})).await;
    assert_eq!(reply.kind, "conversation.runs", "{reply:?}");
    let saved = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .list_runs(&session, 60)
        .unwrap();
    assert_eq!(
        saved
            .iter()
            .find(|run| run["id"] == "project-lost")
            .unwrap()["state"],
        "interrupted",
        "A live run ID in another project cannot own this database's orphaned run."
    );
    assert_eq!(
        lock(&local.run.store)
            .unwrap()
            .list_runs(&local.run.session, 60)
            .unwrap(),
        local_before
    );
    assert_eq!(
        lock(&foreign.run.store)
            .unwrap()
            .list_runs(&foreign.run.session, 60)
            .unwrap(),
        foreign_before
    );
    assert!(!local.control.cancel.is_cancelled());
    assert!(!foreign.control.cancel.is_cancelled());
    for pending in [local, foreign] {
        lock(&pending.run.store)
            .unwrap()
            .finish_run(
                &pending.run.session,
                &pending.run.id,
                "cancelled",
                &json!({}),
            )
            .unwrap();
        lock(&host.active).unwrap().remove(&pending.run.id);
    }
}
