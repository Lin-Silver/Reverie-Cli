use super::*;

#[test]
fn acceptance_resume_allows_only_its_registered_host_wrapper() {
    let acceptance = "Inspect the exact original artifact";
    let prompt = format!(
        "Verify this task against its acceptance conditions: {acceptance}. Inspect the actual artifacts in the execution directory and tool evidence. For exact text, encoding or line-ending conditions, read the complete file with native file_ops read and inspect its byte size with file_ops info; line-numbered search snippets and creation acknowledgements are insufficient. Report unmet conditions. Return only a JSON object {{\"passed\":true|false,\"evidence\":\"specific observed evidence\"}}."
    );
    let user = json!({"role":"user","content":prompt});
    for problem in [
        "valid",
        "another active run",
        "native parent",
        "wrong configuration",
        "wrong root",
        "wrong assistant",
        "wrong acceptance",
        "wrong state",
        "parent prompt",
        "wrong run type",
    ] {
        let (_directory, mut store, id) = fixture(&user);
        let before = store.context_snapshot(&id).unwrap();
        let configuration = before.metadata["runtime_config"].clone();
        let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
        let mut parent = json!({"sessionId":id,"runId":"host-resume","projectRoot":root,"configuration":configuration,"hostManaged":true,"runType":"prompt","acceptance":acceptance});
        let request = json!({"sessionId":id,"runId":"host-resume-review","projectRoot":root,"executionRoot":root,"configuration":configuration,"hostManaged":false,"runType":"review","acceptance":acceptance,"promptAlreadySaved":false,"prompt":prompt});
        match problem {
            "native parent" => parent["_native_started"] = json!(true),
            "wrong configuration" => parent["configuration"] = json!({"mode":"atlas"}),
            "wrong root" => parent["projectRoot"] = json!("another-root"),
            "wrong assistant" => parent["assistantId"] = json!("aio"),
            "wrong acceptance" => parent["acceptance"] = json!("another condition"),
            "parent prompt" => parent["prompt"] = json!("another task"),
            "wrong run type" => parent["runType"] = json!("another-type"),
            _ => {}
        }
        store
            .register_run(
                &id,
                "host-resume",
                &configuration,
                before.source.revision,
                &root,
                &parent,
            )
            .unwrap();
        store
            .update_run(
                &id,
                "host-resume",
                if problem == "wrong state" {
                    "queued"
                } else {
                    "running"
                },
                1,
                None,
                None,
            )
            .unwrap();
        if problem == "another active run" {
            store
                .register_run(
                    &id,
                    "unrelated-active",
                    &configuration,
                    before.source.revision,
                    &root,
                    &json!({}),
                )
                .unwrap();
        }
        let runs = store.list_runs(&id, 10).unwrap();
        let result = store.begin_resumed_run(
            &before.source,
            0,
            "host-resume-review",
            &configuration,
            &request,
            &user,
        );
        if problem == "valid" {
            result.unwrap();
            let after = store.context_snapshot(&id).unwrap();
            assert_eq!(after.records, before.records);
            assert_eq!(after.source.revision, before.source.revision + 1);
            assert_eq!(store.list_runs(&id, 10).unwrap().len(), 2);
        } else {
            assert!(result.is_err(), "{problem}");
            assert_eq!(
                store.context_snapshot(&id).unwrap().source,
                before.source,
                "{problem}"
            );
            assert_eq!(store.list_runs(&id, 10).unwrap(), runs, "{problem}");
        }
    }
}

#[test]
fn review_aio_native_resume_rejects_a_replaced_execution_root_without_mutation() {
    for branch in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let execution = tempfile::tempdir().unwrap();
        let foreign = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_assistant(directory.path()).unwrap();
        let configuration = json!({"settings":{"mode":"aio"}});
        let mut metadata = Map::from_iter([("runtime_config".into(), configuration.clone())]);
        if branch {
            metadata.insert("workspace_path".into(), json!(project.path()));
            metadata.insert("parent".into(), json!("aio-mainline"));
            metadata.insert("task_id".into(), json!("original-task"));
        }
        let page = store.create(None, metadata).unwrap();
        let user = json!({"role":"user","content":"Preserve original execution\r\n😀"});
        let mut request = json!({"assistantId":"aio","sessionId":page.id,
            "projectRoot":project.path(),"executionRoot":execution.path(),"prompt":user["content"]});
        store
            .begin_run(
                &page.id,
                "original",
                &configuration,
                page.revision,
                &request,
                &user,
            )
            .unwrap();
        store
            .finish_run(&page.id, "original", "interrupted", &json!({}))
            .unwrap();
        let before = store.context_snapshot(&page.id).unwrap();
        let runs = store.list_runs(&page.id, 10).unwrap();
        request["executionRoot"] = json!(foreign.path());
        let result = store.begin_resumed_run(
            &before.source,
            0,
            "direct-sdk-resume",
            &configuration,
            &request,
            &user,
        );
        assert!(
            result.is_err(),
            "A different existing directory must not replace the saved execution root"
        );
        let unchanged = store.context_snapshot(&page.id).unwrap();
        assert_eq!(unchanged.source, before.source);
        assert_eq!(unchanged.metadata, before.metadata);
        assert_eq!(unchanged.records, before.records);
        assert_eq!(unchanged.messages(), before.messages());
        assert_eq!(store.list_runs(&page.id, 10).unwrap(), runs);
        request["executionRoot"] = json!(execution.path());
        store
            .begin_resumed_run(
                &before.source,
                0,
                "direct-sdk-resume",
                &configuration,
                &request,
                &user,
            )
            .unwrap();
        assert_eq!(store.history(&page.id).unwrap(), vec![user]);
        let resumed = store
            .list_runs(&page.id, 10)
            .unwrap()
            .into_iter()
            .find(|run| run["id"] == "direct-sdk-resume")
            .unwrap();
        assert_eq!(resumed["execution_root"], json!(execution.path()));
    }
}

#[test]
fn aio_saved_question_resume_preserves_scope_original_workspace_and_registered_run() {
    for branch in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let wrong_project = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_assistant(directory.path()).unwrap();
        let configuration = json!({"settings":{"mode":"aio"}});
        let mut metadata = Map::from_iter([("runtime_config".into(), configuration.clone())]);
        if branch {
            metadata.insert("workspace_path".into(), json!(project.path()));
            metadata.insert("parent".into(), json!("aio-mainline"));
            metadata.insert("task_id".into(), json!("pending-task"));
        }
        let page = store.create(None, metadata).unwrap();
        let user = json!({"role":"user","content":"Original AiO request\r\n😀"});
        store.begin_run(&page.id, "original-aio", &configuration, page.revision,
            &json!({"assistantId":"aio","sessionId":page.id,"projectRoot":project.path(),"executionRoot":project.path(),"prompt":user["content"]}), &user).unwrap();
        store
            .finish_run(&page.id, "original-aio", "interrupted", &json!({}))
            .unwrap();
        let before = store.context_snapshot(&page.id).unwrap();
        let queued = json!({"assistantId":"aio","sessionId":page.id,"runId":"resumed-aio","projectRoot":project.path(),"configuration":configuration,"hostManaged":true});
        let revision = store
            .register_run(
                &page.id,
                "resumed-aio",
                &configuration,
                before.source.revision,
                project.path().to_str().unwrap(),
                &queued,
            )
            .unwrap();
        let mut request = queued.clone();
        request["prompt"] = user["content"].clone();
        request["freshSession"] = json!(false);
        request["executionRoot"] = json!(project.path());
        for patch in [
            json!({"assistantId":null}),
            json!({"projectRoot":wrong_project.path()}),
        ] {
            let mut invalid = request.clone();
            invalid
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(
                store
                    .begin_resumed_run(
                        &before.source,
                        0,
                        "resumed-aio",
                        &configuration,
                        &invalid,
                        &user
                    )
                    .is_err()
            );
            assert_eq!(
                store.context_snapshot(&page.id).unwrap().source,
                before.source
            );
        }
        store
            .begin_resumed_run(
                &before.source,
                0,
                "resumed-aio",
                &configuration,
                &request,
                &user,
            )
            .unwrap();
        let after = store.context_snapshot(&page.id).unwrap();
        assert_eq!(after.records, before.records);
        assert_eq!(after.metadata, before.metadata);
        let run = store
            .list_runs(&page.id, 10)
            .unwrap()
            .into_iter()
            .find(|r| r["id"] == "resumed-aio")
            .unwrap();
        assert_eq!(run["revision"], revision);
        assert_eq!(run["request"]["_native_started"], true);
        assert_eq!(run["state"], "running");
        assert_eq!(store.list_runs(&page.id, 10).unwrap().len(), 2);
        assert!(
            store
                .begin_resumed_run(
                    &after.source,
                    0,
                    "resumed-aio",
                    &configuration,
                    &request,
                    &user
                )
                .is_err()
        );
    }
}

#[test]
fn host_registered_resume_claims_only_its_unstarted_run_without_resetting_revision() {
    for state in ["queued", "running"] {
        let user = json!({"role":"user","content":"Resume the exact saved question\r\n😀"});
        let (_directory, mut store, id) = fixture(&user);
        let before = store.context_snapshot(&id).unwrap();
        let configuration = models::without_secrets(&before.metadata["runtime_config"]);
        let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
        let queued = json!({"sessionId":id,"runId":"host-resume","projectRoot":root,"configuration":configuration,"hostManaged":true});
        let mut revision = store
            .register_run(
                &id,
                "host-resume",
                &configuration,
                before.source.revision,
                &root,
                &queued,
            )
            .unwrap();
        if state == "running" {
            revision = store
                .update_run(&id, "host-resume", state, revision, None, None)
                .unwrap();
        }
        let registered = store.list_runs(&id, 10).unwrap()[0].clone();
        let mut request = queued;
        request["prompt"] = user["content"].clone();
        request["freshSession"] = json!(false);
        request["executionRoot"] = json!(format!("{root}/.reverie/worktrees/task-host-resume"));
        request["goalContext"] = json!("Host-managed isolated task instructions");
        store
            .begin_resumed_run(
                &before.source,
                0,
                "host-resume",
                &configuration,
                &request,
                &user,
            )
            .unwrap();
        let after = store.context_snapshot(&id).unwrap();
        assert_eq!(after.records, before.records);
        assert_eq!(after.metadata, before.metadata);
        assert_eq!(after.source.revision, before.source.revision + 1);
        let runs = store.list_runs(&id, 10).unwrap();
        assert_eq!(runs.len(), 1);
        let task = &runs[0];
        assert_eq!(task["state"], "running");
        assert_eq!(task["revision"], revision);
        assert_eq!(task["created_at"], registered["created_at"]);
        assert_eq!(
            task["configuration_revision"],
            registered["configuration_revision"]
        );
        assert_eq!(task["execution_root"], request["executionRoot"]);
        assert_eq!(task["request"]["prompt"], user["content"]);
        assert_eq!(task["request"]["_native_started"], true);
        assert_eq!(
            task["request"]["_native_context_resume"]["user_digest"],
            before.records[0].digest
        );
        assert!(
            store
                .begin_resumed_run(
                    &after.source,
                    0,
                    "host-resume",
                    &configuration,
                    &request,
                    &user
                )
                .is_err()
        );
        assert_eq!(store.list_runs(&id, 10).unwrap(), runs);
        assert_eq!(
            store
                .update_run(&id, "host-resume", "waiting_user", revision, None, None)
                .unwrap(),
            revision + 1
        );
    }
}

#[test]
fn host_registered_resume_rejects_reused_or_mismatched_preparations_without_mutation() {
    for case in [
        "owner",
        "configuration",
        "started",
        "stopping",
        "waiting_user",
        "completed",
        "cancelled",
        "failed",
        "interrupted",
        "not-host",
        "session",
        "run",
        "project",
        "run-type",
        "execution-run-type",
        "execution-not-host",
        "execution-extra",
        "ordinary-prompt",
    ] {
        let user = json!({"role":"user","content":"Resume the saved request"});
        let (_directory, mut store, id) = fixture(&user);
        let before = store.context_snapshot(&id).unwrap();
        let configuration = models::without_secrets(&before.metadata["runtime_config"]);
        let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
        let mut queued = json!({"sessionId":id,"runId":"host-resume","projectRoot":root,"configuration":configuration,"hostManaged":true});
        let mut request = queued.clone();
        request["prompt"] = user["content"].clone();
        match case {
            "started" => queued["_native_started"] = json!(true),
            "not-host" => queued["hostManaged"] = json!(false),
            "session" => queued["sessionId"] = json!("different-session"),
            "run" => queued["runId"] = json!("different-run"),
            "project" => queued["projectRoot"] = json!("different-workspace"),
            "run-type" => queued["runType"] = json!("review"),
            "execution-run-type" => request["runType"] = json!("review"),
            "execution-not-host" => request["hostManaged"] = json!(false),
            "execution-extra" => request["mode"] = json!("atlas"),
            "ordinary-prompt" => queued["prompt"] = user["content"].clone(),
            _ => {}
        }
        let owner = if case == "owner" {
            store
                .create(
                    None,
                    Map::from_iter([("runtime_config".into(), configuration.clone())]),
                )
                .unwrap()
                .id
        } else {
            id.clone()
        };
        let owner_revision = store.context_snapshot(&owner).unwrap().source.revision;
        store
            .register_run(
                &owner,
                "host-resume",
                &configuration,
                owner_revision,
                &root,
                &queued,
            )
            .unwrap();
        if case == "configuration" {
            store
                .db
                .execute(
                    "UPDATE task_runs SET configuration='{}' WHERE id='host-resume'",
                    [],
                )
                .unwrap();
        } else if [
            "stopping",
            "waiting_user",
            "completed",
            "cancelled",
            "failed",
            "interrupted",
        ]
        .contains(&case)
        {
            store
                .db
                .execute(
                    "UPDATE task_runs SET state=? WHERE id='host-resume'",
                    [case],
                )
                .unwrap();
        }
        let registered = store.list_runs(&owner, 10).unwrap();
        assert!(
            store
                .begin_resumed_run(
                    &before.source,
                    0,
                    "host-resume",
                    &configuration,
                    &request,
                    &user
                )
                .is_err(),
            "{case}"
        );
        assert_eq!(
            store.context_snapshot(&id).unwrap().source,
            before.source,
            "{case}"
        );
        assert_eq!(store.list_runs(&owner, 10).unwrap(), registered, "{case}");
    }
}

#[test]
fn host_registered_resume_still_rejects_other_active_runs() {
    let user = json!({"role":"user","content":"Resume the saved request"});
    let (_directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
    let queued = json!({"sessionId":id,"runId":"host-resume","projectRoot":root,"configuration":configuration,"hostManaged":true});
    for run in ["host-resume", "another-active-run"] {
        store
            .register_run(
                &id,
                run,
                &configuration,
                before.source.revision,
                &root,
                &queued,
            )
            .unwrap();
    }
    let registered = store.list_runs(&id, 10).unwrap();
    let mut request = queued;
    request["prompt"] = user["content"].clone();
    let error = store
        .begin_resumed_run(
            &before.source,
            0,
            "host-resume",
            &configuration,
            &request,
            &user,
        )
        .unwrap_err();
    assert!(error.to_string().contains("active or queued"));
    assert_eq!(store.context_snapshot(&id).unwrap().source, before.source);
    assert_eq!(store.list_runs(&id, 10).unwrap(), registered);
}

#[test]
fn host_registered_resume_rolls_back_claim_if_conversation_update_fails() {
    let user = json!({"role":"user","content":"Resume the saved request"});
    let (_directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    let root = store.scope["workspace_path"].as_str().unwrap().to_owned();
    let queued = json!({"sessionId":id,"runId":"host-resume","projectRoot":root,"configuration":configuration,"hostManaged":true});
    store
        .register_run(
            &id,
            "host-resume",
            &configuration,
            before.source.revision,
            &root,
            &queued,
        )
        .unwrap();
    let registered = store.list_runs(&id, 10).unwrap();
    store.db.execute_batch("CREATE TRIGGER reject_resume_update BEFORE UPDATE ON conversations BEGIN SELECT RAISE(ABORT,'fixture resume update failure'); END;").unwrap();
    let mut request = queued;
    request["prompt"] = user["content"].clone();
    let error = store
        .begin_resumed_run(
            &before.source,
            0,
            "host-resume",
            &configuration,
            &request,
            &user,
        )
        .unwrap_err();
    assert!(error.to_string().contains("fixture resume update failure"));
    assert_eq!(store.context_snapshot(&id).unwrap().source, before.source);
    assert_eq!(store.list_runs(&id, 10).unwrap(), registered);
}

fn fixture(user: &Value) -> (tempfile::TempDir, SessionStore, String) {
    let directory = tempfile::tempdir().unwrap();
    let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
    let page = store
        .create(
            None,
            Map::from_iter([("runtime_config".into(), json!({"mode":"reverie"}))]),
        )
        .unwrap();
    store
        .append(&page.id, "original-user", std::slice::from_ref(user))
        .unwrap();
    (directory, store, page.id)
}

#[test]
fn resumed_run_binds_saved_configuration_revision_after_nonconfiguration_changes() {
    let user = json!({"role":"user","content":"Resume the saved request"});
    let (_directory, mut store, id) = fixture(&user);
    let initial = store.context_snapshot(&id).unwrap();
    let configuration = json!({"mode":"reverie","max_context_tokens":64000});
    let configuration_revision = store
        .update_metadata(
            &id,
            Map::from_iter([("runtime_config".into(), configuration.clone())]),
            initial.source.revision,
        )
        .unwrap();
    store
        .update_metadata(
            &id,
            Map::from_iter([("pinned_skills".into(), json!(["fixture-pin"]))]),
            configuration_revision,
        )
        .unwrap();
    let before = store.context_snapshot(&id).unwrap();
    assert!(before.source.revision > configuration_revision);
    let versions = store
        .db
        .prepare("SELECT revision,payload FROM configuration_versions WHERE session_id=? ORDER BY revision")
        .unwrap()
        .query_map([&id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    store
        .begin_resumed_run(
            &before.source,
            0,
            "resume-configuration-version",
            &configuration,
            &json!({"prompt":user["content"]}),
            &user,
        )
        .unwrap();
    let run = &store.list_runs(&id, 10).unwrap()[0];
    assert_eq!(run["configuration_revision"], configuration_revision);
    assert_eq!(run["configuration"], configuration);
    assert_eq!(
        run["request"]["_native_context_resume"]["source"]["revision"],
        before.source.revision
    );
    let after = store.context_snapshot(&id).unwrap();
    assert_eq!(after.records, before.records);
    assert_eq!(after.metadata, before.metadata);
    assert_eq!(
        store
            .db
            .prepare("SELECT revision,payload FROM configuration_versions WHERE session_id=? ORDER BY revision")
            .unwrap()
            .query_map([&id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap(),
        versions
    );
}

#[test]
fn resumed_raw_prompt_precedes_expanded_content_and_preserves_transcript_after_restart() {
    let raw = "  原文 @\"chapter one.txt\"\r\n😀\n";
    let user = json!({"role":"user","raw_prompt":raw,"content":"expanded attachment content","attachments":[{"path":"chapter one.txt","sha256":"original"}],"unknown":{"keep":true}});
    let (directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    let request = json!({"prompt":raw,"message":raw,"attachments":user["attachments"]});
    store
        .begin_resumed_run(
            &before.source,
            0,
            "resume-raw",
            &configuration,
            &request,
            &user,
        )
        .unwrap();
    drop(store);
    let reopened = SessionStore::open(directory.path(), directory.path()).unwrap();
    let after = reopened.context_snapshot(&id).unwrap();
    assert_eq!(after.records, before.records);
    assert_eq!(after.metadata, before.metadata);
    assert_eq!(after.active[0].message, user);
    assert_eq!(after.source.message_count, 1);
    let run = &reopened.list_runs(&id, 10).unwrap()[0];
    assert_eq!(run["request"]["prompt"], raw);
    assert_eq!(
        run["request"]["_native_context_resume"]["user_digest"],
        before.records[0].digest
    );
}

#[test]
fn resumed_attachment_only_empty_raw_prompt_is_bound_without_duplicate_message() {
    let user = json!({"role":"user","raw_prompt":"","content":[{"type":"local_image","file_path":"original.png","sha256":"original"}],"attachments":[{"path":"original.png","sha256":"original"}]});
    let (_directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    let request = json!({"prompt":"","attachments":user["attachments"]});
    store
        .begin_resumed_run(
            &before.source,
            0,
            "resume-media-only",
            &configuration,
            &request,
            &user,
        )
        .unwrap();
    let after = store.context_snapshot(&id).unwrap();
    assert_eq!(after.records, before.records);
    assert_eq!(after.active[0].message, user);
    assert_eq!(
        store.list_runs(&id, 10).unwrap()[0]["request"]["prompt"],
        ""
    );
}

#[test]
fn resumed_raw_prompt_and_attachment_tampering_leave_source_and_runs_unchanged() {
    let user = json!({"role":"user","raw_prompt":"原文\r\n","content":[{"type":"input_text","text":"expanded"},{"type":"local_image","file_path":"original.png"}],"attachments":[{"path":"original.png","sha256":"original"}]});
    let (_directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    for patch in [
        json!({"prompt":"原文\n"}),
        json!({"prompt":user["content"]}),
        json!({"message":"expanded"}),
        json!({"attachments":[{"path":"original.png","sha256":"changed"}]}),
        json!({"attachments":[]}),
        json!({"freshSession":true}),
    ] {
        let mut request = json!({"prompt":user["raw_prompt"],"attachments":user["attachments"]});
        request
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(
            store
                .begin_resumed_run(
                    &before.source,
                    0,
                    "rejected-resume",
                    &configuration,
                    &request,
                    &user
                )
                .is_err(),
            "{request}"
        );
        assert_eq!(store.context_snapshot(&id).unwrap().source, before.source);
        assert!(store.list_runs(&id, 10).unwrap().is_empty());
    }
    let mut modified = user.clone();
    modified["content"][1]["file_path"] = json!("changed.png");
    assert!(
        store
            .begin_resumed_run(
                &before.source,
                0,
                "changed-original",
                &configuration,
                &json!({"prompt":user["raw_prompt"]}),
                &modified
            )
            .is_err()
    );
    assert_eq!(store.context_snapshot(&id).unwrap().records, before.records);
}

#[test]
fn legacy_multipart_requires_complete_value_even_when_display_text_matches() {
    let user = json!({"role":"user","content":[{"type":"input_text","text":"完整正文\r\n😀\n"},{"type":"local_image","file_path":"original.png"}],"attachments":[{"path":"original.png","sha256":"original"}],"unknown":[7,"keep"]});
    let (_directory, mut store, id) = fixture(&user);
    let before = store.context_snapshot(&id).unwrap();
    let configuration = models::without_secrets(&before.metadata["runtime_config"]);
    for prompt in [
        json!("完整正文\r\n😀\n"),
        json!([{"type":"input_text","text":"完整正文\r\n😀\n"}]),
    ] {
        assert!(
            store
                .begin_resumed_run(
                    &before.source,
                    0,
                    "incomplete-multipart",
                    &configuration,
                    &json!({"prompt":prompt}),
                    &user
                )
                .is_err()
        );
    }
    let request = json!({"prompt":user["content"],"message":user["content"],"attachments":user["attachments"]});
    store
        .begin_resumed_run(
            &before.source,
            0,
            "complete-multipart",
            &configuration,
            &request,
            &user,
        )
        .unwrap();
    assert_eq!(store.context_snapshot(&id).unwrap().records, before.records);
    assert_eq!(
        store.list_runs(&id, 10).unwrap()[0]["request"]["prompt"],
        user["content"]
    );
}
