use super::*;
use std::path::Path;

async fn dispatch(host: &KernelHost, action: &str, payload: Value) -> reverie_protocol::Reply {
    host.dispatch(
        Request {
            id: json!(action),
            action: action.into(),
            payload,
        },
        Arc::new(|_| {}),
    )
    .await
}

fn saved(host: &KernelHost, session: &str, run: &str) -> Value {
    lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .list_runs(session, 200)
        .unwrap()
        .into_iter()
        .find(|row| row["id"] == run)
        .unwrap()
}

// Stop at real durable commit boundaries; no SQL proof injection or synthetic recovery state.
fn boundary(
    host: &KernelHost,
    app: &Path,
    session: &str,
    run: &str,
    root: &Path,
    stage: usize,
) -> Option<String> {
    let mut kernel = lock(&host.kernel).unwrap();
    let sessions = kernel.session_store().unwrap();
    let (_, source) = sessions.deferred_recovery(session, run).unwrap().unwrap();
    let ledger = crate::recovery::RecoveryStore::open(app).unwrap();
    let lease = ledger.shared_lease(root).unwrap();
    let revision = sessions.run_revision(session, run).unwrap();
    let mut revision = sessions
        .prepare_queued_root(session, run, revision, &lease)
        .unwrap();
    if stage == 0 {
        return None;
    }
    let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, session).unwrap();
    let checkpoint = ledger
        .prepare_checkpoint(
            &owner,
            run,
            serde_json::to_value(&source.context).unwrap(),
            "Before request",
            source.context.source.message_count.try_into().unwrap(),
        )
        .unwrap();
    if stage >= 2 {
        revision = sessions
            .reference_queued_checkpoint(session, run, revision, &checkpoint.id, false)
            .unwrap();
    }
    if stage >= 3 {
        ledger.bind_checkpoint(&owner, &checkpoint.id, run).unwrap();
    }
    assert_eq!(sessions.run_revision(session, run).unwrap(), revision);
    Some(checkpoint.id)
}

#[tokio::test]
async fn cold_reconciles_fixed_intent_ledger_reference_and_bound_before_ready_without_rebasing() {
    for stage in 0..4 {
        let (project, app, host) = fixture();
        let root = project.path().join("actual-task");
        std::fs::create_dir(&root).unwrap();
        let page = lock(&host.kernel)
            .unwrap()
            .create_session(None, None, None)
            .unwrap();
        let raw = "\u{feff}  boundary 原文😀\r\n  ";
        let original = json!({"prompt":raw,"noIndex":true,"unknown":{"exact":" \r\n "}});
        assert_eq!(
            dispatch(
                &host,
                "queueConversationRun",
                json!({"sessionId":page.id,"runId":"boundary",
            "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
            "request":original,"deferRecoveryBinding":true})
            )
            .await
            .kind,
            "conversation.run"
        );
        let checkpoint = boundary(&host, app.path(), &page.id, "boundary", &root, stage);
        let before = saved(&host, &page.id, "boundary");
        drop(host);
        let cold = KernelHost::new(
            Kernel::with_app_root(project.path().into(), app.path().into()).unwrap(),
        );
        let recovered = dispatch(&cold, "recoverConversationRuns", json!({})).await;
        assert_eq!(recovered.fields["runs"], json!([before.clone()]));
        let start = json!({"sessionId":page.id,"runId":"boundary","executionRoot":root,"prompt":raw,"noIndex":true});
        assert!(
            cold.begin_prompt(&start).is_err(),
            "stage {stage} must not implicitly finish preparation"
        );
        assert_eq!(saved(&cold, &page.id, "boundary"), before);
        let reply = dispatch(
            &cold,
            "updateConversationRun",
            json!({"sessionId":page.id,"runId":"boundary",
            "state":"queued","revision":before["revision"],"executionRoot":root}),
        )
        .await;
        assert_eq!(reply.kind, "conversation.run", "stage {stage}: {reply:?}");
        let ready = saved(&cold, &page.id, "boundary");
        assert_eq!(ready["state"], "queued");
        assert_eq!(ready["request"]["unknown"], original["unknown"]);
        let pending = cold.begin_prompt(&start).unwrap();
        if let Some(checkpoint) = checkpoint {
            assert_eq!(pending.run.recovery.checkpoint_id(), checkpoint);
        }
        let started = saved(&cold, &page.id, "boundary");
        assert_eq!(started["request"]["unknown"], original["unknown"]);
        assert_eq!(started["request"]["prompt"], raw);
        assert!(
            started["request"]
                .get("_native_recovery_deferred")
                .is_none()
        );
        let mut sessions = lock(&pending.run.store).unwrap();
        let actual = sessions.page(&page.id, None, 60).unwrap();
        assert_eq!(actual.total, 1);
        assert_eq!(actual.messages[0]["content"], raw);
        let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
        assert_eq!(
            pending
                .run
                .recovery
                .store
                .checkpoints(&owner)
                .unwrap()
                .len(),
            1
        );
        drop(sessions);
        lock(&pending.run.store)
            .unwrap()
            .finish_run(&page.id, "boundary", "completed", &json!({}))
            .unwrap();
        lock(&cold.active).unwrap().remove("boundary");
        drop(pending);
        assert!(
            crate::recovery::RecoveryStore::open(app.path())
                .unwrap()
                .exclusive_leases(&[root])
                .is_ok()
        );
    }
}

#[tokio::test]
async fn stop_at_each_durable_boundary_preserves_artifacts_without_ready_or_late_start() {
    for stage in 0..4 {
        let (project, app, host) = fixture();
        let root = project.path().join("stopped-task");
        std::fs::create_dir(&root).unwrap();
        let page = lock(&host.kernel)
            .unwrap()
            .create_session(None, None, None)
            .unwrap();
        assert_eq!(
            dispatch(
                &host,
                "queueConversationRun",
                json!({"sessionId":page.id,"runId":"stopped-boundary",
            "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
            "request":{"prompt":"before stop\r\n","noIndex":true},"deferRecoveryBinding":true})
            )
            .await
            .kind,
            "conversation.run"
        );
        let checkpoint = boundary(
            &host,
            app.path(),
            &page.id,
            "stopped-boundary",
            &root,
            stage,
        );
        let current = saved(&host, &page.id, "stopped-boundary");
        assert_eq!(
            dispatch(
                &host,
                "updateConversationRun",
                json!({"sessionId":page.id,"runId":"stopped-boundary",
            "state":"cancelled","revision":current["revision"]})
            )
            .await
            .kind,
            "conversation.run"
        );
        let stopped = saved(&host, &page.id, "stopped-boundary");
        let late = dispatch(
            &host,
            "updateConversationRun",
            json!({"sessionId":page.id,"runId":"stopped-boundary",
            "state":"queued","revision":stopped["revision"],"executionRoot":root}),
        )
        .await;
        assert_eq!(late.kind, "error");
        assert_eq!(saved(&host, &page.id, "stopped-boundary"), stopped);
        assert!(
            host.begin_prompt(
                &json!({"sessionId":page.id,"runId":"stopped-boundary","executionRoot":root,
            "prompt":"before stop\r\n","noIndex":true})
            )
            .is_err()
        );
        let mut kernel = lock(&host.kernel).unwrap();
        let sessions = kernel.session_store().unwrap();
        assert_eq!(sessions.page(&page.id, None, 60).unwrap().total, 0);
        let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
        let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
        let actual = ledger
            .checkpoint_for_run(&owner, "stopped-boundary")
            .unwrap();
        assert_eq!(actual.as_ref().map(|item| &item.id), checkpoint.as_ref());
        if let Some(actual) = actual {
            assert_eq!(actual.state, if stage == 3 { "bound" } else { "prepared" });
        }
        assert!(ledger.exclusive_leases(&[root]).is_ok());
    }
}

#[tokio::test]
async fn replaced_directory_is_refused_for_both_fixed_intent_and_ready_cold_queue() {
    for ready in [false, true] {
        let (project, app, host) = fixture();
        let root = project.path().join("original-task");
        std::fs::create_dir(&root).unwrap();
        let page = lock(&host.kernel)
            .unwrap()
            .create_session(None, None, None)
            .unwrap();
        let queued = dispatch(
            &host,
            "queueConversationRun",
            json!({"sessionId":page.id,"runId":"replace-root",
            "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
            "request":{"prompt":"root identity","noIndex":true},"deferRecoveryBinding":true}),
        )
        .await;
        assert_eq!(queued.kind, "conversation.run");
        if ready {
            assert_eq!(
                dispatch(
                    &host,
                    "updateConversationRun",
                    json!({"sessionId":page.id,"runId":"replace-root",
                "state":"queued","revision":queued.fields["revision"],"executionRoot":root})
                )
                .await
                .kind,
                "conversation.run"
            );
        } else {
            boundary(&host, app.path(), &page.id, "replace-root", &root, 0);
        }
        let before = saved(&host, &page.id, "replace-root");
        drop(host);
        std::fs::rename(&root, project.path().join("retained-original")).unwrap();
        std::fs::create_dir(&root).unwrap();
        let cold = KernelHost::new(
            Kernel::with_app_root(project.path().into(), app.path().into()).unwrap(),
        );
        assert_eq!(
            dispatch(
                &cold,
                "updateConversationRun",
                json!({"sessionId":page.id,"runId":"replace-root",
            "state":"queued","revision":before["revision"],"executionRoot":root})
            )
            .await
            .kind,
            "error"
        );
        assert!(
            cold.begin_prompt(
                &json!({"sessionId":page.id,"runId":"replace-root","executionRoot":root,
            "prompt":"root identity","noIndex":true})
            )
            .is_err()
        );
        assert_eq!(saved(&cold, &page.id, "replace-root"), before);
        let mut kernel = lock(&cold.kernel).unwrap();
        let sessions = kernel.session_store().unwrap();
        assert_eq!(sessions.page(&page.id, None, 60).unwrap().total, 0);
        let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
        assert_eq!(
            crate::recovery::RecoveryStore::open(app.path())
                .unwrap()
                .checkpoints(&owner)
                .unwrap()
                .len(),
            usize::from(ready)
        );
    }
}

#[tokio::test]
async fn changed_history_and_tampered_managed_source_do_not_rebase_a_deferred_queue() {
    for history in [false, true] {
        let (project, app, host) = fixture();
        let root = project.path().join("source-task");
        std::fs::create_dir(&root).unwrap();
        let page = lock(&host.kernel)
            .unwrap()
            .create_session(None, None, None)
            .unwrap();
        let queued = dispatch(
            &host,
            "queueConversationRun",
            json!({"sessionId":page.id,"runId":"changed-source",
            "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
            "request":{"prompt":"exact original","noIndex":true},"deferRecoveryBinding":true}),
        )
        .await;
        assert_eq!(queued.kind, "conversation.run");
        let before = saved(&host, &page.id, "changed-source");
        {
            let mut kernel = lock(&host.kernel).unwrap();
            let sessions = kernel.session_store().unwrap();
            if history {
                sessions
                    .append(
                        &page.id,
                        "actual-history-change",
                        &[json!({"role":"user","content":"later original history\r\n"})],
                    )
                    .unwrap();
            } else {
                let (_, native) = sessions
                    .deferred_recovery(&page.id, "changed-source")
                    .unwrap()
                    .unwrap();
                std::fs::write(&native.context.path, b"changed managed checkpoint").unwrap();
            }
        }
        assert_eq!(
            dispatch(
                &host,
                "updateConversationRun",
                json!({"sessionId":page.id,"runId":"changed-source",
            "state":"queued","revision":queued.fields["revision"],"executionRoot":root})
            )
            .await
            .kind,
            "error"
        );
        assert_eq!(saved(&host, &page.id, "changed-source"), before);
        assert!(
            host.begin_prompt(
                &json!({"sessionId":page.id,"runId":"changed-source","executionRoot":root,
            "prompt":"exact original","noIndex":true})
            )
            .is_err()
        );
        let mut kernel = lock(&host.kernel).unwrap();
        let sessions = kernel.session_store().unwrap();
        assert_eq!(
            sessions.page(&page.id, None, 60).unwrap().total,
            i64::from(history)
        );
        let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
        assert!(
            crate::recovery::RecoveryStore::open(app.path())
                .unwrap()
                .checkpoint_for_run(&owner, "changed-source")
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn legacy_native_looking_json_and_public_array_event_cannot_authorize_preparation_or_start() {
    let (project, app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    assert_eq!(
        dispatch(
            &host,
            "queueConversationRun",
            json!({"sessionId":page.id,"runId":"actual-native",
        "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "request":{"prompt":"original","noIndex":true},"deferRecoveryBinding":true})
        )
        .await
        .kind,
        "conversation.run"
    );
    let actual = saved(&host, &page.id, "actual-native");
    {
        let mut kernel = lock(&host.kernel).unwrap();
        let sessions = kernel.session_store().unwrap();
        sessions
            .register_run(
                &page.id,
                "legacy-forged",
                &page.metadata["runtime_config"],
                page.revision,
                project.path().to_str().unwrap(),
                &actual["request"],
            )
            .unwrap();
        sessions
            .append(&page.id, "native-queued-recovery:legacy-forged", &[])
            .unwrap();
    }
    let before = saved(&host, &page.id, "legacy-forged");
    assert!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .deferred_recovery(&page.id, "legacy-forged")
            .unwrap_err()
            .to_string()
            .contains("matching native source event")
    );
    assert_eq!(
        dispatch(
            &host,
            "updateConversationRun",
            json!({"sessionId":page.id,"runId":"legacy-forged",
        "state":"queued","revision":before["revision"],"executionRoot":project.path()})
        )
        .await
        .kind,
        "error"
    );
    assert!(
        host.begin_prompt(
            &json!({"sessionId":page.id,"runId":"legacy-forged","executionRoot":project.path(),
        "prompt":"original","noIndex":true})
        )
        .is_err()
    );
    let mut kernel = lock(&host.kernel).unwrap();
    let sessions = kernel.session_store().unwrap();
    let mut request = actual["request"].clone();
    request["executionRoot"] = json!(project.path());
    assert!(
        sessions
            .begin_run(
                &page.id,
                "legacy-forged",
                &page.metadata["runtime_config"],
                page.revision,
                &request,
                &json!({"role":"user","content":"original"})
            )
            .is_err()
    );
    assert_eq!(sessions.page(&page.id, None, 60).unwrap().total, 0);
    let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
    assert!(
        crate::recovery::RecoveryStore::open(app.path())
            .unwrap()
            .checkpoints(&owner)
            .unwrap()
            .is_empty()
    );
    drop(kernel);
    assert_eq!(saved(&host, &page.id, "legacy-forged"), before);
}

#[tokio::test]
async fn paused_prestart_requires_explicit_queued_cas_and_cannot_claim_native_running() {
    let (project, _app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let queued = dispatch(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,"runId":"paused-before-start",
        "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "request":{"prompt":"paused original","noIndex":true},"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run");
    let paused = dispatch(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"paused-before-start",
        "state":"paused","revision":queued.fields["revision"]}),
    )
    .await;
    assert_eq!(paused.kind, "conversation.run");
    assert_eq!(
        dispatch(
            &host,
            "updateConversationRun",
            json!({"sessionId":page.id,"runId":"paused-before-start",
        "state":"queued","revision":paused.fields["revision"],"executionRoot":project.path()})
        )
        .await
        .kind,
        "error"
    );
    let resumed = dispatch(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"paused-before-start",
        "state":"queued","revision":paused.fields["revision"]}),
    )
    .await;
    assert_eq!(resumed.kind, "conversation.run");
    let ready = dispatch(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"paused-before-start",
        "state":"queued","revision":resumed.fields["revision"],"executionRoot":project.path()}),
    )
    .await;
    assert_eq!(ready.kind, "conversation.run");
    let before = saved(&host, &page.id, "paused-before-start");
    for state in ["running", "verifying"] {
        assert_eq!(
            dispatch(
                &host,
                "updateConversationRun",
                json!({"sessionId":page.id,"runId":"paused-before-start",
            "state":state,"revision":ready.fields["revision"]})
            )
            .await
            .kind,
            "error"
        );
    }
    assert_eq!(saved(&host, &page.id, "paused-before-start"), before);
    assert_eq!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .page(&page.id, None, 60)
            .unwrap()
            .total,
        0
    );
}
