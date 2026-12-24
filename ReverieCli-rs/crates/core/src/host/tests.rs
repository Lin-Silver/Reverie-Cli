use super::*;

#[path = "queued_recovery_tests.rs"]
mod queued_recovery;

#[path = "queued_recovery_boundaries.rs"]
mod queued_recovery_boundaries;

#[path = "recovery_scope_tests.rs"]
mod recovery_scope;

#[path = "session_owner_tests.rs"]
mod session_owner;

#[path = "plugin_agents_tests.rs"]
mod plugin_agent_adapter;

#[path = "thinking_tool_tests.rs"]
mod thinking_tool;

#[path = "output_publication_tests.rs"]
mod output_publication;

#[test]
fn shared_feedback_writer_exact_error_echo_is_a_report_not_a_new_prose_commit() {
    let report = json!({"success":false,"error":"Chapter is below its minimum.",
        "data":{"recovery_mode":"append_only","current_chars":254,"minimum_chars":1000}});
    let messages = vec![
        json!({"role":"tool","name":"serial_novel","tool_call_id":"rejected-draft",
        "content":report.to_string()}),
    ];
    assert!(writer_control_reply(&messages, &report.to_string()));
    assert!(writer_control_reply(
        &messages,
        &serde_json::to_string_pretty(&report).unwrap()
    ));
    assert!(!writer_control_reply(
        &messages,
        &json!({"success":false,"error":"A different report"}).to_string()
    ));
    assert!(!writer_control_reply(
        &messages,
        &"Actual new narrative prose. ".repeat(100)
    ));
    let unrelated = vec![
        json!({"role":"tool","name":"file_ops","tool_call_id":"file","content":report.to_string()}),
    ];
    assert!(!writer_control_reply(&unrelated, &report.to_string()));
}

#[test]
fn prompt_preserves_invalid_raw_codex_header_diagnostics_before_execution() {
    let (_project, _app, host) = fixture();
    let path = lock(&host.kernel).unwrap().config.path.clone();
    let mut config = json!({"mode":"reverie","auto_index":false,
        "active_model_source":"codex","codex":{"enabled":true,"auth_mode":"api_key",
        "api_url":"http://127.0.0.1:1/proxy","api_key":"synthetic-codex-test-key",
        "selected_model_id":"gpt-5.6-sol","custom_headers":{"aUtHoRiZaTiOn":"forbidden"}}});
    crate::config::atomic_json(&path, &config).unwrap();
    let before = std::fs::read(&path).unwrap();
    let error = host
        .begin_prompt(&json!({"prompt":"Must not execute","noIndex":true}))
        .err()
        .expect("Invalid protocol headers cannot execute");
    assert!(error.to_string().contains("header"), "{error}");
    assert!(!error.to_string().contains("synthetic-codex-test-key"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(lock(&host.active).unwrap().is_empty());
    config["codex"]["custom_headers"] = json!({"X-Fixture":"safe"});
    crate::config::atomic_json(&path, &config).unwrap();
    let pending = host
        .begin_prompt(&json!({"prompt":"Valid selection control","noIndex":true}))
        .unwrap();
    assert_eq!(pending.run.model["model"], "gpt-5.6-sol");
}

#[tokio::test]
async fn dropped_question_releases_its_identity_without_authorizing_a_late_answer() {
    let (_project, _app, host) = fixture();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Review","noIndex":true}))
        .unwrap();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let emit = |event| {
        let _ = sender.send(event);
    };
    let args = json!({"question":"Review this exact server response?","options":["Approve"]});
    let ids = vec!["send_sampling".into()];
    let mut ask =
        Box::pin(host.user_question_with_options(&run, &control, &args, Some(&ids), &emit));
    let question = tokio::select! {
        result = &mut ask => panic!("Question completed without an answer: {result:?}"),
        event = receiver.recv() => event.unwrap(),
    };
    assert_eq!(lock(&control.questions).unwrap().len(), 1);
    drop(ask);
    assert!(lock(&control.questions).unwrap().is_empty());
    assert!(
        host.resolve(
            &json!({"questionId":question["question_id"],"runId":run.id,
        "sessionId":run.session,"selectedOptionId":"send_sampling"}),
            true
        )
        .is_err()
    );
}

#[tokio::test]
async fn automatic_plugin_update_is_started_once_per_project_in_one_host() {
    let (_project, _app, host) = fixture();
    let host = Arc::new(host);
    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    let target = events.clone();
    let sink: EventSink = Arc::new(move |event| {
        target.lock().unwrap().push(event);
    });
    let task = host.start_plugin_updates(sink.clone()).unwrap().unwrap();
    assert!(host.start_plugin_updates(sink.clone()).unwrap().is_none());
    task.await.unwrap();
    assert!(host.start_plugin_updates(sink).unwrap().is_none());
    let events = events.lock().unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event["type"] == "plugin.startup_check")
            .count(),
        1
    );
    assert!(events.iter().all(|event| event["automatic"] == true));
    assert!(lock(&host.plugin_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn shutdown_prevents_a_new_automatic_plugin_update() {
    let (_project, _app, host) = fixture();
    let host = Arc::new(host);
    host.shutdown();
    assert!(
        host.start_plugin_updates(Arc::new(|_| panic!("No new startup event after shutdown")))
            .unwrap()
            .is_none()
    );
    assert!(lock(&host.plugin_jobs).unwrap().is_empty());
}

#[test]
fn writer_control_results_end_without_requiring_a_new_chapter() {
    let result = json!({"role":"tool","name":"serial_novel","content":json!({"success":true,"data":{"action":"prepare_chapter"}}).to_string()});
    assert!(writer_control_reply(
        std::slice::from_ref(&result),
        "{\"success\":true}"
    ));
    assert!(writer_control_reply(
        std::slice::from_ref(&result),
        "The control card is prepared."
    ));
    assert!(!writer_control_reply(
        std::slice::from_ref(&result),
        &"完整正文。".repeat(110)
    ));
    assert!(!writer_control_reply(
        &[
            result,
            json!({"role":"user","content":"Write this chapter"})
        ],
        "short draft"
    ));
    assert!(!writer_control_reply(
        &[json!({"role":"tool","name":"serial_novel","content":"{\"success\":false}"})],
        "short draft"
    ));
}

fn fixture() -> (tempfile::TempDir, tempfile::TempDir, KernelHost) {
    let project = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
    crate::config::atomic_json(&kernel.config.path, &json!({
        "mode":"reverie", "auto_index":false, "stream_responses":false,
        "models":[{"model":"fixture-model", "profile_id":"fixture-profile", "provider":"openai-chat",
            "base_url":"http://127.0.0.1:1/v1", "supports_vision":true}],
        "active_model_source":"standard", "active_model_index":0,
        "security":{"permission_level":"full_control", "permission_mode":"default"}
    })).unwrap();
    (project, app, KernelHost::new(kernel))
}

#[tokio::test]
async fn question_shutdown_interrupts_but_explicit_stop_cancels() {
    for shutdown in [false, true] {
        let (_project, _app, host) = fixture();
        let PendingRun { run, control } = host
            .begin_prompt(&json!({"prompt":"Keep the original question", "noIndex":true}))
            .unwrap();
        let args =
            json!({"question":"Exact question 😀", "options":["A","B"], "reason":"A saved choice"});
        let call = ToolCall {
            id: "question-call".into(),
            name: "userInput".into(),
            arguments: args.to_string(),
        };
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let emit = |event: Value| {
            sender.send(event).unwrap();
        };
        let ask = host.tool(&run, &control, &call, &args, &emit);
        let stop = async {
            let question = receiver.recv().await.unwrap();
            assert_eq!(question["type"], "user.question");
            let reply = host
                .dispatch(
                    Request {
                        id: json!("stop"),
                        action: if shutdown { "shutdown" } else { "stopPrompt" }.into(),
                        payload: json!({"sessionId":run.session,"runId":run.id}),
                    },
                    Arc::new(|_| {}),
                )
                .await;
            assert_eq!(
                reply.kind,
                if shutdown { "shutdown" } else { "run.control" }
            );
            assert!(host.resolve(&json!({"sessionId":run.session,"runId":run.id,"questionId":question["question_id"],"answer":"stale"}), true).is_err());
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(ask, stop)
        })
        .await
        .expect("Stopping must release the pending human question");
        if shutdown {
            let result = result.unwrap();
            assert!(!result.success);
            assert_eq!(result.data["delivery"], "not_started");
            assert_eq!(result.data["interrupted_question"]["arguments"], args);
        } else {
            assert!(result.unwrap_err().to_string().contains("cancelled"));
        }
        assert!(lock(&control.questions).unwrap().is_empty());
    }
}

#[tokio::test]
async fn question_shutdown_does_not_discard_an_accepted_decision() {
    for cancelled in [false, true] {
        for _ in 0..16 {
            let (_project, _app, host) = fixture();
            let PendingRun { run, control } = host
                .begin_prompt(&json!({"prompt":"An accepted decision", "noIndex":true}))
                .unwrap();
            let args = json!({"question":"Keep my decision", "options":["A","B"]});
            let call = ToolCall {
                id: "accepted-call".into(),
                name: "userInput".into(),
                arguments: args.to_string(),
            };
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let emit = |event: Value| {
                sender.send(event).unwrap();
            };
            let ask = host.tool(&run, &control, &call, &args, &emit);
            let answer_then_exit = async {
                let question = receiver.recv().await.unwrap();
                let reply = host.resolve(&json!({"sessionId":run.session,"runId":run.id,"questionId":question["question_id"],"answer":"B","cancelled":cancelled}), true).unwrap();
                assert_eq!(reply.0, "user.resolved");
                host.cancel_all();
            };
            let (result, ()) = tokio::join!(ask, answer_then_exit);
            if cancelled {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("User cancelled the question")
                );
            } else {
                let result = result.unwrap();
                assert!(result.success);
                assert_eq!(result.output, "B");
                assert!(result.data.get("interrupted_question").is_none());
            }
        }
    }
}

#[test]
fn review_main_aio_desktop_authority_preserves_original_workspace_in_an_isolated_root() {
    let (project, app, host) = fixture();
    let execution = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let root = crate::config::canonical_project(project.path()).unwrap();
    let isolated = crate::config::canonical_project(execution.path()).unwrap();
    let mut snapshot = models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
    snapshot["settings"]["mode"] = json!("aio");
    let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
    aio.enable(&snapshot).unwrap();
    let pending = host.begin_prompt(&json!({"assistantId":"aio","sessionId":crate::modes::aio::MAINLINE,
        "projectRoot":root,"executionRoot":isolated,"prompt":"Owned mainline desktop task","noIndex":true})).unwrap();
    assert_eq!(pending.run.root, root);
    assert_eq!(pending.run.execution_root, isolated);
    assert!(pending.run.desktop_allowed);
    for (role, owner) in [
        ("main", project.path()),
        ("worker", project.path()),
        ("main", foreign.path()),
    ] {
        let session = aio
            .sessions
            .create(
                None,
                Map::from_iter([
                    ("runtime_config".into(), snapshot.clone()),
                    ("workspace_path".into(), json!(owner)),
                    ("executor_role".into(), json!(role)),
                    ("parent".into(), json!(crate::modes::aio::MAINLINE)),
                    ("task_id".into(), json!("isolated-desktop-task")),
                ]),
            )
            .unwrap();
        let error = host
            .begin_prompt(&json!({"assistantId":"aio","sessionId":session.id,
                "projectRoot":root,"executionRoot":isolated,"prompt":"Owned desktop task","noIndex":true}))
            .err().expect("Session metadata alone cannot authorize a task");
        assert!(
            error.to_string().contains("task authority"),
            "role={role}, owner={owner:?}: {error}"
        );
    }
}

#[test]
fn durable_aio_tasks_bind_real_roles_configuration_and_execution_roots() {
    for (actor, mode, role, desktop) in [
        ("main", "aio", "work", true),
        ("worker", "reverie", "work", false),
        ("worker", "reverie", "investigate", false),
    ] {
        let (project, app, host) = fixture();
        let foreign = tempfile::tempdir().unwrap();
        let root = crate::config::canonical_project(project.path()).unwrap();
        let root_text = root.to_str().unwrap().to_owned();
        let mut snapshot =
            models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
        snapshot["settings"]["mode"] = json!("aio");
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        aio.enable(&snapshot).unwrap();
        let revision = aio.state().unwrap()["native_revision"].as_u64().unwrap();
        let accepted = aio.accept_decision(&json!({"speech":"","tasks":[{"workspace":root,"mode":mode,
            "actor":actor,"role":role,"prompt":"  exact task\r\n😀  ","acceptance":"  real acceptance\r\n  "}],"memories":[]}),
            &json!({"event_id":"task-authority-fixture"}),std::slice::from_ref(&root_text),&snapshot,revision,true).unwrap();
        let session = accepted["tasks"][0]["branch"].as_str().unwrap();
        let request = json!({"assistantId":"aio","sessionId":session,"projectRoot":root,"executionRoot":root,
            "prompt":"Execute saved task","noIndex":true,"actor":"main","executor_role":"main","runType":"prompt"});
        for field in ["executionRoot", "projectRoot"] {
            let mut invalid = request.clone();
            invalid[field] = json!(foreign.path());
            assert!(
                host.begin_prompt(&invalid).is_err(),
                "Unbound {field} must not run a durable task"
            );
        }
        let PendingRun { run, .. } = host.begin_prompt(&request).unwrap();
        assert_eq!(run.root, root);
        assert_eq!(run.execution_root, root);
        assert_eq!(run.desktop_allowed, desktop);
        if role == "investigate" {
            assert_eq!(run.config["security"]["permission_level"], "read_only");
        }
    }
}

#[test]
fn ordinary_prompt_keeps_every_original_character() {
    let (_project, _app, host) = fixture();
    let prompt = "  原始  input\r\n  second\tline  ";
    let run = host
        .prepare(
            &json!({"prompt":prompt,"noIndex":true}),
            "plain-run".into(),
            None,
        )
        .unwrap();
    assert_eq!(run.prompt, prompt);
    assert_eq!(run.messages.last().unwrap()["content"], prompt);
    assert!(run.messages.last().unwrap().get("raw_prompt").is_none());
}

#[tokio::test]
async fn review_cancelled_tool_boundary_retains_before_execution_result_without_writes() {
    for paused in [false, true] {
        let (project, _app, host) = fixture();
        let PendingRun { mut run, control } = host
            .begin_prompt(&json!({"prompt":"Do not start cancelled tools", "noIndex":true}))
            .unwrap();
        if paused {
            control.request_pause().unwrap();
        }
        control.request_cancel().unwrap();
        let args = json!({"path":"not-started.txt", "content":"must not be written"});
        let call = ToolCall {
            id: "cancelled-write".into(),
            name: "create_file".into(),
            arguments: args.to_string(),
        };
        let mut pending = std::collections::VecDeque::new();
        let result = host
            .start_tool(&run, &control, &call, &args, None, &mut pending, &|_| {})
            .await;
        let (message, activity) =
            KernelHost::tool_message(&mut run, &control, &call, result).unwrap();
        let result: ToolResult =
            serde_json::from_str(message["content"].as_str().unwrap()).unwrap();
        assert!(!result.success);
        assert_eq!(result.status, "cancelled");
        assert_eq!(result.data["delivery"], "not_started");
        assert!(
            result
                .error
                .unwrap()
                .contains("Run cancelled before tool execution")
        );
        assert_eq!(activity["data"]["delivery"], "not_started");
        assert!(pending.is_empty());
        assert!(!project.path().join("not-started.txt").exists());
    }
}

#[test]
fn nvidia_unavailable_prompt_reports_disabled_credentials_and_empty_catalog() {
    for (cfg, expected) in [
        (json!({"enabled":false}), "NVIDIA is disabled"),
        (
            json!({"api_key_env":"REVERIE_MISSING_NVIDIA_TEST_KEY_745671"}),
            "Configure an NVIDIA API key",
        ),
        (
            json!({"api_key":"fixture"}),
            "NVIDIA catalog has no available model",
        ),
    ] {
        let (_project, _app, host) = fixture();
        {
            let kernel = lock(&host.kernel).unwrap();
            kernel.config.update_provider("nvidia", true, |section| {
                *section = cfg.clone();
                if section["api_key"] == "fixture" {
                    section["model_catalog"] = json!({"connection_key":crate::nvidia::connection_key(section),"models":[]});
                }
                Ok(())
            }).unwrap();
        }
        let error = host
            .begin_prompt(&json!({"prompt":"test","noIndex":true}))
            .err()
            .expect("unavailable source");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn attachment_only_and_expanded_text_keep_raw_input_and_card_metadata() {
    let (project, _app, host) = fixture();
    std::fs::write(project.path().join("文件 with spaces.txt"), "保存的正文\n").unwrap();
    for prompt in ["", "  user  question\r\n "] {
        let run = host
            .prepare(
                &json!({"prompt":prompt,"noIndex":true,
            "attachments":[{"id":"card-1","kind":"reference","relativePath":"文件 with spaces.txt",
                "status":"ready","thumbnail":"must-not-persist","custom":{"keep":true}}]}),
                Uuid::new_v4().simple().to_string(),
                None,
            )
            .unwrap();
        let user = run.messages.last().unwrap();
        assert_eq!(run.prompt, prompt);
        assert_eq!(user["raw_prompt"], prompt);
        assert!(user["content"].as_str().unwrap().contains("保存的正文\n"));
        assert_eq!(user["attachments"][0]["custom"], json!({"keep":true}));
        assert!(user["attachments"][0].get("thumbnail").is_none());
        assert!(
            user["attachments"][0]["sha256"]
                .as_str()
                .is_some_and(|hash| hash.len() == 64)
        );
        let persisted = lock(&run.store).unwrap().history(&run.session).unwrap();
        assert_eq!(persisted.last(), Some(user));
    }
}

#[test]
fn local_visual_messages_stay_lightweight_and_reject_changed_bytes() {
    let (project, _app, host) = fixture();
    let path = project.path().join("sample.png");
    std::fs::write(&path, b"fixture-image-before").unwrap();
    let run = host
        .prepare(
            &json!({"prompt":"inspect @sample.png","noIndex":true}),
            "image-run".into(),
            None,
        )
        .unwrap();
    let user = run.messages.last().unwrap();
    assert_eq!(user["raw_prompt"], "inspect @sample.png");
    assert_eq!(user["content"][1]["type"], "local_image");
    assert!(!user.to_string().contains("data:image"));
    let materialized = attachments::materialize_recorded_messages(
        &run.root,
        &run.execution_root,
        &run.messages,
        &run.config,
        &run.model,
        Some(&*lock(&run.store).unwrap()),
    )
    .unwrap();
    assert_eq!(
        materialized.last().unwrap()["content"][1]["type"],
        "image_url"
    );
    assert_eq!(run.messages.last(), Some(user));
    std::fs::write(path, b"fixture-image-change").unwrap();
    assert!(
        attachments::materialize_recorded_messages(
            &run.root,
            &run.execution_root,
            &run.messages,
            &run.config,
            &run.model,
            Some(&*lock(&run.store).unwrap())
        )
        .is_err()
    );
}

#[test]
fn historical_visuals_keep_their_original_execution_root_after_restart() {
    let (project, app, host) = fixture();
    let original = tempfile::tempdir().unwrap();
    let next = tempfile::tempdir().unwrap();
    std::fs::write(original.path().join("same.png"), b"original execution").unwrap();
    std::fs::write(next.path().join("same.png"), b"distractor execution").unwrap();
    std::fs::write(project.path().join("same.png"), b"project image").unwrap();
    let first = host
        .prepare(
            &json!({"prompt":"@same.png","executionRoot":original.path(),
        "attachments":[{"relativePath":"same.png"}],"noIndex":true}),
            "original-image-run".into(),
            None,
        )
        .unwrap();
    let session = first.session.clone();
    let saved = first.messages.clone();
    lock(&first.store)
        .unwrap()
        .finish_run(&session, &first.id, "completed", &json!({}))
        .unwrap();
    drop(first);
    drop(host);
    let host =
        KernelHost::new(Kernel::with_app_root(project.path().into(), app.path().into()).unwrap());
    let second = host
        .prepare(
            &json!({"prompt":"continue","sessionId":session,
        "executionRoot":next.path(),"noIndex":true}),
            "next-image-run".into(),
            None,
        )
        .unwrap();
    let request = attachments::materialize_recorded_messages(
        &second.root,
        &second.execution_root,
        &second.messages,
        &second.config,
        &second.model,
        Some(&*lock(&second.store).unwrap()),
    )
    .unwrap();
    let images: Vec<_> = request[0]["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|part| part["type"] == "image_url")
        .collect();
    use base64::Engine;
    let decoded: Vec<_> = images
        .iter()
        .map(|part| {
            base64::engine::general_purpose::STANDARD
                .decode(
                    part["image_url"]["url"]
                        .as_str()
                        .unwrap()
                        .split(',')
                        .nth(1)
                        .unwrap(),
                )
                .unwrap()
        })
        .collect();
    assert_eq!(
        decoded,
        vec![b"original execution".to_vec(), b"project image".to_vec()]
    );
    assert_eq!(&second.messages[..saved.len()], &saved);
}

#[test]
fn recorded_visual_sources_reject_forgery_missing_files_and_changed_bytes() {
    let (project, _app, host) = fixture();
    let original = tempfile::tempdir().unwrap();
    let next = tempfile::tempdir().unwrap();
    let path = original.path().join("same.png");
    std::fs::write(&path, b"original").unwrap();
    std::fs::write(next.path().join("same.png"), b"original").unwrap();
    let run = host
        .prepare(
            &json!({"prompt":"@same.png","executionRoot":original.path(),
        "noIndex":true}),
            "source-check-run".into(),
            None,
        )
        .unwrap();
    let store = lock(&run.store).unwrap();
    let render = |messages: &[Value]| {
        attachments::materialize_recorded_messages(
            project.path(),
            next.path(),
            messages,
            &run.config,
            &run.model,
            Some(&store),
        )
    };
    for (field, value) in [
        ("source_id", json!("unknown")),
        ("source_id", json!(7)),
        ("file_path", json!("../private.png")),
        ("workspace_root", json!("project")),
        ("sha256", json!("0".repeat(64))),
    ] {
        let mut forged = run.messages.clone();
        forged[0]["content"][1][field] = value;
        assert!(render(&forged).is_err(), "accepted forged {field}");
    }
    std::fs::write(&path, b"tampered").unwrap();
    assert!(
        render(&run.messages)
            .unwrap_err()
            .to_string()
            .contains("content changed")
    );
    std::fs::remove_file(&path).unwrap();
    assert!(
        render(&run.messages).is_err(),
        "must not fall back to identical bytes in the new root"
    );
}

#[test]
fn recorded_visual_sources_survive_fork_resume_and_sqlite_backup() {
    let (project, _app, host) = fixture();
    let original = tempfile::tempdir().unwrap();
    let next = tempfile::tempdir().unwrap();
    std::fs::write(original.path().join("only.png"), b"original").unwrap();
    let first = host
        .prepare(
            &json!({"prompt":"@only.png","executionRoot":original.path(),
        "noIndex":true}),
            "fork-source-run".into(),
            None,
        )
        .unwrap();
    let source = first.messages.clone();
    let fork = {
        let mut store = lock(&first.store).unwrap();
        store
            .finish_run(&first.session, &first.id, "completed", &json!({}))
            .unwrap();
        let revision = store.page(&first.session, None, 1).unwrap().revision;
        let fork = store
            .fork_transcript(&first.session, revision, None, None, None)
            .unwrap();
        store.delete(&first.session).unwrap();
        let backup = next.path().join("conversations.sqlite3");
        store
            .db
            .backup("main", &backup, rusqlite::backup::NO_PROGRESS)
            .unwrap();
        fork
    };
    let restored = crate::session::SessionStore::open(next.path(), project.path()).unwrap();
    let restored_messages = restored.history(&fork.id).unwrap();
    assert_eq!(restored_messages, source);
    attachments::materialize_recorded_messages(
        project.path(),
        next.path(),
        &restored_messages,
        &first.config,
        &first.model,
        Some(&restored),
    )
    .unwrap();
    let mut payload = json!({"sessionId":fork.id,"executionRoot":next.path(),"noIndex":true});
    let resumed = host.resumed_user(&payload).unwrap();
    payload["prompt"] = json!(resumed.prompt);
    let run = host
        .prepare(&payload, "resumed-image-run".into(), Some(&resumed))
        .unwrap();
    assert_eq!(run.messages, source);
    let rendered = attachments::materialize_recorded_messages(
        project.path(),
        next.path(),
        &run.messages,
        &run.config,
        &run.model,
        Some(&*lock(&run.store).unwrap()),
    )
    .unwrap();
    assert_eq!(
        rendered[0]["content"][1]["image_url"]["url"],
        "data:image/png;base64,b3JpZ2luYWw="
    );
}

#[test]
fn fresh_prompt_uses_new_identity_and_preserves_the_source() {
    let (_project, _app, host) = fixture();
    let source = {
        let mut kernel = lock(&host.kernel).unwrap();
        let mut config = models::capture(&kernel.config.effective().unwrap());
        config["pinned_skills"] = json!(["unavailable-skill"]);
        config["rules"] = json!("original-rule");
        let source = kernel
            .create_session(Some("Source"), None, Some(&config))
            .unwrap();
        kernel
            .session_store()
            .unwrap()
            .append(
                &source.id,
                "source-seed",
                &[json!({"role":"user","content":"source only"})],
            )
            .unwrap();
        kernel
            .session_store()
            .unwrap()
            .page(&source.id, None, 60)
            .unwrap()
    };
    let pending = host
        .begin_prompt(
            &json!({"sessionId":source.id,"freshSession":true,"prompt":"new only","noIndex":true}),
        )
        .unwrap();
    assert_ne!(pending.run.session, source.id);
    assert_eq!(pending.run.history_count, 0);
    assert_eq!(
        pending.run.messages,
        [json!({"role":"user","content":"new only"})]
    );
    assert_eq!(pending.run.skill_pins.names, ["unavailable-skill"]);
    assert!(pending.run.rules.contains("original-rule"));
    let mut kernel = lock(&host.kernel).unwrap();
    let after = kernel
        .session_store()
        .unwrap()
        .page(&source.id, None, 60)
        .unwrap();
    assert_eq!(
        serde_json::to_value(after).unwrap(),
        serde_json::to_value(source).unwrap()
    );
}

#[test]
fn fresh_prompt_can_fork_configuration_while_source_run_is_active() {
    let (_project, _app, host) = fixture();
    let first = host
        .begin_prompt(&json!({"prompt":"original","noIndex":true}))
        .unwrap();
    let second = host.begin_prompt(&json!({"sessionId":first.run.session,"freshSession":true,"prompt":"parallel fresh","noIndex":true})).unwrap();
    assert_ne!(first.run.session, second.run.session);
    assert_eq!(lock(&host.active).unwrap().len(), 2);
    assert!(
        host.begin_prompt(
            &json!({"sessionId":first.run.session,"prompt":"conflict","noIndex":true})
        )
        .is_err()
    );
}

#[test]
fn attachment_resume_preserves_the_saved_message_and_does_not_duplicate_it() {
    let (project, _app, host) = fixture();
    std::fs::write(project.path().join("notes.txt"), "cached attached text").unwrap();
    let run = host
        .prepare(
            &json!({"prompt":"  question  ","noIndex":true,
        "attachments":[{"relativePath":"notes.txt","status":"ready","kind":"reference"}]}),
            "first".into(),
            None,
        )
        .unwrap();
    let saved = run.messages.last().unwrap().clone();
    // Reopening marks a lost process interrupted and exercises the durable recovery path.
    drop(run.store);
    let mut kernel = lock(&host.kernel).unwrap();
    kernel.sessions = None;
    kernel.session_store().unwrap().recover_runs(&[]).unwrap();
    drop(kernel);
    let resumed = host
        .begin_resume(&json!({"sessionId":run.session,"noIndex":true}))
        .unwrap();
    assert_eq!(resumed.run.prompt, "  question  ");
    assert_eq!(resumed.run.messages, [saved]);
    assert_eq!(resumed.run.history_count, 1);
}

#[test]
fn fresh_cannot_be_combined_with_resume_or_aio() {
    let (_project, _app, host) = fixture();
    assert!(
        host.begin_resume(&json!({"sessionId":"missing","freshSession":true}))
            .is_err()
    );
    assert!(
        host.begin_prompt(
            &json!({"assistantId":"aio","freshSession":true,"prompt":"new","noIndex":true})
        )
        .is_err()
    );
}

#[tokio::test]
async fn kernel_pause_and_continue_control_target_the_active_run() {
    let (_project, _app, host) = fixture();
    let session_id = "aio-session".to_owned();
    let project_root = lock(&host.kernel).unwrap().project_root.clone();
    let control = Arc::new(RunControl {
        cancel: CancellationToken::new(),
        commit_gate: Default::default(),
        output: Default::default(),
        pause_phase: Mutex::new(PausePhase::Running),
        pause_changed: Default::default(),
        session_id: session_id.clone(),
        project_root: project_root.clone(),
        assistant: true,
        approvals: Mutex::new(HashMap::new()),
        approval_ready: Default::default(),
        questions: Mutex::new(HashMap::new()),
        shutdown_question: Default::default(),
        pause_for_resume: Default::default(),
    });
    lock(&host.active)
        .unwrap()
        .insert("active-aio-run".into(), control.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let sink: EventSink = Arc::new(move |event| lock(&captured).unwrap().push(event));

    let paused = host
        .dispatch(
            Request {
                id: json!(1),
                action: "pausePrompt".into(),
                payload: json!({"projectRoot":project_root,"sessionId":session_id,"assistantId":"aio"}),
            },
            sink.clone(),
        )
        .await;
    assert_eq!(paused.kind, "run.control", "{:?}", paused.fields);
    assert_eq!(paused.fields["state"], "waiting_pause");
    assert_eq!(paused.fields["run_id"], "active-aio-run");

    let resumed = host
        .dispatch(
            Request {
                id: json!(2),
                action: "continuePrompt".into(),
                payload: json!({"projectRoot":project_root,"sessionId":session_id,"assistantId":"aio"}),
            },
            sink.clone(),
        )
        .await;
    assert_eq!(resumed.kind, "run.control", "{:?}", resumed.fields);
    assert_eq!(resumed.fields["state"], "running");

    let wrong_owner = host
        .dispatch(
            Request {
                id: json!(3),
                action: "pausePrompt".into(),
                payload: json!({"projectRoot":project_root,"sessionId":"another-session","assistantId":"aio"}),
            },
            sink,
        )
        .await;
    assert_eq!(wrong_owner.kind, "error");
    assert!(
        wrong_owner.fields["error"]
            .as_str()
            .unwrap()
            .contains("no longer active")
    );
    let events = lock(&events).unwrap();
    assert_eq!(events.len(), 2);
    for event in events.iter() {
        assert_eq!(event["type"], "run.control");
        assert_eq!(event["session_id"], session_id);
        assert_eq!(event["assistant_id"], "aio");
    }
}

#[tokio::test]
async fn pause_boundary_waits_until_continue_then_reports_running() {
    let control = Arc::new(RunControl {
        cancel: CancellationToken::new(),
        commit_gate: Default::default(),
        output: Default::default(),
        pause_phase: Mutex::new(PausePhase::Running),
        pause_changed: Default::default(),
        session_id: "aio-session".into(),
        project_root: std::env::current_dir().unwrap(),
        assistant: true,
        approvals: Mutex::new(HashMap::new()),
        approval_ready: Default::default(),
        questions: Mutex::new(HashMap::new()),
        shutdown_question: Default::default(),
        pause_for_resume: Default::default(),
    });
    assert_eq!(control.request_pause().unwrap(), ("waiting_pause", true));

    let (state_tx, mut state_rx) = tokio::sync::mpsc::unbounded_channel();
    let boundary_control = control.clone();
    let boundary = tokio::spawn(async move {
        boundary_control
            .pause_at_boundary(|state| {
                let _ = state_tx.send(state);
                Ok(())
            })
            .await
    });

    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), state_rx.recv())
            .await
            .unwrap(),
        Some("paused")
    );
    assert!(
        !boundary.is_finished(),
        "a paused boundary must block tool work"
    );
    assert!(control.request_continue().unwrap());
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), state_rx.recv())
            .await
            .unwrap(),
        Some("running")
    );
    boundary.await.unwrap().unwrap();
}

#[tokio::test]
async fn cancel_interrupts_a_paused_boundary() {
    let control = Arc::new(RunControl {
        cancel: CancellationToken::new(),
        commit_gate: Default::default(),
        output: Default::default(),
        pause_phase: Mutex::new(PausePhase::Running),
        pause_changed: Default::default(),
        session_id: "aio-session".into(),
        project_root: std::env::current_dir().unwrap(),
        assistant: true,
        approvals: Mutex::new(HashMap::new()),
        approval_ready: Default::default(),
        questions: Mutex::new(HashMap::new()),
        shutdown_question: Default::default(),
        pause_for_resume: Default::default(),
    });
    control.request_pause().unwrap();

    let (state_tx, mut state_rx) = tokio::sync::mpsc::unbounded_channel();
    let boundary_control = control.clone();
    let boundary = tokio::spawn(async move {
        boundary_control
            .pause_at_boundary(|state| {
                let _ = state_tx.send(state);
                Ok(())
            })
            .await
    });
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), state_rx.recv())
            .await
            .unwrap(),
        Some("paused")
    );

    control.request_cancel().unwrap();
    let error = tokio::time::timeout(std::time::Duration::from_secs(2), boundary)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(error.to_string().contains("Run cancelled while paused"));
}

#[tokio::test]
async fn continue_before_the_boundary_cancels_the_pending_pause() {
    let control = RunControl {
        cancel: CancellationToken::new(),
        commit_gate: Default::default(),
        output: Default::default(),
        pause_phase: Mutex::new(PausePhase::Running),
        pause_changed: Default::default(),
        session_id: "aio-session".into(),
        project_root: std::env::current_dir().unwrap(),
        assistant: true,
        approvals: Mutex::new(HashMap::new()),
        approval_ready: Default::default(),
        questions: Mutex::new(HashMap::new()),
        shutdown_question: Default::default(),
        pause_for_resume: Default::default(),
    };
    assert_eq!(control.request_pause().unwrap(), ("waiting_pause", true));
    assert!(control.request_continue().unwrap());
    control
        .pause_at_boundary(|_| panic!("continued runs must not pause"))
        .await
        .unwrap();
}

#[tokio::test]
async fn trusted_question_option_identity_is_bound_to_its_pending_run() {
    let (_project, _app, host) = fixture();
    let foreign = tempfile::tempdir().unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Review the exact contract","noIndex":true}))
        .unwrap();
    let ids = vec!["confirm_contract".to_owned(), "cancel".to_owned()];
    let args = json!({"question":"Confirm the contract?","options":["Confirm","Cancel"]});
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let emit = |event| {
        sender.send(event).unwrap();
    };
    let ask = host.user_question_with_options(&run, &control, &args, Some(&ids), &emit);
    let answer = async {
        let event = receiver.recv().await.unwrap();
        assert_eq!(event["option_ids"], json!(ids));
        let valid = json!({"questionId":event["question_id"],"runId":run.id,"sessionId":run.session,"selectedOptionId":"confirm_contract"});
        for (field, value) in [
            ("selectedOptionId", json!(7)),
            ("selectedOptionId", json!("foreign")),
            ("answer", json!("Different label")),
            ("runId", json!("foreign-run")),
            ("sessionId", json!("foreign-session")),
            ("projectRoot", json!(foreign.path())),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            assert!(
                host.resolve(&invalid, true).is_err(),
                "Invalid decision accepted: {invalid}"
            );
            assert_eq!(lock(&control.questions).unwrap().len(), 1);
        }
        host.resolve(&valid, true).unwrap();
        assert!(host.resolve(&valid, true).is_err());
        event["question_id"].clone()
    };
    let (result, question_id) = tokio::join!(ask, answer);
    let result = result.unwrap();
    assert_eq!(result.output, "Confirm");
    assert_eq!(result.data["question_id"], question_id);
    assert_eq!(result.data["selectedOptionId"], "confirm_contract");
    assert!(lock(&control.questions).unwrap().is_empty());
}

#[tokio::test]
async fn trusted_question_preserves_free_text_without_confirmation_provenance() {
    let (_project, _app, host) = fixture();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Review the exact contract","noIndex":true}))
        .unwrap();
    let ids = vec!["confirm_contract".to_owned()];
    let args = json!({"question":"Confirm?","options":["Confirm"]});
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let emit = |event| {
        sender.send(event).unwrap();
    };
    let ask = host.user_question_with_options(&run, &control, &args, Some(&ids), &emit);
    let answer = async {
        let event = receiver.recv().await.unwrap();
        host.resolve(&json!({"questionId":event["question_id"],"runId":run.id,"sessionId":run.session,"answer":"Confirm"}),true).unwrap();
    };
    let (result, ()) = tokio::join!(ask, answer);
    let result = result.unwrap();
    assert_eq!(result.output, "Confirm");
    assert!(result.data.get("selectedOptionId").is_none());
    assert!(
        host.user_question(
            &run,
            &control,
            &json!({"question":"Forged?","options":["Confirm"],"option_ids":["confirm_contract"]}),
            &|_| {}
        )
        .await
        .is_err()
    );
    assert!(lock(&control.questions).unwrap().is_empty());
}

#[tokio::test]
async fn cancelled_trusted_question_cannot_grant_confirmation() {
    let (_project, _app, host) = fixture();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Review the exact contract","noIndex":true}))
        .unwrap();
    let ids = vec!["confirm_contract".to_owned()];
    let args = json!({"question":"Confirm?","options":["Confirm"]});
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let emit = |event| {
        sender.send(event).unwrap();
    };
    let ask = host.user_question_with_options(&run, &control, &args, Some(&ids), &emit);
    let answer = async {
        let event = receiver.recv().await.unwrap();
        host.resolve(&json!({"questionId":event["question_id"],"runId":run.id,"sessionId":run.session,"cancelled":true,"selectedOptionId":"confirm_contract"}),true).unwrap();
    };
    let (result, ()) = tokio::join!(ask, answer);
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert!(lock(&control.questions).unwrap().is_empty());
}

#[test]
fn recovery_integration_prepare_binds_checkpoint_to_the_actual_saved_run() {
    let (_project, app, host) = fixture();
    let prompt = "  \u{feff}原始输入\r\n😀  ";
    let pending = host
        .begin_prompt(&json!({"prompt":prompt,"noIndex":true}))
        .unwrap();
    let sessions = lock(&pending.run.store).unwrap();
    let database = rusqlite::Connection::open_with_flags(
        &sessions.database_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let request: String = database
        .query_row(
            "SELECT request FROM task_runs WHERE id=? AND session_id=?",
            rusqlite::params![pending.run.id, pending.run.session],
            |row| row.get(0),
        )
        .unwrap();
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(request["prompt"], prompt);
    let checkpoint = request["_native_recovery_checkpoint"]
        .as_str()
        .expect("Actual Host run must durably reference its recovery checkpoint");
    let ledger = rusqlite::Connection::open_with_flags(
        app.path().join(".reverie/recovery/recovery.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let (state, run_id): (String, String) = ledger
        .query_row(
            "SELECT state,run_id FROM checkpoints WHERE id=?",
            [checkpoint],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "bound");
    assert_eq!(run_id, pending.run.id);
    assert_eq!(
        sessions
            .history(&pending.run.session)
            .unwrap()
            .last()
            .unwrap()["content"],
        prompt
    );
}

#[tokio::test]
async fn recovery_integration_real_file_tool_records_binary_preimage_and_never_replays() {
    let (project, app, host) = fixture();
    let original = b"\xff\x00\xef\xbb\xbfkeep\r\n";
    let file = project.path().join("tracked.bin");
    std::fs::write(&file, original).unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Apply exactly once","noIndex":true}))
        .unwrap();
    let arguments =
        json!({"path":"tracked.bin","content":"  \u{feff}原文\r\n😀  ","overwrite":true});
    let call = ToolCall {
        id: "tracked-call".into(),
        name: "create_file".into(),
        arguments: arguments.to_string(),
    };
    let result = host
        .tool(&run, &control, &call, &arguments, &|_| {})
        .await
        .unwrap();
    assert!(result.success, "{result:?}");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        arguments["content"].as_str().unwrap().as_bytes()
    );
    let ledger = rusqlite::Connection::open_with_flags(
        app.path().join(".reverie/recovery/recovery.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("Real Host file write must have a separate durable recovery ledger");
    let (state, encoded): (String, String) = ledger
        .query_row(
            "SELECT state,record FROM file_operations WHERE run_id=? AND call_id=?",
            rusqlite::params![run.id, call.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "applied");
    let record: Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(record["before"]["bytes"], json!(original.to_vec()));
    assert_eq!(
        record["after"]["bytes"],
        json!(arguments["content"].as_str().unwrap().as_bytes())
    );
    let again = host
        .tool(&run, &control, &call, &arguments, &|_| {})
        .await
        .unwrap();
    assert!(again.success, "{again:?}");
    assert_eq!(
        ledger
            .query_row("SELECT count(*) FROM file_operations", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    std::fs::write(&file, b"foreign third state").unwrap();
    let retry = host.tool(&run, &control, &call, &arguments, &|_| {}).await;
    assert!(retry.is_err() || !retry.unwrap().success);
    assert_eq!(std::fs::read(&file).unwrap(), b"foreign third state");
}

#[tokio::test]
async fn recovery_integration_read_route_is_observe_only_for_absent_and_corrupt_ledgers() {
    let (_project, app, host) = fixture();
    let request = || Request {
        id: json!(1),
        action: "getRecovery".into(),
        payload: json!({}),
    };
    let directory = app.path().join(".reverie/recovery");
    let reply = host.dispatch(request(), Arc::new(|_| {})).await;
    assert_eq!(reply.kind, "recovery");
    assert_eq!(reply.fields["recovery"]["available"], false);
    assert_eq!(
        reply.fields["recovery"]["diagnostic"]["code"],
        "missing_native_ledger"
    );
    assert!(!directory.exists());
    std::fs::create_dir_all(&directory).unwrap();
    let database = directory.join("recovery.sqlite3");
    let corrupt = b"keep original corrupt ledger\x00\xff";
    std::fs::write(&database, corrupt).unwrap();
    let reply = host.dispatch(request(), Arc::new(|_| {})).await;
    assert_eq!(reply.kind, "recovery");
    assert_eq!(reply.fields["recovery"]["available"], false);
    assert_eq!(
        reply.fields["recovery"]["diagnostic"]["code"],
        "invalid_native_ledger"
    );
    assert_eq!(std::fs::read(&database).unwrap(), corrupt);
    assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
}

#[tokio::test]
async fn recovery_integration_read_route_reports_bound_actual_checkpoint_and_write_without_private_bytes()
 {
    let (project, _app, host) = fixture();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"tracked request","noIndex":true}))
        .unwrap();
    let args = json!({"path":"created.txt","content":"PRIVATE_FILE_PAYLOAD"});
    let call = ToolCall {
        id: "created-call".into(),
        name: "create_file".into(),
        arguments: args.to_string(),
    };
    assert!(
        host.tool(&run, &control, &call, &args, &|_| {})
            .await
            .unwrap()
            .success
    );
    let reply = host
        .dispatch(
            Request {
                id: json!(1),
                action: "getRecovery".into(),
                payload: json!({"sessionId":run.session}),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "recovery");
    let snapshot = &reply.fields["recovery"];
    assert_eq!(snapshot["available"], true);
    assert_eq!(snapshot["summary"]["total_operations"], 1);
    assert_eq!(snapshot["checkpoints"].as_array().unwrap().len(), 1);
    let encoded = serde_json::to_string(snapshot).unwrap();
    assert!(!encoded.contains("PRIVATE_FILE_PAYLOAD"));
    assert!(!encoded.contains(&project.path().display().to_string()));
    assert!(!encoded.contains("native_disk_recoveries"));
}

async fn recovery_written_session() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    KernelHost,
    String,
    String,
    i64,
) {
    let (project, app, host) = fixture();
    std::fs::write(project.path().join("restore.bin"), b"\xff\x00original\r\n").unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"  Exact input\r\n😀  ","noIndex":true}))
        .unwrap();
    let args = json!({"path":"restore.bin","content":"changed\r\n","overwrite":true});
    let call = ToolCall {
        id: "restore-write".into(),
        name: "create_file".into(),
        arguments: args.to_string(),
    };
    assert!(
        host.tool(&run, &control, &call, &args, &|_| {})
            .await
            .unwrap()
            .success
    );
    let checkpoint = run.recovery.checkpoint_id().to_owned();
    let session = run.session.clone();
    lock(&run.store)
        .unwrap()
        .update_run(&session, &run.id, "completed", 1, None, None)
        .unwrap();
    lock(&host.active).unwrap().remove(&run.id);
    drop(run);
    let revision = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .page(&session, None, 1)
        .unwrap()
        .revision;
    (project, app, host, session, checkpoint, revision)
}

#[tokio::test]
async fn recovery_integration_public_confirmed_rollback_restores_bytes_and_preserves_private_proof()
{
    let (project, _app, host, session, checkpoint, revision) = recovery_written_session().await;
    let payload = json!({"sessionId":session,"checkpointId":checkpoint,"expectedRevision":revision,"confirmed":true,"operationId":"actual-restore"});
    let reply = host
        .dispatch(
            Request {
                id: json!(1),
                action: "rollbackCheckpoint".into(),
                payload: payload.clone(),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "rollback.result", "{reply:?}");
    assert_eq!(reply.fields["result"]["success"], true, "{reply:?}");
    assert_eq!(
        std::fs::read(project.path().join("restore.bin")).unwrap(),
        b"\xff\x00original\r\n"
    );
    {
        let mut kernel = lock(&host.kernel).unwrap();
        let store = kernel.session_store().unwrap();
        let page = store.page(&session, None, 200).unwrap();
        assert!(page.messages.is_empty());
        assert!(!page.metadata.contains_key("native_disk_recoveries"));
        let archives = page.metadata["full_transcript_archives"]
            .as_array()
            .unwrap();
        assert!(!archives.is_empty());
        assert!(
            archives
                .iter()
                .all(|entry| entry.get("path").is_none() && entry.get("checkpoint").is_none()),
            "Public recovery archive entries must not expose managed checkpoint paths: {archives:?}"
        );
        let exported = store.export_transcript(&session).unwrap();
        assert!(exported["metadata"].get("native_disk_recoveries").is_none());
        let raw: String = store
            .db
            .query_row(
                "SELECT metadata FROM conversations WHERE id=?",
                [&session],
                |row| row.get(0),
            )
            .unwrap();
        assert!(serde_json::from_str::<Value>(&raw).unwrap()["native_disk_recoveries"].is_object());
    }
    let again = host
        .dispatch(
            Request {
                id: json!(2),
                action: "rollbackCheckpoint".into(),
                payload,
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(again.kind, "rollback.result", "{again:?}");
    assert_eq!(again.fields["result"]["success"], true, "{again:?}");
    assert!(lock(&host.context_jobs).unwrap().is_empty());
}

#[tokio::test]
async fn recovery_integration_public_rollback_rejects_missing_confirmation_stale_revision_and_read_only()
 {
    let (project, _app, host, session, checkpoint, revision) = recovery_written_session().await;
    let base = json!({"sessionId":session,"checkpointId":checkpoint,"expectedRevision":revision,"confirmed":true});
    for (key, value) in [
        ("confirmed", json!(false)),
        ("expectedRevision", json!(revision - 1)),
        ("expectedRevision", Value::Null),
    ] {
        let mut payload = base.clone();
        payload[key] = value;
        let reply = host
            .dispatch(
                Request {
                    id: json!(key),
                    action: "rollbackCheckpoint".into(),
                    payload,
                },
                Arc::new(|_| {}),
            )
            .await;
        assert!(
            reply.kind == "error" || reply.fields["result"]["success"] == false,
            "{reply:?}"
        );
        assert_eq!(
            std::fs::read(project.path().join("restore.bin")).unwrap(),
            b"changed\r\n"
        );
    }
    let path = lock(&host.kernel).unwrap().config.path.clone();
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    config["security"]["permission_level"] = json!("read_only");
    crate::config::atomic_json(&path, &config).unwrap();
    let reply = host
        .dispatch(
            Request {
                id: json!("readonly"),
                action: "rollbackCheckpoint".into(),
                payload: base,
            },
            Arc::new(|_| {}),
        )
        .await;
    assert!(
        reply.kind == "error" || reply.fields["result"]["success"] == false,
        "{reply:?}"
    );
    assert_eq!(
        std::fs::read(project.path().join("restore.bin")).unwrap(),
        b"changed\r\n"
    );
}

#[test]
fn recovery_integration_public_pages_export_and_fork_exclude_only_private_proof() {
    let (_project, _app, host) = fixture();
    let mut kernel = lock(&host.kernel).unwrap();
    let store = kernel.session_store().unwrap();
    let page = store
        .create(
            None,
            serde_json::Map::from_iter([
                (
                    "native_disk_recoveries".into(),
                    json!({"internal":{"archive":"PRIVATE_NATIVE_PATH"}}),
                ),
                ("unrelated".into(), json!({"exact":"keep\r\n"})),
            ]),
        )
        .unwrap();
    assert!(!page.metadata.contains_key("native_disk_recoveries"));
    assert_eq!(page.metadata["unrelated"]["exact"], "keep\r\n");
    let exported = store.export_transcript(&page.id).unwrap();
    assert!(exported["metadata"].get("native_disk_recoveries").is_none());
    assert_eq!(exported["metadata"]["unrelated"]["exact"], "keep\r\n");
    assert!(
        store
            .context_snapshot(&page.id)
            .unwrap()
            .metadata
            .contains_key("native_disk_recoveries")
    );
    let fork = store
        .fork_transcript(&page.id, page.revision, None, Some("fork"), None)
        .unwrap();
    assert!(!fork.metadata.contains_key("native_disk_recoveries"));
}

#[tokio::test]
async fn recovery_integration_public_queue_binds_original_checkpoint_holds_lease_and_releases_on_terminal()
 {
    let (project, app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let payload = json!({"sessionId":page.id,"runId":"queued-file-run","configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "executionRoot":project.path(),"request":{"prompt":"  queued\r\n😀  "}});
    let reply = host
        .dispatch(
            Request {
                id: json!(1),
                action: "queueConversationRun".into(),
                payload: payload.clone(),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "conversation.run", "{reply:?}");
    let revision = reply.fields["revision"].clone();
    let (checkpoint, owner) = {
        let mut kernel = lock(&host.kernel).unwrap();
        let sessions = kernel.session_store().unwrap();
        let raw: String = sessions
            .db
            .query_row(
                "SELECT request FROM task_runs WHERE id='queued-file-run'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved["prompt"], "  queued\r\n😀  ");
        let checkpoint = saved["_native_recovery_checkpoint"]
            .as_str()
            .expect("Queue must bind its durable recovery checkpoint before returning success")
            .to_owned();
        let owner = crate::recovery::RecoveryOwner::new(&sessions.database_path, &page.id).unwrap();
        (checkpoint, owner)
    };
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    assert_eq!(
        ledger
            .checkpoint_for_run(&owner, "queued-file-run")
            .unwrap()
            .unwrap()
            .id,
        checkpoint
    );
    assert!(
        ledger
            .exclusive_leases(&[project.path().to_path_buf()])
            .is_err()
    );
    let again = host
        .dispatch(
            Request {
                id: json!(2),
                action: "queueConversationRun".into(),
                payload: payload.clone(),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(again.kind, "conversation.run", "{again:?}");
    assert_eq!(ledger.checkpoints(&owner).unwrap().len(), 1);
    let mut changed = payload.clone();
    changed["request"]["prompt"] = json!("changed");
    assert_eq!(
        host.dispatch(
            Request {
                id: json!(3),
                action: "queueConversationRun".into(),
                payload: changed
            },
            Arc::new(|_| {})
        )
        .await
        .kind,
        "error"
    );
    let terminal = json!({"sessionId":page.id,"runId":"queued-file-run","state":"cancelled","revision":revision});
    let foreign = tempfile::tempdir().unwrap();
    let mut moved = terminal.clone();
    moved["executionRoot"] = json!(foreign.path());
    assert_eq!(
        host.dispatch(
            Request {
                id: json!("moved"),
                action: "updateConversationRun".into(),
                payload: moved
            },
            Arc::new(|_| {})
        )
        .await
        .kind,
        "error"
    );
    let stopped = host
        .dispatch(
            Request {
                id: json!(4),
                action: "updateConversationRun".into(),
                payload: terminal,
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(stopped.kind, "conversation.run", "{stopped:?}");
    assert!(
        ledger
            .exclusive_leases(&[project.path().to_path_buf()])
            .is_ok()
    );
}

#[tokio::test]
async fn recovery_integration_actual_start_takes_over_the_queued_checkpoint_without_stale_lease() {
    let (project, app, host) = fixture();
    let page = lock(&host.kernel)
        .unwrap()
        .create_session(None, None, None)
        .unwrap();
    let payload = json!({"sessionId":page.id,"runId":"queued-takeover","configuration":page.metadata["runtime_config"],"configurationRevision":page.revision,
        "executionRoot":project.path(),"request":{"prompt":"exact queued prompt","noIndex":true}});
    let reply = host
        .dispatch(
            Request {
                id: json!(1),
                action: "queueConversationRun".into(),
                payload,
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "conversation.run", "{reply:?}");
    let pending=host.begin_prompt(&json!({"sessionId":page.id,"runId":"queued-takeover","prompt":"exact queued prompt","noIndex":true})).unwrap();
    let checkpoint = pending.run.recovery.checkpoint_id().to_owned();
    lock(&pending.run.store)
        .unwrap()
        .finish_run(&page.id, &pending.run.id, "completed", &json!({}))
        .unwrap();
    lock(&host.active).unwrap().remove(&pending.run.id);
    drop(pending);
    let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
    let database = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .database_path
        .clone();
    let owner = crate::recovery::RecoveryOwner::new(&database, &page.id).unwrap();
    assert_eq!(ledger.checkpoints(&owner).unwrap().len(), 1);
    assert_eq!(
        ledger
            .checkpoint_for_run(&owner, "queued-takeover")
            .unwrap()
            .unwrap()
            .id,
        checkpoint
    );
    assert!(
        ledger
            .exclusive_leases(&[project.path().to_path_buf()])
            .is_ok()
    );
}

#[tokio::test]
async fn recovery_integration_rollback_remains_observable_and_cancellable_while_worker_is_pending()
{
    let (project, _app, host, session, checkpoint, revision) = recovery_written_session().await;
    let host = Arc::new(host);
    let (arrived, mut events) = tokio::sync::mpsc::unbounded_channel();
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let sink: EventSink = Arc::new(move |event| {
        arrived.send(event).unwrap();
        wait.lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    });
    let runner = host.clone();
    let payload = json!({"sessionId":session,"checkpointId":checkpoint,"expectedRevision":revision,"confirmed":true,"operationId":"pending-recovery"});
    let rollback = tokio::spawn(async move {
        runner
            .dispatch(
                Request {
                    id: json!(1),
                    action: "rollbackCheckpoint".into(),
                    payload,
                },
                sink,
            )
            .await
    });
    let event = events.recv().await.unwrap();
    assert_eq!(event["operation_id"], "pending-recovery");
    let observed = Arc::new(AtomicBool::new(false));
    let finished = observed.clone();
    let inspector = host.clone();
    let reader = std::thread::spawn(move || {
        inspector.project_root().unwrap();
        finished.store(true, Ordering::SeqCst);
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let responsive = observed.load(Ordering::SeqCst);
    let wrong = tempfile::tempdir().unwrap();
    assert!(
        host.stop_context_job(
            &json!({"operationId":"pending-recovery","projectRoot":wrong.path()})
        )
        .is_err()
    );
    host.stop_context_job(&json!({"operationId":"pending-recovery","projectRoot":project.path()}))
        .unwrap();
    release.send(()).unwrap();
    let reply = rollback.await.unwrap();
    reader.join().unwrap();
    assert_eq!(reply.kind, "rollback.result", "{reply:?}");
    assert_eq!(reply.fields["result"]["status"], "cancelled", "{reply:?}");
    assert_eq!(
        std::fs::read(project.path().join("restore.bin")).unwrap(),
        b"changed\r\n"
    );
    assert!(lock(&host.context_jobs).unwrap().is_empty());
    assert!(
        responsive,
        "A pending recovery must not hold the shared Kernel mutex while waiting or restoring files"
    );
}

#[test]
fn recovery_integration_aio_restore_keeps_private_checkpoint_paths_out_of_original_boundary_and_public_metadata()
 {
    let directory = tempfile::tempdir().unwrap();
    let mut store = crate::session::SessionStore::open_assistant(directory.path()).unwrap();
    store
        .db
        .execute(
            "INSERT INTO conversations VALUES ('aio-mainline','AiO','created','updated',?1,1,0,0)",
            [serde_json::to_string(
                &json!({"assistant_id":"aio","runtime_config":{"model":"kept"}}),
            )
            .unwrap()],
        )
        .unwrap();
    store
        .append(
            "aio-mainline",
            "before",
            &[
                json!({"role":"user","content":"exact before\r\n😀"}),
                json!({"role":"assistant","content":"answer"}),
            ],
        )
        .unwrap();
    let source = store.context_snapshot("aio-mainline").unwrap();
    let checkpoint = store.checkpoint_context(&source).unwrap();
    store
        .append(
            "aio-mainline",
            "after",
            &[json!({"role":"user","content":"after"})],
        )
        .unwrap();
    let current = store.context_snapshot("aio-mainline").unwrap();
    let prepared = store
        .prepare_disk_recovery(&checkpoint, &current.source)
        .unwrap();
    let event = store
        .commit_disk_recovery(&prepared, "private-boundary-test")
        .unwrap();
    let restored = store.context_snapshot("aio-mainline").unwrap();
    assert_eq!(
        &restored.records[..current.records.len()],
        current.records.as_slice()
    );
    let boundary: Value = serde_json::from_str(&restored.records.last().unwrap().payload).unwrap();
    assert!(
        boundary["native_context"].get("checkpoint").is_none(),
        "New original recovery boundary must store only a safe checkpoint identity"
    );
    assert_eq!(
        boundary["native_context"]["checkpoint_identity"]["sha256"],
        checkpoint.sha256
    );
    let page = store.page("aio-mainline", None, 200).unwrap();
    assert!(
        page.metadata["native_context_projection"]
            .get("checkpoint")
            .is_none()
    );
    assert!(page.metadata["native_context_projection"]["checkpoint_identity"].is_object());
    assert!(
        page.metadata["full_transcript_archives"][0]
            .get("path")
            .is_none()
    );
    let exported = store.export_transcript("aio-mainline").unwrap();
    assert!(
        exported["metadata"]["native_context_projection"]
            .get("checkpoint")
            .is_none()
    );
    assert!(
        exported["metadata"]["full_transcript_archives"][0]
            .get("checkpoint")
            .is_none()
    );
    assert_eq!(
        store
            .read_disk_recovery_event("aio-mainline", "private-boundary-test")
            .unwrap(),
        Some(event)
    );
    assert_eq!(
        store.context_snapshot("aio-mainline").unwrap().metadata["native_context_projection"]["checkpoint"]
            ["path"],
        json!(checkpoint.path)
    );
    let original = restored.records.last().unwrap();
    for field in [
        "sha256",
        "source",
        "recovery_journal_id",
        "event_id",
        "checkpoint",
    ] {
        let mut forged = boundary.clone();
        let native = &mut forged["native_context"];
        match field {
            "sha256" => native["checkpoint_identity"]["sha256"] = json!("wrong"),
            "source" => native["checkpoint_identity"]["source"]["session_id"] = json!("foreign"),
            "checkpoint" => native["checkpoint"] = json!({"path":"must-not-be-accepted"}),
            _ => native[field] = json!("wrong"),
        }
        let payload = serde_json::to_string(&forged).unwrap();
        let checksum: String = <sha2::Sha256 as sha2::Digest>::digest(payload.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        store.db.execute(
            "UPDATE messages SET payload=?1,digest=?2 WHERE session_id='aio-mainline' AND sequence=?3",
            rusqlite::params![payload, checksum, original.sequence],
        ).unwrap();
        assert!(store.context_snapshot("aio-mainline").is_err(), "{field}");
        assert!(store.history("aio-mainline").is_err(), "{field}");
    }
    store.db.execute(
        "UPDATE messages SET payload=?1,digest=?2 WHERE session_id='aio-mainline' AND sequence=?3",
        rusqlite::params![original.payload, original.digest, original.sequence],
    ).unwrap();
    assert_eq!(
        store.context_snapshot("aio-mainline").unwrap().records,
        restored.records
    );
}

#[tokio::test]
async fn plugin_command_empty_ceiling_denies_native_file_execution_before_approval() {
    let (project, app, host) = fixture();
    let source = project.path().join("command-ceiling-source");
    std::fs::create_dir_all(source.join("commands")).unwrap();
    std::fs::write(
        source.join("plugin.json"),
        r#"{"name":"host-command-ceiling","version":"1.0.0","license":"MIT"}"#,
    )
    .unwrap();
    std::fs::write(source.join("LICENSE"), "MIT first-party isolated test\n").unwrap();
    std::fs::write(source.join("commands/deny.md"), "---\nname: deny\nallowed-tools: []\nmodel: inherit\n---\nKEEP_APPROVED_BODY_中文😀 $ARGUMENTS\n").unwrap();
    let plugins = crate::plugins::PluginStore::new(app.path()).unwrap();
    let prepared = plugins
        .prepare(
            app.path(),
            serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    plugins.activate(serde_json::from_value(json!({"plugin_id":prepared["plugin_id"],"candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginTrust", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"trusted":true,"candidate_sha256":prepared["candidate"]["sha256"],"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginEnabled", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"enabled":true,"projectRoot":project.path()})).unwrap()).unwrap();
    let owners = plugins.leases(project.path(), &|| false).unwrap();
    let definitions = crate::plugins::components::command_definitions(&owners, "reverie").unwrap();
    let prompt = format!("/{}  exact 原文\r\n😀 ", definitions[0].qualified_name);
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":prompt,"noIndex":true}))
        .unwrap();
    let before = lock(&run.store)
        .unwrap()
        .context_snapshot(&run.session)
        .unwrap();
    let call = ToolCall {
        id: "unadvertised-create".into(),
        name: "create_file".into(),
        arguments: r#"{"path":"ceiling-must-not-write.txt","content":"blocked"}"#.into(),
    };
    let arguments: Value = serde_json::from_str(&call.arguments).unwrap();
    let events = Mutex::new(Vec::new());
    let result = host
        .start_tool(
            &run,
            &control,
            &call,
            &arguments,
            None,
            &mut VecDeque::new(),
            &|event| events.lock().unwrap().push(event),
        )
        .await;
    assert!(
        result.is_err(),
        "plugin empty ceiling must reject a real native create before approval or side effects"
    );
    assert!(!project.path().join("ceiling-must-not-write.txt").exists());
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|event| event["type"] == "approval.request")
    );
    let (message, activity) = KernelHost::tool_message(&mut run, &control, &call, result).unwrap();
    assert_eq!(activity["success"], false);
    assert_eq!(activity["status"], "error");
    assert_eq!(message["tool_call_id"], call.id);
    let after = lock(&run.store)
        .unwrap()
        .context_snapshot(&run.session)
        .unwrap();
    assert_eq!(before.records, after.records);
    assert_eq!(
        after.records.last().map(
            |record| serde_json::from_str::<Value>(&record.payload).unwrap()["content"].clone()
        ),
        Some(json!(prompt))
    );
}

async fn installed_projection_command(project: &std::path::Path, app: &std::path::Path) -> String {
    let source = project.join("source-bound-command");
    std::fs::create_dir_all(source.join("commands")).unwrap();
    std::fs::write(
        source.join("plugin.json"),
        r#"{"name":"bound-command","version":"1.0.0","license":"MIT"}"#,
    )
    .unwrap();
    std::fs::write(
        source.join("LICENSE"),
        "MIT first-party source-bound command test\n",
    )
    .unwrap();
    std::fs::write(source.join("commands/verify.md"), "---\nname: verify\narguments: [target]\nallowed-tools: []\nmodel: inherit\n---\nBOUND_BODY_中文😀\nposition=$0\nnamed=$target\nraw=$ARGUMENTS\n").unwrap();
    let plugins = crate::plugins::PluginStore::new(app).unwrap();
    let prepared = plugins
        .prepare(
            app,
            serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    plugins.activate(serde_json::from_value(json!({"plugin_id":prepared["plugin_id"],"candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginTrust", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"trusted":true,"candidate_sha256":prepared["candidate"]["sha256"],"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
    plugins
        .control(
            "setPluginEnabled",
            serde_json::from_value(
                json!({"pluginId":prepared["plugin_id"],"enabled":true,"projectRoot":project}),
            )
            .unwrap(),
        )
        .unwrap();
    let owners = plugins.leases(project, &|| false).unwrap();
    let definitions = crate::plugins::components::command_definitions(&owners, "reverie").unwrap();
    format!("/{}", definitions[0].qualified_name)
}

#[tokio::test]
async fn plugin_command_model_view_binds_only_current_transcript_source() {
    let (project, app, host) = fixture();
    let slash = installed_projection_command(project.path(), app.path()).await;
    let raw = format!("{slash} \"目标 文件😀\"  \r\n");
    let session = {
        let mut kernel = lock(&host.kernel).unwrap();
        let page = kernel.create_session(None, None, None).unwrap();
        kernel.session_store().unwrap().append(&page.id, "original-duplicate-command", &[
            json!({"role":"user","content":raw,"native_plugin_command":{"forged":true}}),
            json!({"role":"assistant","content":"Earlier immutable user text stays literal."})
        ]).unwrap();
        page.id
    };
    let PendingRun { mut run, .. } = host
        .begin_prompt(&json!({"sessionId":session,"prompt":raw,"noIndex":true}))
        .unwrap();
    let before = lock(&run.store)
        .unwrap()
        .context_snapshot(&run.session)
        .unwrap();
    assert_eq!(before.records.len(), 3);
    let projected = run.desktop_messages().await.unwrap().into_owned();
    assert!(projected[2]["content"].as_str().is_some_and(|text| text.contains("BOUND_BODY_中文😀\nposition=目标 文件😀\nnamed=目标 文件😀\nraw=\"目标 文件😀\"  \r\n")), "the provider-bound current user message must consume the frozen full command body and exact arguments");
    assert_eq!(projected[0]["content"], raw);
    assert_eq!(run.messages[2]["content"], raw);
    assert_eq!(
        before.records,
        lock(&run.store)
            .unwrap()
            .context_snapshot(&run.session)
            .unwrap()
            .records
    );
    run.messages.insert(
        0,
        json!({"role":"system","content":"Ordinary host instructions"}),
    );
    let projected = run.desktop_messages().await.unwrap().into_owned();
    assert_eq!(projected[1]["content"], raw);
    assert!(
        projected[3]["content"]
            .as_str()
            .unwrap()
            .contains("BOUND_BODY_中文😀")
    );
    assert_eq!(
        projected
            .iter()
            .filter(|message| message["content"]
                .as_str()
                .is_some_and(|text| text.contains("BOUND_BODY_中文😀")))
            .count(),
        1
    );
}

#[tokio::test]
async fn plugin_command_handoff_uses_model_view_while_checkpoint_keeps_raw_source() {
    let (project, app, host) = fixture();
    let slash = installed_projection_command(project.path(), app.path()).await;
    let raw = format!("{slash} target");
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":raw,"noIndex":true}))
        .unwrap();
    let (snapshot, checkpoint) = {
        let store = lock(&run.store).unwrap();
        let snapshot = store.context_snapshot(&run.session).unwrap();
        let checkpoint = store.checkpoint_context(&snapshot).unwrap();
        (snapshot, checkpoint)
    };
    let command = run.plugin_command.as_ref().unwrap();
    let projected = command.model_snapshot(&snapshot).unwrap();
    assert_eq!(projected.source, snapshot.source);
    assert_eq!(projected.records, snapshot.records);
    let request = crate::compaction::prepare(
        &projected,
        &checkpoint,
        crate::compaction::CompactionKind::Handoff,
        &crate::compaction::CompactionOptions {
            max_tokens: 128_000,
            ..Default::default()
        },
    )
    .unwrap()
    .unwrap();
    assert!(
        request.messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("BOUND_BODY_中文😀")
    );
    assert_eq!(request.source, snapshot.source);
    let document: Value =
        serde_json::from_slice(&std::fs::read(&checkpoint.path).unwrap()).unwrap();
    assert_eq!(
        document["records"][0]["payload"],
        snapshot.records[0].payload
    );
    assert!(!snapshot.records[0].payload.contains("BOUND_BODY_中文😀"));
    let mut forged = snapshot.clone();
    forged.records[0].digest = "forged".into();
    assert!(command.model_snapshot(&forged).is_err());
    let mut catalog = super::tool_catalog_for("reverie");
    assert!(!catalog.is_empty());
    host.restrict_plugin_catalog(&run, &control.cancel, &mut catalog)
        .unwrap();
    assert!(catalog.is_empty());
    crate::plugins::PluginStore::new(app.path())
        .unwrap()
        .control(
            "setPluginEnabled",
            serde_json::from_value(json!({"pluginId":command.plan.definition.owner.id,
            "enabled":false,"projectRoot":project.path()}))
            .unwrap(),
        )
        .unwrap();
    assert!(run.plugin_messages().is_err());
    assert!(
        host.restrict_plugin_catalog(&run, &control.cancel, &mut catalog)
            .is_err()
    );
}

#[tokio::test]
async fn plugin_command_survives_committed_compaction_with_unchanged_attachment_and_raw_rows() {
    use crate::compaction::{
        CompactionKind, CompactionOptions, CompactionOutcome, CompactionResponse,
    };
    let (project, app, host) = fixture();
    let slash = installed_projection_command(project.path(), app.path()).await;
    let raw = format!("{slash} \"目标 文件😀\"  \r\n");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([11, 22, 33, 255]))
        .save(project.path().join("image.png"))
        .unwrap();
    let image_before = std::fs::read(project.path().join("image.png")).unwrap();
    let session = {
        let mut kernel = lock(&host.kernel).unwrap();
        let page = kernel.create_session(None, None, None).unwrap();
        let mut old = Vec::new();
        for index in 0..12 {
            old.push(json!({"role":"user","content":if index==0 {raw.clone()}else {format!("old {index}: {}", "independent older source words ".repeat(400))}}));
            old.push(json!({"role":"assistant","content":"Older result preserved in immutable storage. ".repeat(100)}));
        }
        kernel
            .session_store()
            .unwrap()
            .append(&page.id, "old-history", &old)
            .unwrap();
        page.id
    };
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"sessionId":session,"prompt":raw,
        "attachments":[{"relativePath":"image.png"}],"noIndex":true}))
        .unwrap();
    let before = lock(&run.store)
        .unwrap()
        .context_snapshot(&run.session)
        .unwrap();
    let original_parts = run.messages.last().unwrap()["content"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        original_parts
            .iter()
            .any(|part| part["type"] == "local_image")
    );
    let view = run.plugin_messages().unwrap().into_owned();
    let expanded = view.last().unwrap()["content"].as_array().unwrap();
    assert_eq!(&expanded[1..], original_parts.as_slice());
    assert!(
        expanded[0]["text"]
            .as_str()
            .unwrap()
            .contains("BOUND_BODY_中文😀")
    );
    assert_eq!(view[0]["content"], raw);
    for (index, kind) in [CompactionKind::Compression, CompactionKind::Handoff]
        .into_iter()
        .enumerate()
    {
        let (snapshot, checkpoint) = {
            let store = lock(&run.store).unwrap();
            let snapshot = store.context_snapshot(&run.session).unwrap();
            let checkpoint = store.checkpoint_context(&snapshot).unwrap();
            (snapshot, checkpoint)
        };
        let projected = run
            .plugin_command
            .as_ref()
            .unwrap()
            .model_snapshot(&snapshot)
            .unwrap();
        let request = crate::compaction::prepare(
            &projected,
            &checkpoint,
            kind,
            &CompactionOptions {
                max_tokens: 128_000,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        let text = if kind == CompactionKind::Compression {
            "Older history preserved.".into()
        } else {
            json!({"project_goal":"Preserve exact plugin task and attachment","latest_user_request":raw,
                "current_state":["Continue original fixed command"],"completed_work":["History compressed"],
                "open_problems":["Finish the saved task"],"critical_constraints":["Keep all original bytes"],
                "next_actions":["Use the fixed command"],"resume_instructions":["Continue with the current saved source"]}).to_string()
        };
        let CompactionOutcome::Ready(prepared) =
            crate::compaction::complete(&request, CompactionResponse::Text(text), &run.model)
                .unwrap()
        else {
            panic!("Actual compaction must reduce this complete older history");
        };
        let current = lock(&run.store)
            .unwrap()
            .segment_context_checked(
                &snapshot,
                &checkpoint,
                &prepared,
                &format!("actual-compaction-{index}"),
                Some(&run.id),
                || lock(&control.commit_gate),
            )
            .unwrap();
        assert_eq!(
            &current.records[..before.records.len()],
            before.records.as_slice()
        );
        run.messages = current.messages();
        run.messages.insert(
            0,
            json!({"role":"system","content":"Host instructions survive actual projection"}),
        );
        let messages = run.desktop_messages().await.unwrap().into_owned();
        let parts = messages.last().unwrap()["content"].as_array().unwrap();
        assert_eq!(&parts[1..], original_parts.as_slice());
        assert!(
            parts[0]["text"]
                .as_str()
                .unwrap()
                .contains("BOUND_BODY_中文😀")
        );
        assert_eq!(
            std::fs::read(project.path().join("image.png")).unwrap(),
            image_before
        );
    }
}

#[tokio::test]
async fn plugin_command_cold_resume_keeps_original_binding_and_rechecks_revocation() {
    let (project, app, host) = fixture();
    let slash = installed_projection_command(project.path(), app.path()).await;
    let raw = format!("{slash} \"目标 文件😀\"  \r\n");
    let PendingRun { run, .. } = host
        .begin_prompt(&json!({"prompt":raw,"noIndex":true}))
        .unwrap();
    let session = run.session.clone();
    let command = run.plugin_command.as_ref().unwrap();
    let plugin = command.plan.definition.owner.id.clone();
    let package = command.plan.definition.owner.sha256().to_owned();
    let original = lock(&run.store)
        .unwrap()
        .context_snapshot(&session)
        .unwrap();
    lock(&run.store)
        .unwrap()
        .finish_run(
            &session,
            &run.id,
            "interrupted",
            &json!({"state":"interrupted"}),
        )
        .unwrap();
    lock(&host.active).unwrap().remove(&run.id);
    drop(run);
    drop(host);

    let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
    let cold = KernelHost::new(kernel);
    let PendingRun { run, control } =
        match cold.begin_resume(&json!({"sessionId":session,"noIndex":true})) {
            Ok(pending) => pending,
            Err(error) => {
                panic!("a saved native command must resume from its fixed original source: {error}")
            }
        };
    assert_eq!(run.prompt, raw);
    let restored = run.plugin_command.as_ref().unwrap();
    assert_eq!(restored.plan.definition.owner.id, plugin);
    assert_eq!(restored.plan.definition.owner.sha256(), package);
    assert_eq!(
        lock(&run.store)
            .unwrap()
            .context_snapshot(&session)
            .unwrap()
            .records,
        original.records
    );
    let messages = run.desktop_messages().await.unwrap().into_owned();
    assert!(
        messages.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("BOUND_BODY_中文😀\nposition=目标 文件😀\nnamed=目标 文件😀")
    );
    let mut tools = super::tool_catalog_for("reverie");
    cold.restrict_plugin_catalog(&run, &control.cancel, &mut tools)
        .unwrap();
    assert!(tools.is_empty());
    crate::plugins::PluginStore::new(app.path())
        .unwrap()
        .control(
            "setPluginEnabled",
            serde_json::from_value(json!({"pluginId":plugin,
                "enabled":false,"projectRoot":project.path()}))
            .unwrap(),
        )
        .unwrap();
    assert!(run.plugin_messages().is_err());
    assert!(
        cold.restrict_plugin_catalog(&run, &control.cancel, &mut tools)
            .is_err()
    );
    assert_eq!(
        lock(&run.store)
            .unwrap()
            .context_snapshot(&session)
            .unwrap()
            .records,
        original.records
    );
}

#[tokio::test]
async fn plugin_command_cold_resume_does_not_replace_original_with_current_version() {
    let (project, app, host) = fixture();
    let slash = installed_projection_command(project.path(), app.path()).await;
    let raw = format!("{slash} \"目标 文件😀\"\r\n");
    let PendingRun { run, .. } = host
        .begin_prompt(&json!({"prompt":raw,"noIndex":true}))
        .unwrap();
    let session = run.session.clone();
    let command = run.plugin_command.as_ref().unwrap();
    let id = command.plan.definition.owner.id.clone();
    let first = command.plan.definition.owner.sha256().to_owned();
    let original = lock(&run.store)
        .unwrap()
        .context_snapshot(&session)
        .unwrap()
        .records;
    lock(&run.store)
        .unwrap()
        .finish_run(&session, &run.id, "interrupted", &json!({}))
        .unwrap();
    lock(&host.active).unwrap().remove(&run.id);
    drop(run);
    drop(host);

    let source = project.path().join("source-bound-command");
    let file = source.join("commands/verify.md");
    let before = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        before.replace("BOUND_BODY_中文😀", "CURRENT_DIFFERENT_BODY"),
    )
    .unwrap();
    let plugins = crate::plugins::PluginStore::new(app.path()).unwrap();
    let prepared = plugins
        .prepare(
            app.path(),
            serde_json::from_value(json!({"plugin_id":id,
        "source":{"kind":"directory","location":source}}))
            .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_ne!(prepared["candidate"]["sha256"], first);
    plugins.activate(serde_json::from_value(json!({"plugin_id":id,
        "candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
    assert_eq!(
        plugins.leases(project.path(), &|| false).unwrap()[0].sha256(),
        prepared["candidate"]["sha256"].as_str().unwrap()
    );

    let cold =
        KernelHost::new(Kernel::with_app_root(project.path().into(), app.path().into()).unwrap());
    let PendingRun { run, .. } = cold
        .begin_resume(&json!({"sessionId":session,"noIndex":true}))
        .unwrap();
    assert_eq!(
        run.plugin_command
            .as_ref()
            .unwrap()
            .plan
            .definition
            .owner
            .sha256(),
        first
    );
    let view = run.plugin_messages().unwrap();
    let projected = view.last().unwrap()["content"].as_str().unwrap();
    assert!(projected.contains("BOUND_BODY_中文😀"));
    assert!(!projected.contains("CURRENT_DIFFERENT_BODY"));
    assert_eq!(
        lock(&run.store)
            .unwrap()
            .context_snapshot(&session)
            .unwrap()
            .records,
        original
    );
}

fn legacy_command_without_binding(
    host: &KernelHost,
    raw: &str,
) -> (String, crate::session::context::ContextSnapshot) {
    let mut kernel = lock(&host.kernel).unwrap();
    let configuration = models::capture(&kernel.scoped_effective().unwrap());
    let root = kernel.project_root.clone();
    let store = kernel.session_store().unwrap();
    let page = store
        .create(
            Some("Actual pre-binding native request shape"),
            Map::from_iter([("runtime_config".into(), configuration.clone())]),
        )
        .unwrap();
    store
        .begin_run(
            &page.id,
            "legacy-without-command-proof",
            &configuration,
            page.revision,
            &json!({"prompt":raw,"executionRoot":root}),
            &json!({"role":"user","content":raw}),
        )
        .unwrap();
    store
        .finish_run(
            &page.id,
            "legacy-without-command-proof",
            "cancelled",
            &json!({"state":"cancelled"}),
        )
        .unwrap();
    let snapshot = store.context_snapshot(&page.id).unwrap();
    assert!(
        store
            .retained_plugin_command(&snapshot.source, 0)
            .unwrap()
            .is_none()
    );
    (page.id, snapshot)
}

#[tokio::test]
async fn plugin_command_legacy_missing_proof_is_refused_after_revocation() {
    for action in [
        "active",
        "setPluginEnabled",
        "setPluginTrust",
        "removePlugin",
    ] {
        let (project, app, host) = fixture();
        let slash = installed_projection_command(project.path(), app.path()).await;
        let raw = format!("{slash} \"旧任务😀\"  \r\n");
        let plugins = crate::plugins::PluginStore::new(app.path()).unwrap();
        let plugin = plugins.leases(project.path(), &|| false).unwrap()[0]
            .id
            .clone();
        let (session, original) = legacy_command_without_binding(&host, &raw);
        if action != "active" {
            plugins
                .control(
                    action,
                    serde_json::from_value(json!({"pluginId":plugin,"enabled":false,
                        "trusted":false,"confirmed":true,"projectRoot":project.path()}))
                    .unwrap(),
                )
                .unwrap();
            assert!(
                plugins
                    .leases(project.path(), &|| false)
                    .unwrap()
                    .is_empty()
            );
        }
        drop(host);
        let cold = KernelHost::new(
            Kernel::with_app_root(project.path().into(), app.path().into()).unwrap(),
        );
        let result = cold.begin_resume(&json!({"sessionId":session,"noIndex":true}));
        let error = match result {
            Err(error) => error.to_string(),
            Ok(_) => panic!(
                "Legacy qualified plugin command without native proof must not become an unrestricted ordinary run: {action}"
            ),
        };
        assert!(error.contains("fixed-source binding"), "{action}: {error}");
        assert!(lock(&cold.active).unwrap().is_empty());
        let mut kernel = lock(&cold.kernel).unwrap();
        let store = kernel.session_store().unwrap();
        assert_eq!(
            store.context_snapshot(&session).unwrap().records,
            original.records
        );
        assert_eq!(store.page(&session, None, 1).unwrap().total, 1);
    }
}

#[test]
fn plugin_command_legacy_ordinary_slash_text_keeps_its_normal_resume_contract() {
    for raw in [
        "/help  \r\n😀",
        "/tmp/example.txt read it",
        "/plain@note:description",
    ] {
        let (_project, _app, host) = fixture();
        let (session, original) = legacy_command_without_binding(&host, raw);
        let PendingRun { run, control } = host
            .begin_resume(&json!({"sessionId":session,"noIndex":true}))
            .unwrap();
        assert!(run.plugin_command.is_none());
        assert_eq!(run.prompt, raw);
        let mut tools = super::tool_catalog_for("reverie");
        let before = tools.clone();
        host.restrict_plugin_catalog(&run, &control.cancel, &mut tools)
            .unwrap();
        assert!(!tools.is_empty());
        assert_eq!(tools, before);
        assert_eq!(
            lock(&run.store)
                .unwrap()
                .context_snapshot(&session)
                .unwrap()
                .records,
            original.records
        );
    }
}

#[tokio::test]
async fn subagent_dashboard_reads_configuration_without_inventing_a_parent_or_storage() {
    let (_project, _app, host) = fixture();
    let (config_path, data) = {
        let kernel = lock(&host.kernel).unwrap();
        (kernel.config.path.clone(), kernel.project_data_dir.clone())
    };
    let mut configuration: Value =
        serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    configuration["subagents"] = json!({"enabled":true,"agents":[{
        "id":"reader","name":"Exact configured reader","mode":"reverie",
        "model_ref":{"source":"standard","model":"fixture-model","profile_id":"fixture-profile"}
    }]});
    crate::config::atomic_json(&config_path, &configuration).unwrap();
    assert!(!data.join("subagents").exists());
    let invoke = |action: &str, payload: Value| Request {
        id: json!(action),
        action: action.into(),
        payload,
    };
    let reply = host
        .dispatch(invoke("getSubagents", json!({})), Arc::new(|_| {}))
        .await;
    assert_eq!(
        reply.kind, "subagents",
        "The public consumer must reach the native store: {reply:?}"
    );
    let state = &reply.fields["subagents"];
    assert_eq!(state["available"], true);
    assert_eq!(state["agents"][0]["id"], "reader");
    assert_eq!(state["agents"][0]["name"], "Exact configured reader");
    assert_eq!(state["runs"], json!([]));
    assert!(
        !data.join("subagents").exists(),
        "A dashboard read cannot invent a parent task or create its log root"
    );
    assert!(lock(&host.active).unwrap().is_empty());
    for run in ["", "unknown", "../foreign"] {
        let reply = host
            .dispatch(
                invoke("getSubagentRunLog", json!({"runId":run})),
                Arc::new(|_| {}),
            )
            .await;
        assert_eq!(reply.kind, "error");
    }
    assert!(!data.join("subagents").exists());
    configuration["mode"] = json!("writer");
    crate::config::atomic_json(&config_path, &configuration).unwrap();
    let reply = host
        .dispatch(invoke("getSubagents", json!({})), Arc::new(|_| {}))
        .await;
    assert_eq!(reply.kind, "subagents");
    assert_eq!(reply.fields["subagents"]["available"], false);
    assert_eq!(reply.fields["subagents"]["agents"][0]["id"], "reader");
}

#[tokio::test]
async fn subagent_dashboard_reads_actual_owner_bound_cold_log_and_never_replays_it() {
    let (_project, _app, host) = fixture();
    let pending = host
        .begin_prompt(&json!({"prompt":"Original parent 😀  \r\n","noIndex":true}))
        .unwrap();
    let owner = crate::subagents::SubagentOwner::new(
        &pending.run.root,
        &pending.run.data,
        None,
        &pending.run.session,
        &pending.run.id,
    )
    .unwrap();
    let store = crate::subagents::SubagentStore::new(owner.clone()).unwrap();
    let path = store.save(&owner, &json!({
        "run":{"run_id":"reader-real-cold","subagent_id":"reader","task_id":"child-owned-task",
            "status":"running","started_at":"2026-12-07T00:00:00Z","ended_at":"","summary":"","error":"","log_path":""},
        "subagent":{"id":"reader"},"model":{"model":"fixture-model","api_key":"fixture-secret"},
        "assignment":"Original bounded assignment  \r\n","events":[{"token":"fixture-token"}]
    })).unwrap();
    let before = std::fs::read(&path).unwrap();
    let invoke = |action: &str, payload: Value| Request {
        id: json!(action),
        action: action.into(),
        payload,
    };
    let reply = host
        .dispatch(invoke("getSubagents", json!({})), Arc::new(|_| {}))
        .await;
    assert_eq!(reply.kind, "subagents", "{reply:?}");
    assert_eq!(
        reply.fields["subagents"]["runs"][0]["run_id"],
        "reader-real-cold"
    );
    assert_eq!(
        reply.fields["subagents"]["runs"][0]["status"],
        "interrupted"
    );
    let reply = host
        .dispatch(
            invoke("getSubagentRunLog", json!({"runId":"reader-real-cold"})),
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "subagent.log", "{reply:?}");
    assert_eq!(reply.fields["run_id"], "reader-real-cold");
    assert_eq!(reply.fields["log"]["run"]["status"], "interrupted");
    assert_eq!(
        reply.fields["log"]["assignment"],
        "Original bounded assignment  \r\n"
    );
    assert!(
        !serde_json::to_string(&reply)
            .unwrap()
            .contains("fixture-secret")
    );
    assert!(
        !serde_json::to_string(&reply)
            .unwrap()
            .contains("fixture-token")
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "Cold inspection must not rewrite/replay the saved task"
    );
    assert_eq!(
        lock(&host.active).unwrap().len(),
        1,
        "Only the real parent fixture was prepared"
    );
    host.cancel_all();
}

#[test]
fn subagent_parent_catalog_uses_the_existing_native_tool_contract() {
    let definition = crate::subagents::tool_definition();
    for mode in ["reverie", "computer-controller", "aio"] {
        let catalogue = super::tool_catalog_for(mode);
        let actual = catalogue
            .iter()
            .filter(|tool| tool["function"]["name"] == "subagent")
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![&definition],
            "Main mode {mode} must consume the native Subagent contract exactly once"
        );
    }
    for mode in ["writer", "reverie-atlas", "reverie-gamer"] {
        assert!(
            super::tool_catalog_for(mode)
                .iter()
                .all(|tool| tool["function"]["name"] != "subagent"),
            "The native Subagent availability contract excludes {mode}"
        );
    }
}

#[tokio::test]
async fn native_subagent_live_query_uses_real_manager_and_parent_cancel() {
    let (_project, _app, host) = fixture();
    let config_path = lock(&host.kernel).unwrap().config.path.clone();
    let mut config: Value = serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    config["subagents"] = json!({"agents":[{"id":"worker","model_ref":{"source":"standard","model":"fixture-model","profile_id":"fixture-profile"}}]});
    crate::config::atomic_json(&config_path, &config).unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Parent canary  \r\n","noIndex":true}))
        .unwrap();
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    let started=host.subagent_tool(&run,&control,&json!({"action":"start","subagent_id":"worker","task":"Exact assignment  \r\n😀","worker_role":"validator"})).await.unwrap();
    let id = started.data["run_id"].as_str().unwrap();
    let (_, state) = host
        .subagent_query("getSubagents", &json!({"sessionId":run.session}))
        .unwrap();
    assert_eq!(state["subagents"]["runs"][0]["run_id"], id);
    assert_eq!(
        state["subagents"]["runs"][0]["status"], "queued",
        "A live manager must override the cold interrupted projection"
    );
    let (_, log) = host
        .subagent_query("getSubagentRunLog", &json!({"runId":id}))
        .unwrap();
    assert_eq!(log["log"]["assignment"], "Exact assignment  \r\n😀");
    assert_eq!(log["log"]["owner"]["parent_session"], run.session);
    assert_eq!(log["log"]["owner"]["parent_run"], run.id);
    host.cancel_all();
    let manager = run.subagents.get().unwrap();
    let finished = manager
        .wait(id, Some(std::time::Duration::from_secs(5)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(finished.status, "cancelled");
    assert_eq!(host.execution_slots.available(), 4);
    assert_eq!(
        lock(&host.active).unwrap().len(),
        1,
        "A child cancelled before preparation cannot invent a native task"
    );
}

#[tokio::test]
async fn native_subagent_common_executor_enforces_read_scope_and_read_only() {
    let (project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Parent","noIndex":true}))
        .unwrap();
    let root = run.execution_root.clone();
    std::fs::write(project.path().join("allowed.txt"), "  原始\r\n😀  \r\n").unwrap();
    std::fs::write(project.path().join("outside.txt"), "private sibling").unwrap();
    run.child = Some(crate::subagents::ChildPolicy {
        execution_root: root.clone(),
        read_only: true,
        read_scope: vec![root.join("allowed.txt")],
        write_scope: vec![],
        desktop_allowed: false,
        delegation_allowed: false,
    });
    let mut pending = VecDeque::new();
    let call = |id: &str, name: &str, args: Value| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: args.to_string(),
    };
    let read = json!({"operation":"read","path":"allowed.txt"});
    let result = host
        .start_tool(
            &run,
            &control,
            &call("read", "file_ops", read.clone()),
            &read,
            None,
            &mut pending,
            &|_| {},
        )
        .await
        .unwrap();
    assert_eq!(result.output, "  原始\r\n😀  \r\n");
    for (name, args) in [
        ("create_file", json!({"path":"blocked.txt","content":"no"})),
        ("file_ops", json!({"operation":"read","path":"outside.txt"})),
        ("file_ops", json!({"operation":"list","path":"."})),
        (
            "subagent",
            json!({"action":"start","subagent_id":"worker","task":"nested"}),
        ),
        ("command_exec", json!({"command":"whoami"})),
        ("browser", json!({"action":"list"})),
        ("userInput", json!({"question":"escalate"})),
    ] {
        assert!(
            host.start_tool(
                &run,
                &control,
                &call("blocked", name, args.clone()),
                &args,
                None,
                &mut pending,
                &|_| {}
            )
            .await
            .is_err(),
            "{name}"
        );
    }
    assert!(!project.path().join("blocked.txt").exists());
    assert!(pending.is_empty());
    assert!(lock(&control.approvals).unwrap().is_empty());
    assert_eq!(
        std::fs::read(project.path().join("outside.txt")).unwrap(),
        b"private sibling"
    );
}

#[test]
fn native_subagent_role_cannot_be_forged_by_a_top_level_request() {
    let (_project, _app, host) = fixture();
    let pending=host.begin_prompt(&json!({"prompt":"Ordinary request","noIndex":true,
        "native_subagent":{"policy":{"read_only":false}},"subagent_id":"worker","is_subagent":true})).unwrap();
    assert!(pending.run.child.is_none());
    let request = lock(&pending.run.store)
        .unwrap()
        .context_snapshot(&pending.run.session)
        .unwrap();
    assert_eq!(request.records.len(), 1);
    let cloned = host.clone();
    assert!(Arc::ptr_eq(&host.kernel, &cloned.kernel));
    assert!(Arc::ptr_eq(&host.active, &cloned.active));
    assert!(Arc::ptr_eq(&host.child_managers, &cloned.child_managers));
}

#[test]
fn native_subagent_preparation_uses_its_own_custom_provider_settings() {
    let (_project, _app, host) = fixture();
    let config_path = lock(&host.kernel).unwrap().config.path.clone();
    let configuration = json!({"mode":"reverie","auto_index":false,"stream_responses":false,
    "active_model_source":"custom","models":[],
    "security":{"permission_level":"full_control","permission_mode":"default"},
    "custom_providers":{"active_provider_id":"parent-a","providers":[
        {"id":"parent-a","name":"Parent A","base_url":"http://127.0.0.1:1/v1",
            "api_key":"synthetic-parent-key","format":"openai-chat","selected_model_id":"parent-model",
            "max_tokens":111,"timeout":31,"models":[{"id":"parent-model","tool_calling":true}]},
        {"id":"child-b","name":"Child B","base_url":"http://127.0.0.1:1/v1",
            "api_key":"synthetic-child-key","format":"openai-chat","selected_model_id":"child-model",
            "max_tokens":222,"timeout":47,"models":[{"id":"child-model","tool_calling":true}]}
    ]}});
    crate::config::atomic_json(&config_path, &configuration).unwrap();
    let original_bytes = std::fs::read(&config_path).unwrap();
    let parent = host
        .begin_prompt(&json!({"prompt":"Parent setting boundary","noIndex":true}))
        .unwrap();
    assert_eq!(parent.run.model["max_tokens"], 111);
    assert_eq!(parent.run.model["request_timeout"], 31);
    let reference =
        json!({"source":"custom","provider_id":"child-b","model":"child-model","profile_id":""});
    let snapshot = super::child_runtime::child_snapshot(&parent.run.config, &reference).unwrap();
    let owner = crate::subagents::SubagentOwner::new(
        &parent.run.root,
        &parent.run.data,
        None,
        &parent.run.session,
        &parent.run.id,
    )
    .unwrap();
    let assignment: crate::subagents::Assignment = serde_json::from_value(
        json!({"subagent_id":"worker","task":"Zero HTTP settings proof","worker_role":"validator"}),
    )
    .unwrap();
    let request = crate::subagents::ChildRequest {
        owner: owner.clone(),
        spec: crate::subagents::SubagentSpec::from_value(
            &json!({"id":"worker","mode":"reverie","model_ref":reference}),
            "worker",
        )
        .unwrap(),
        run_id: "worker-provider-settings".into(),
        task_id: "native-worker-provider-settings".into(),
        configuration: parent.run.config.clone(),
        assignment,
        prompt: "Zero HTTP actual child preparation".into(),
        selected_context: json!({}),
        definition_source: json!({"kind":"configuration"}),
        policy: crate::subagents::ChildPolicy {
            execution_root: parent.run.execution_root.clone(),
            read_only: true,
            read_scope: vec![parent.run.execution_root.clone()],
            write_scope: vec![],
            desktop_allowed: false,
            delegation_allowed: false,
        },
    };
    let child=host.prepare_kind(&json!({"projectRoot":parent.run.root,"configuration":snapshot,"prompt":request.prompt,"noIndex":true}),request.task_id.clone(),None,false,Some(&request)).unwrap();
    assert_eq!(child.model["custom_provider_id"], "child-b");
    assert_eq!(
        child.model["max_tokens"], 222,
        "Worker provider must not receive the parent's output limit"
    );
    assert_eq!(
        child.model["request_timeout"], 47,
        "Worker provider must not receive the parent's request timeout"
    );
    assert_eq!(child.config["security"]["permission_level"], "read_only");
    let page = lock(&child.store)
        .unwrap()
        .page(&child.session, None, 1)
        .unwrap();
    assert_eq!(
        page.metadata["runtime_config"]["provider_settings"]["max_tokens"],
        222
    );
    assert_eq!(
        page.metadata["runtime_config"]["provider_settings"]["timeout"],
        47
    );
    assert_eq!(parent.run.model["max_tokens"], 111);
    assert_eq!(std::fs::read(&config_path).unwrap(), original_bytes);
    assert_eq!(
        lock(&host.active).unwrap().len(),
        1,
        "Prepare-only proof performs no child model run"
    );
}

#[tokio::test]
async fn native_plugin_command_cannot_delegate_past_its_captured_tool_ceiling() {
    let (project, app, host) = fixture();
    let source = project.path().join("command-delegation-source");
    std::fs::create_dir_all(source.join("commands")).unwrap();
    std::fs::write(
        source.join("plugin.json"),
        r#"{"name":"host-command-delegation","version":"1.0.0","license":"MIT"}"#,
    )
    .unwrap();
    std::fs::write(source.join("LICENSE"), "MIT first-party isolated test\n").unwrap();
    std::fs::write(source.join("commands/deny.md"), "---\nname: deny\nallowed-tools: [subagent]\nmodel: inherit\n---\nKEEP_APPROVED_BODY_中文😀 $ARGUMENTS\n").unwrap();
    let plugins = crate::plugins::PluginStore::new(app.path()).unwrap();
    let prepared = plugins
        .prepare(
            app.path(),
            serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    plugins.activate(serde_json::from_value(json!({"plugin_id":prepared["plugin_id"],"candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginTrust", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"trusted":true,"candidate_sha256":prepared["candidate"]["sha256"],"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginEnabled", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"enabled":true,"projectRoot":project.path()})).unwrap()).unwrap();
    let owners = plugins.leases(project.path(), &|| false).unwrap();
    let definitions = crate::plugins::components::command_definitions(&owners, "reverie").unwrap();
    let prompt = format!("/{}  exact 原文\r\n😀 ", definitions[0].qualified_name);

    let config_path = lock(&host.kernel).unwrap().config.path.clone();
    let mut configuration: Value =
        serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    configuration["subagents"] = json!({"agents":[{"id":"worker","model_ref":{"source":"standard","model":"fixture-model","profile_id":"fixture-profile"}}]});
    crate::config::atomic_json(&config_path, &configuration).unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":prompt,"noIndex":true}))
        .unwrap();
    assert!(run.plugin_command.is_some());
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    let args = json!({"action":"start","subagent_id":"worker","task":"Cannot evade captured command ceiling", "write_scope":["delegation-must-not-write.txt"],"worker_role":"validator"});
    let call = ToolCall {
        id: "command-delegation-call".into(),
        name: "subagent".into(),
        arguments: args.to_string(),
    };
    assert!(
        host.tool_policy(&run, &call, &args).is_ok(),
        "The fixture genuinely permits only the parent subagent call, not create_file"
    );
    let mut pending = VecDeque::new();
    let result = host
        .start_tool(&run, &control, &call, &args, None, &mut pending, &|_| {})
        .await;
    host.cancel_all();
    assert!(
        result.is_err(),
        "A plugin command cannot delegate past its captured lease/tool ceiling before inheritance is connected"
    );
    assert!(
        run.subagents.get().is_none(),
        "Refusal must happen before a child manager or task is created"
    );
    assert!(!run.data.join("subagents").exists());
    assert!(
        !project
            .path()
            .join("delegation-must-not-write.txt")
            .exists()
    );
    assert!(pending.is_empty());
    assert!(lock(&control.approvals).unwrap().is_empty());
}

#[path = "child_navigation_tests.rs"]
mod child_navigation;

#[test]
fn browser_post_download_requires_fresh_approval_even_in_full_access() {
    let (_project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Download the reviewed local export","noIndex":true}))
        .unwrap();
    run.config["security"]["permission_mode"] = json!("full_access");

    let args = json!({
        "action":"download_post",
        "target":{"tab_id":"tab","observation_id":"observation","revision":1},
        "element_id":"submit",
        "origin":"https://fixture.invalid",
        "url":"https://fixture.invalid/export",
        "path":"export.bin"
    });
    let call = ToolCall {
        id: "post-fixture".into(),
        name: "browser".into(),
        arguments: args.to_string(),
    };
    let mut approval = host
        .approval(&run, &control, &call, &args, None)
        .unwrap()
        .expect("POST must require a human decision even in full access");
    let captured = std::cell::RefCell::new(Value::Null);
    approval
        .present(&control, &|event| {
            captured.replace(event);
        })
        .unwrap();
    let event = captured.into_inner();
    assert_eq!(event["scopes"], json!(["once"]));
    assert!(
        event["message"]
            .as_str()
            .unwrap()
            .contains("https://fixture.invalid/export")
    );
    assert!(event["message"].as_str().unwrap().contains("export.bin"));

    for wrong_url in [
        "https://foreign.invalid/export",
        "https://fixture.invalid/export#fragment",
    ] {
        let mut bad = args.clone();
        bad["url"] = json!(wrong_url);
        assert!(host.approval(&run, &control, &call, &bad, None).is_err());
    }
    run.config["security"]["permission_level"] = json!("read_only");
    assert!(host.approval(&run, &control, &call, &args, None).is_err());
}

#[tokio::test]
async fn project_deletion_preview_is_read_only_and_bound_to_the_requested_owner() {
    let (project, app, host) = fixture();
    let other = tempfile::tempdir().unwrap();
    let source = project.path().join("source.txt");
    std::fs::write(&source, b"keep original source").unwrap();
    let (active_root, owned) = {
        let kernel = lock(&host.kernel).unwrap();
        (kernel.project_root.clone(), kernel.project_data_dir.clone())
    };
    let projects = app.path().join(".reverie/projects");
    let marker = std::fs::read(owned.join("project_metadata.json")).unwrap();
    let entries = || std::fs::read_dir(&projects).unwrap().count();
    let before = entries();
    let request = |root: &std::path::Path, id| Request {
        id: json!(id),
        action: "previewProjectDataDeletion".into(),
        payload: json!({"projectRoot":root}),
    };
    let sink: EventSink = Arc::new(|_| {});
    let reply = host.dispatch(request(other.path(), 1), sink.clone()).await;
    assert_eq!(reply.kind, "project.deletion-preview", "{:?}", reply.fields);
    assert_eq!(reply.fields["storage_status"], "no_owned_allocation");
    assert_eq!(reply.fields["can_delete"], false);
    assert_eq!(entries(), before);
    assert_eq!(host.project_root().unwrap(), active_root);

    let reply = host.dispatch(request(&active_root, 2), sink.clone()).await;
    assert_eq!(reply.kind, "project.deletion-preview", "{:?}", reply.fields);
    assert_eq!(reply.fields["storage_status"], "owned_marker");
    assert_eq!(reply.fields["can_delete"], false);
    assert!(reply.fields.get("storage_path").is_none());
    let invalid = host
        .dispatch(request(std::path::Path::new("."), 3), sink.clone())
        .await;
    assert_eq!(invalid.kind, "error");
    assert_eq!(std::fs::read(&source).unwrap(), b"keep original source");
    assert_eq!(
        std::fs::read(owned.join("project_metadata.json")).unwrap(),
        marker
    );
    assert_eq!(entries(), before);

    let other_root = crate::config::canonical_project(other.path()).unwrap();
    let other_name = crate::config::project_name(&other_root);
    let impostor = projects.join(&other_name);
    std::fs::create_dir(&impostor).unwrap();
    let foreign_marker = json!({"schema":"reverie.project_storage.v4",
        "project_path":active_root, "project_data_name":other_name});
    crate::config::atomic_json(&impostor.join("project_metadata.json"), &foreign_marker).unwrap();
    let mismatched = host.dispatch(request(&other_root, 4), sink.clone()).await;
    assert_eq!(mismatched.fields["storage_status"], "no_owned_allocation");
    assert_eq!(mismatched.fields["can_delete"], false);

    let state = host
        .begin_prompt(&json!({"prompt":"Synthetic active run","noIndex":true}))
        .unwrap();
    lock(&host.active)
        .unwrap()
        .insert(state.run.id.clone(), state.control.clone());
    let current = host.dispatch(request(&active_root, 5), sink.clone()).await;
    let other = host.dispatch(request(&other_root, 6), sink.clone()).await;
    assert_eq!(current.fields["active_runs"], 1);
    assert_eq!(other.fields["active_runs"], 0);
    state.control.request_cancel().unwrap();
    let stopping = host.dispatch(request(&active_root, 7), sink.clone()).await;
    assert_eq!(
        stopping.fields["active_runs"], 1,
        "cancellation is not teardown"
    );
    lock(&host.active).unwrap().remove(&state.run.id);
    let ended = host.dispatch(request(&active_root, 8), sink).await;
    assert_eq!(ended.fields["active_runs"], 0);
}

#[tokio::test]
async fn project_deletion_preview_reports_only_recognized_owned_record_categories() {
    let (project, app, host) = fixture();
    let owned = lock(&host.kernel).unwrap().project_data_dir.clone();
    let project_root = crate::config::canonical_project(project.path()).unwrap();
    std::fs::create_dir(owned.join("context")).unwrap();
    std::fs::create_dir(owned.join("memory")).unwrap();
    std::fs::write(
        owned.join("conversations.sqlite3"),
        b"do not open this synthetic payload",
    )
    .unwrap();
    std::fs::write(
        owned.join("private-note-fixture.txt"),
        b"never expose this content",
    )
    .unwrap();
    std::fs::create_dir_all(app.path().join(".reverie/aio")).unwrap();
    let reply = host
        .dispatch(
            Request {
                id: json!(1),
                action: "previewProjectDataDeletion".into(),
                payload: json!({"projectRoot":project_root}),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(reply.kind, "project.deletion-preview", "{:?}", reply.fields);
    assert_eq!(
        reply.fields["observed_records"],
        json!(["sessions", "context", "memory"])
    );
    assert_eq!(reply.fields["can_delete"], false);
    assert!(
        !serde_json::to_string(&reply.fields)
            .unwrap()
            .contains("private-note-fixture")
    );
    assert!(
        !serde_json::to_string(&reply.fields)
            .unwrap()
            .contains("never expose")
    );
    assert_eq!(
        std::fs::read(owned.join("private-note-fixture.txt")).unwrap(),
        b"never expose this content"
    );

    std::fs::write(owned.join("views"), b"not a directory").unwrap();
    let invalid = host
        .dispatch(
            Request {
                id: json!(2),
                action: "previewProjectDataDeletion".into(),
                payload: json!({"projectRoot":project_root}),
            },
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(invalid.fields["storage_status"], "unverified_allocation");
    assert_eq!(invalid.fields["observed_records"], json!([]));
    assert_eq!(invalid.fields["can_delete"], false);
}
