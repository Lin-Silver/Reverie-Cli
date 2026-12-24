use super::*;

fn finish(host: &KernelHost, pending: PendingRun, state: &str) {
    lock(&pending.run.store)
        .unwrap()
        .finish_run(&pending.run.session, &pending.run.id, state, &json!({}))
        .unwrap();
    lock(&host.active).unwrap().remove(&pending.run.id);
    drop(pending);
}

async fn request(host: &KernelHost, action: &str, payload: Value) -> reverie_protocol::Reply {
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

fn task(host: &KernelHost, session: &str, run: &str) -> Value {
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

#[tokio::test]
async fn desktop_workspace_skill_pin_follows_the_bound_task_checkout_only() {
    use std::{fs, process::Command};

    let (project, _app, host) = fixture();
    let repo = crate::config::canonical_project(project.path()).unwrap();
    let root = repo.join("nested");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&repo)
            .args(["-c", "core.hooksPath=", "-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init"]);
    let file = ".agents/skills/desktop-native-skill/SKILL.md";
    fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    fs::write(root.join(file), "---\nname: desktop-native-skill\ndescription: Native desktop skills fixture.\n---\nDesktop instructions preserve their original source.\n").unwrap();
    git(&["add", "-f", "--", "nested"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@localhost",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Fixture",
    ]);
    let pin = request(
        &host,
        "pinSkill",
        json!({"projectRoot":root,"skill":"desktop-native-skill","draft":true}),
    )
    .await;
    assert_eq!(pin.fields["status"], "pinned", "{pin:?}");
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let original = page.metadata["pinned_skill_bindings"].clone();
    assert_eq!(original["desktop-native-skill"]["scope"], "Workspace");
    let id = "044d999a-c828-4423-9f28-f54e2012217b";
    let mut payload = json!({"projectRoot":root,"sessionId":page.id,"runId":id,
        "prompt":"QUESTION","configuration":page.metadata["runtime_config"],"hostManaged":true,"noIndex":true});
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,
        "runId":id,"configuration":payload["configuration"],"configurationRevision":page.revision,
        "request":payload,"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let relative = format!(".reverie/worktrees/task-{id}");
    git(&["worktree", "add", "--detach", &relative, "HEAD"]);
    let tree = repo.join(relative).join("nested");
    let bound = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":id,
        "state":"queued","revision":queued.fields["revision"],"executionRoot":tree}),
    )
    .await;
    assert_eq!(bound.kind, "conversation.run", "{bound:?}");
    payload["executionRoot"] = json!(tree);
    let pending = host.begin_prompt(&payload).unwrap();
    let run = &pending.run;
    let (instructions, loaded) = lock(&run.skills)
        .unwrap()
        .guidance_bound(&run.skill_pins, &run.prompt)
        .unwrap();
    assert!(instructions.contains("Desktop instructions preserve their original source."));
    assert_eq!(loaded[0]["name"], "desktop-native-skill");
    let args =
        json!({"operation":"inspect","skill_name":"desktop-native-skill","force_refresh":true});
    let call = ToolCall {
        id: "inspect".into(),
        name: "skill_lookup".into(),
        arguments: args.to_string(),
    };
    let lookup = host
        .tool(run, &pending.control, &call, &args, &|_| {})
        .await
        .unwrap();
    assert_eq!(lookup.data["pinned"], true);
    assert_eq!(
        lookup.data["path"],
        json!(tree.join(file).canonicalize().unwrap())
    );
    fs::write(
        tree.join(file),
        "---\nname: desktop-native-skill\n---\nOTHER_BODY",
    )
    .unwrap();
    let error = host
        .tool(run, &pending.control, &call, &args, &|_| {})
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("no matching source binding"));
    fs::copy(root.join(file), tree.join(file)).unwrap();
    let saved = lock(&run.store)
        .unwrap()
        .page(&run.session, None, 1)
        .unwrap();
    assert_eq!(saved.metadata["pinned_skill_bindings"], original);
    assert_eq!(
        saved.metadata["runtime_config"]["pinned_skill_bindings"],
        original
    );
    finish(&host, pending, "completed");

    // A caller-supplied execution root and hostManaged flag cannot establish ownership.
    payload["runId"] = json!("unbound");
    let pending = host.begin_prompt(&payload).unwrap();
    let run = &pending.run;
    assert!(
        lock(&run.skills)
            .unwrap()
            .guidance_bound(&run.skill_pins, &run.prompt)
            .is_err()
    );
    finish(&host, pending, "failed");
}

#[tokio::test]
async fn deferred_queue_persists_raw_input_without_binding_the_provisional_project_root() {
    let (project, app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let raw = "\u{feff}  queued 原文😀\r\n  ";
    let original = json!({"prompt":raw,"noIndex":true,"unknown":{"exact":" \r\n "}});
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,
        "runId":"deferred-root","configuration":page.metadata["runtime_config"],
        "configurationRevision":page.revision,"request":original,"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let saved = task(&host, &page.id, "deferred-root");
    assert_eq!(saved["state"], "queued");
    assert_eq!(saved["request"]["prompt"], raw);
    assert_eq!(saved["request"]["unknown"], original["unknown"]);
    assert!(
        saved["request"]
            .get("_native_recovery_checkpoint")
            .is_none(),
        "An unprepared durable queue must not bind the project as its final execution root"
    );
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    let database = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .database_path
        .clone();
    let owner = crate::recovery::RecoveryOwner::new(&database, &page.id).unwrap();
    assert!(
        ledger
            .checkpoint_for_run(&owner, "deferred-root")
            .unwrap()
            .is_none()
    );
    assert!(
        ledger
            .exclusive_leases(&[project.path().to_path_buf()])
            .is_ok()
    );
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
    let recovered = request(&host, "recoverConversationRuns", json!({})).await;
    assert!(recovered.fields["runs"].as_array().unwrap().iter().any(|row|
        row["id"] == "deferred-root" && row["revision"] == queued.fields["revision"]));
}

#[tokio::test]
async fn deferred_queue_refuses_host_start_before_final_root_is_prepared_without_appending_user() {
    let (_project, _app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let queued = request(&host, "queueConversationRun", json!({"sessionId":page.id,
        "runId":"deferred-not-ready","configuration":page.metadata["runtime_config"],
        "configurationRevision":page.revision,"request":{"prompt":"exact not-ready\r\n","noIndex":true},
        "deferRecoveryBinding":true})).await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let before = task(&host, &page.id, "deferred-not-ready");
    let pending = host.begin_prompt(&json!({"sessionId":page.id,"runId":"deferred-not-ready",
        "prompt":"exact not-ready\r\n","noIndex":true}));
    assert!(
        pending.is_err(),
        "The original new-run fallback cannot execute an unprepared deferred queue"
    );
    assert_eq!(task(&host, &page.id, "deferred-not-ready"), before);
    assert!(lock(&host.active).unwrap().is_empty());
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

#[tokio::test]
async fn deferred_queue_prepares_one_final_root_while_queued_and_rejects_revision_or_root_rebinding()
 {
    let (project, app, host) = fixture();
    let actual = project.path().join("retained-task");
    std::fs::create_dir(&actual).unwrap();
    let foreign = project.path().join("other-task");
    std::fs::create_dir(&foreign).unwrap();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let raw = "  original final-root request\r\n原文🙂  ";
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,
        "runId":"deferred-bind","configuration":page.metadata["runtime_config"],
        "configurationRevision":page.revision,"request":{"prompt":raw,"noIndex":true},
        "deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let prepare = json!({"sessionId":page.id,"runId":"deferred-bind","state":"queued",
        "revision":queued.fields["revision"],"executionRoot":actual});
    let bound = request(&host, "updateConversationRun", prepare.clone()).await;
    assert_eq!(bound.kind, "conversation.run", "{bound:?}");
    let saved = task(&host, &page.id, "deferred-bind");
    assert_eq!(saved["state"], "queued");
    assert_eq!(saved["revision"], bound.fields["revision"]);
    assert_eq!(
        std::path::Path::new(saved["execution_root"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        actual.canonicalize().unwrap()
    );
    assert_eq!(saved["request"]["prompt"], raw);
    assert!(saved["request"].get("_native_started").is_none());
    let checkpoint = saved["request"]["_native_recovery_checkpoint"]
        .as_str()
        .expect("Final-root preparation must commit its exact checkpoint");
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    let database = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .database_path
        .clone();
    let owner = crate::recovery::RecoveryOwner::new(&database, &page.id).unwrap();
    let original = ledger
        .checkpoint_for_run(&owner, "deferred-bind")
        .unwrap()
        .unwrap();
    assert_eq!(original.id, checkpoint);
    assert_eq!(original.state, "bound");
    assert_eq!(ledger.checkpoints(&owner).unwrap().len(), 1);
    assert!(
        ledger
            .exclusive_leases(std::slice::from_ref(&actual))
            .is_err()
    );
    assert!(
        ledger
            .exclusive_leases(&[project.path().to_path_buf()])
            .is_ok()
    );
    assert_eq!(
        request(&host, "updateConversationRun", prepare).await.kind,
        "error",
        "A lost reply requires real revision readback"
    );
    let changed = json!({"sessionId":page.id,"runId":"deferred-bind","state":"queued",
        "revision":bound.fields["revision"],"executionRoot":foreign});
    assert_eq!(
        request(&host, "updateConversationRun", changed).await.kind,
        "error"
    );
    assert_eq!(task(&host, &page.id, "deferred-bind"), saved);
    let recovered = request(&host, "recoverConversationRuns", json!({})).await;
    assert!(
        recovered.fields["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "deferred-bind")
    );
    let pending = host
        .begin_prompt(&json!({"sessionId":page.id,"runId":"deferred-bind",
        "executionRoot":actual,"prompt":raw,"noIndex":true}))
        .unwrap();
    assert_eq!(pending.run.recovery.checkpoint_id(), original.id);
    let started = task(&host, &page.id, "deferred-bind");
    assert_eq!(started["state"], "running");
    assert_eq!(started["request"]["_native_started"], true);
    let page = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .page(&page.id, None, 60)
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.messages[0]["content"], raw);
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
    drop(pending);
    assert!(
        ledger
            .exclusive_leases(std::slice::from_ref(&actual))
            .is_ok()
    );
}

#[tokio::test]
async fn deferred_queue_rejects_malformed_intent_and_caller_native_proof_before_registration() {
    let (_project, _app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let payload = json!({"sessionId":page.id,"runId":"malformed-deferred",
        "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "request":{"prompt":"exact original"},"deferRecoveryBinding":true});
    let mut malformed = payload.clone();
    malformed["deferRecoveryBinding"] = json!("true");
    assert_eq!(
        request(&host, "queueConversationRun", malformed).await.kind,
        "error"
    );
    for key in [
        "_native_recovery_deferred",
        "_native_recovery_checkpoint",
        "_native_started",
    ] {
        let mut forged = payload.clone();
        forged["request"][key] = json!({"ready":true,"fake":"caller"});
        assert_eq!(
            request(&host, "queueConversationRun", forged).await.kind,
            "error",
            "{key}"
        );
    }
    assert!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .list_runs(&page.id, 200)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deferred_queue_terminal_wins_over_late_preparation_without_a_checkpoint_or_user_row() {
    let (project, app, host) = fixture();
    let actual = project.path().join("late-task");
    std::fs::create_dir(&actual).unwrap();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,"runId":"stopped-deferred",
        "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "request":{"prompt":"  original before Stop\r\n  "},"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let stopped = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"stopped-deferred",
        "state":"cancelled","revision":queued.fields["revision"]}),
    )
    .await;
    assert_eq!(stopped.kind, "conversation.run", "{stopped:?}");
    let before = task(&host, &page.id, "stopped-deferred");
    let late = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"stopped-deferred",
        "state":"queued","revision":stopped.fields["revision"],"executionRoot":actual}),
    )
    .await;
    assert_eq!(late.kind, "error");
    assert_eq!(task(&host, &page.id, "stopped-deferred"), before);
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    let database = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .database_path
        .clone();
    let owner = crate::recovery::RecoveryOwner::new(&database, &page.id).unwrap();
    assert!(
        ledger
            .checkpoint_for_run(&owner, "stopped-deferred")
            .unwrap()
            .is_none()
    );
    assert!(ledger.exclusive_leases(&[actual]).is_ok());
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

#[tokio::test]
async fn deferred_queue_cold_ready_reuses_the_original_root_checkpoint_and_full_request_once() {
    let (project, app, host) = fixture();
    let actual = project.path().join("retained-cold-task");
    std::fs::create_dir(&actual).unwrap();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let raw = "\u{feff}  cold original\r\n😀  ";
    let original = json!({"prompt":raw,"noIndex":true,"unknown":{"exact":"\r\n 原文 "}});
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,"runId":"cold-deferred",
        "configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "request":original,"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let ready = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"cold-deferred",
        "state":"queued","revision":queued.fields["revision"],"executionRoot":actual}),
    )
    .await;
    assert_eq!(ready.kind, "conversation.run", "{ready:?}");
    let before = task(&host, &page.id, "cold-deferred");
    let checkpoint = before["request"]["_native_recovery_checkpoint"].clone();
    drop(host);
    let cold =
        KernelHost::new(Kernel::with_app_root(project.path().into(), app.path().into()).unwrap());
    let recovered = request(&cold, "recoverConversationRuns", json!({})).await;
    let saved = recovered.fields["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "cold-deferred")
        .unwrap();
    assert_eq!(saved, &before);
    assert_eq!(saved["request"]["unknown"], original["unknown"]);
    let pending = cold
        .begin_prompt(&json!({"sessionId":page.id,"runId":"cold-deferred",
        "executionRoot":actual,"prompt":raw,"noIndex":true}))
        .unwrap();
    assert_eq!(
        pending.run.recovery.checkpoint_id(),
        checkpoint.as_str().unwrap()
    );
    let started = task(&cold, &page.id, "cold-deferred");
    assert_eq!(started["request"]["unknown"], original["unknown"]);
    assert_eq!(started["request"]["prompt"], raw);
    assert_eq!(started["request"]["_native_started"], true);
    assert!(cold.begin_prompt(&json!({"sessionId":page.id,"runId":"cold-deferred","executionRoot":actual,"prompt":raw})).is_err());
    assert_eq!(
        lock(&cold.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .page(&page.id, None, 60)
            .unwrap()
            .total,
        1
    );
    finish(&cold, pending, "completed");
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    let database = lock(&cold.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .database_path
        .clone();
    let owner = crate::recovery::RecoveryOwner::new(&database, &page.id).unwrap();
    assert_eq!(ledger.checkpoints(&owner).unwrap().len(), 1);
    assert!(ledger.exclusive_leases(&[actual]).is_ok());
}

#[tokio::test]
async fn deferred_acceptance_wrapper_verifies_without_starting_it_and_cold_recovers_as_interrupted()
{
    let (project, _app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let acceptance = "Inspect the exact original output.\r\n保留原文";
    let prompt = format!(
        "Verify this task against its acceptance conditions: {acceptance}. Inspect the actual artifacts in the execution directory and tool evidence. For exact text, encoding or line-ending conditions, read the complete file with native file_ops read and inspect its byte size with file_ops info; line-numbered search snippets and creation acknowledgements are insufficient. Report unmet conditions. Return only a JSON object {{\"passed\":true|false,\"evidence\":\"specific observed evidence\"}}."
    );
    let prior = host.begin_prompt(&json!({"sessionId":page.id,"runId":"prior-review",
        "projectRoot":project.path(),"executionRoot":project.path(),"prompt":prompt,"noIndex":true})).unwrap();
    finish(&host, prior, "interrupted");
    let current = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .page(&page.id, None, 60)
        .unwrap();
    let original = json!({"sessionId":page.id,"runId":"acceptance-wrapper","projectRoot":project.path(),
        "configuration":page.metadata["runtime_config"],"hostManaged":true,"freshSession":false,
        "runType":"prompt","acceptance":acceptance,"acceptanceResumeFrom":"prior-review","noIndex":true});
    let queued = request(
        &host,
        "queueConversationRun",
        json!({"sessionId":page.id,"runId":"acceptance-wrapper",
        "configuration":page.metadata["runtime_config"],"configurationRevision":current.revision,
        "request":original,"deferRecoveryBinding":true}),
    )
    .await;
    assert_eq!(queued.kind, "conversation.run", "{queued:?}");
    let ready = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"acceptance-wrapper",
        "state":"queued","revision":queued.fields["revision"],"executionRoot":project.path()}),
    )
    .await;
    assert_eq!(ready.kind, "conversation.run", "{ready:?}");
    let verifying = request(
        &host,
        "updateConversationRun",
        json!({"sessionId":page.id,"runId":"acceptance-wrapper",
        "state":"verifying","revision":ready.fields["revision"]}),
    )
    .await;
    assert_eq!(verifying.kind, "conversation.run", "{verifying:?}");
    let mut child = original.clone();
    child["runId"] = json!("acceptance-wrapper-review");
    child["hostManaged"] = json!(false);
    child["runType"] = json!("review");
    child["promptAlreadySaved"] = json!(false);
    child["prompt"] = json!(prompt);
    child["executionRoot"] = json!(project.path());
    let pending = host.begin_resume(&child).unwrap();
    let wrapper = task(&host, &page.id, "acceptance-wrapper");
    assert_eq!(wrapper["state"], "verifying");
    assert!(wrapper["request"].get("_native_started").is_none());
    assert!(wrapper["request"].get("prompt").is_none());
    assert_eq!(
        task(&host, &page.id, "acceptance-wrapper-review")["request"]["prompt"],
        prompt
    );
    assert_eq!(
        lock(&host.kernel)
            .unwrap()
            .session_store()
            .unwrap()
            .page(&page.id, None, 60)
            .unwrap()
            .total,
        1
    );
    finish(&host, pending, "interrupted");
    let recovered = request(&host, "recoverConversationRuns", json!({})).await;
    assert_eq!(recovered.kind, "conversation.runs", "{recovered:?}");
    assert!(recovered.fields["runs"].as_array().unwrap().is_empty());
    assert_eq!(
        task(&host, &page.id, "acceptance-wrapper")["state"],
        "interrupted"
    );
    assert_eq!(
        task(&host, &page.id, "acceptance-wrapper-review")["state"],
        "interrupted"
    );
}
