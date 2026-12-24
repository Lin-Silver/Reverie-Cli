use super::*;

#[tokio::test]
async fn pause_rejects_unknown_assistant_without_phase_event_or_durable_mutation() {
    let (_project, _app, host) = fixture();
    let pending = host
        .begin_prompt(&json!({"prompt":"Keep running","noIndex":true}))
        .unwrap();
    let before = lock(&pending.run.store)
        .unwrap()
        .list_runs(&pending.run.session, 60)
        .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let sink: EventSink = Arc::new(move |event| lock(&captured).unwrap().push(event));
    for assistant in [json!("unknown-assistant"), json!(false), json!({})] {
        let error = host.control_prompt(
            &json!({"assistantId":assistant,"sessionId":pending.run.session,"runId":pending.run.id}),
            true,
            &sink,
        ).expect_err("Unknown assistant cannot pause an ordinary run");
        assert!(error.to_string().contains("Unknown assistant"), "{error}");
        assert!(*lock(&pending.control.pause_phase).unwrap() == PausePhase::Running);
        assert!(!pending.control.cancel.is_cancelled());
        assert!(lock(&events).unwrap().is_empty());
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .list_runs(&pending.run.session, 60)
                .unwrap(),
            before
        );
    }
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
async fn continue_rejects_unknown_assistant_without_phase_event_or_durable_mutation() {
    let (_project, _app, host) = fixture();
    let pending = host
        .begin_prompt(&json!({"prompt":"Keep paused","noIndex":true}))
        .unwrap();
    pending.control.request_pause().unwrap();
    let before = lock(&pending.run.store)
        .unwrap()
        .list_runs(&pending.run.session, 60)
        .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let sink: EventSink = Arc::new(move |event| lock(&captured).unwrap().push(event));
    for assistant in [json!("unknown-assistant"), json!(false), json!({})] {
        let error = host.control_prompt(
            &json!({"assistantId":assistant,"sessionId":pending.run.session,"runId":pending.run.id}),
            false,
            &sink,
        ).expect_err("Unknown assistant cannot continue an ordinary run");
        assert!(error.to_string().contains("Unknown assistant"), "{error}");
        assert!(*lock(&pending.control.pause_phase).unwrap() == PausePhase::Waiting);
        assert!(!pending.control.cancel.is_cancelled());
        assert!(lock(&events).unwrap().is_empty());
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .list_runs(&pending.run.session, 60)
                .unwrap(),
            before
        );
    }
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
async fn approval_decisions_bind_explicit_assistant_and_preserve_id_only_resolution() {
    for assistant in [true, false] {
        for legacy in [false, true] {
            let (project, app, host) = fixture();
            lock(&host.kernel)
                .unwrap()
                .config
                .update(|fields| {
                    fields.get_mut("security").unwrap()["permission_mode"] = json!("strict");
                    Ok(())
                })
                .unwrap();
            if assistant {
                let snapshot =
                    models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
                crate::modes::aio::AioStore::open(app.path())
                    .unwrap()
                    .enable(&snapshot)
                    .unwrap();
            }
            let pending = host.begin_prompt(&json!({"projectRoot":project.path(),
                "assistantId":if assistant { json!("aio") } else { Value::Null },
                "sessionId":if assistant { json!(crate::modes::aio::MAINLINE) } else { Value::Null },
                "prompt":"Only the owning user approves 原文😀\r\n","noIndex":true})).unwrap();
            let args = json!({"path":"owned-decision.txt","content":"approved 原文😀\r\n"});
            let call = ToolCall {
                id: "owned-approval-call".into(),
                name: "create_file".into(),
                arguments: args.to_string(),
            };
            let mut approval = host
                .approval(&pending.run, &pending.control, &call, &args, None)
                .unwrap()
                .unwrap();
            approval.present(&pending.control, &|_| {}).unwrap();
            let no_repeat = |_: Value| panic!("Duplicate approval");
            let before = lock(&pending.run.store)
                .unwrap()
                .list_runs(&pending.run.session, 60)
                .unwrap();
            let valid = json!({"approvalId":approval.id,"projectRoot":project.path(),
                "sessionId":pending.run.session,"runId":pending.run.id,"decision":"once",
                "assistantId":if assistant { json!("aio") } else { Value::Null }});
            for wrong in [
                if assistant { Value::Null } else { json!("aio") },
                json!("unknown-assistant"),
                json!(false),
                json!({}),
            ] {
                let mut invalid = valid.clone();
                invalid["assistantId"] = wrong;
                assert!(
                    host.resolve(&invalid, false).is_err(),
                    "Foreign assistant cannot consume approval: {invalid}"
                );
                assert!(
                    approval
                        .answer(&pending.run, &pending.control, false, &no_repeat)
                        .await
                        .unwrap()
                        .is_none()
                );
                assert_eq!(lock(&pending.control.approvals).unwrap().len(), 1);
                assert!(!pending.control.cancel.is_cancelled());
                assert_eq!(
                    lock(&pending.run.store)
                        .unwrap()
                        .list_runs(&pending.run.session, 60)
                        .unwrap(),
                    before
                );
                assert!(!project.path().join("owned-decision.txt").exists());
            }
            let mut answer = valid;
            if legacy {
                answer.as_object_mut().unwrap().remove("assistantId");
            }
            assert_eq!(host.resolve(&answer, false).unwrap().0, "approval.resolved");
            assert!(
                host.resolve(&answer, false).is_err(),
                "An approval is consumed only once"
            );
            let decision = approval
                .answer(&pending.run, &pending.control, false, &no_repeat)
                .await
                .unwrap()
                .unwrap();
            approval
                .apply(&pending.run, &pending.control, &decision)
                .unwrap();
            assert!(
                host.tool(&pending.run, &pending.control, &call, &args, &|_| {})
                    .await
                    .unwrap()
                    .success
            );
            assert_eq!(
                std::fs::read_to_string(project.path().join("owned-decision.txt")).unwrap(),
                "approved 原文😀\r\n"
            );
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
}

#[tokio::test]
async fn question_decisions_bind_explicit_assistant_and_preserve_id_only_resolution() {
    for assistant in [true, false] {
        for legacy in [false, true] {
            let (project, app, host) = fixture();
            if assistant {
                let snapshot =
                    models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
                crate::modes::aio::AioStore::open(app.path())
                    .unwrap()
                    .enable(&snapshot)
                    .unwrap();
            }
            let pending = host.begin_prompt(&json!({"projectRoot":project.path(),
                "assistantId":if assistant { json!("aio") } else { Value::Null },
                "sessionId":if assistant { json!(crate::modes::aio::MAINLINE) } else { Value::Null },
                "prompt":"Ask the owning user 原文😀\r\n","noIndex":true})).unwrap();
            let args = json!({"question":"Keep the exact answer?","options":["Yes"]});
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let emit = |event| {
                let _ = sender.send(event);
            };
            let mut ask = Box::pin(host.user_question_with_options(
                &pending.run,
                &pending.control,
                &args,
                None,
                &emit,
            ));
            let question = tokio::select! {
                result = &mut ask => panic!("Question completed without an answer: {result:?}"),
                event = receiver.recv() => event.unwrap(),
            };
            let before = lock(&pending.run.store)
                .unwrap()
                .list_runs(&pending.run.session, 60)
                .unwrap();
            let valid = json!({"questionId":question["question_id"],"projectRoot":project.path(),
                "sessionId":pending.run.session,"runId":pending.run.id,"answer":"  exact 原文😀\r\n  ",
                "assistantId":if assistant { json!("aio") } else { Value::Null }});
            for wrong in [
                if assistant { Value::Null } else { json!("aio") },
                json!("unknown-assistant"),
                json!(false),
                json!({}),
            ] {
                let mut invalid = valid.clone();
                invalid["assistantId"] = wrong;
                assert!(
                    host.resolve(&invalid, true).is_err(),
                    "Foreign assistant cannot consume question: {invalid}"
                );
                assert_eq!(lock(&pending.control.questions).unwrap().len(), 1);
                assert!(!pending.control.cancel.is_cancelled());
                assert_eq!(
                    lock(&pending.run.store)
                        .unwrap()
                        .list_runs(&pending.run.session, 60)
                        .unwrap(),
                    before
                );
            }
            let mut answer = valid;
            if legacy {
                answer.as_object_mut().unwrap().remove("assistantId");
            }
            assert_eq!(host.resolve(&answer, true).unwrap().0, "user.resolved");
            assert!(
                host.resolve(&answer, true).is_err(),
                "A question is consumed only once"
            );
            let result = ask.await.unwrap();
            assert!(result.success);
            assert_eq!(result.output, "  exact 原文😀\r\n  ");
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
}

#[tokio::test]
async fn stop_requires_the_run_assistant_owner_before_cancelling() {
    for assistant in [true, false] {
        let (project, app, host) = fixture();
        let root = crate::config::canonical_project(project.path()).unwrap();
        if assistant {
            let snapshot =
                models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
            crate::modes::aio::AioStore::open(app.path())
                .unwrap()
                .enable(&snapshot)
                .unwrap();
        }
        let pending = host
            .begin_prompt(&json!({"projectRoot":root,"runId":"owned-stop",
                "assistantId":if assistant { json!("aio") } else { Value::Null },
                "sessionId":if assistant { json!(crate::modes::aio::MAINLINE) } else { Value::Null },
                "prompt":"  owner-bound Stop\r\n😀  ","noIndex":true}))
            .unwrap();
        let valid = json!({"projectRoot":root,"sessionId":pending.run.session,"runId":pending.run.id,
            "assistantId":if assistant { json!("aio") } else { Value::Null }});
        let foreign = tempfile::tempdir().unwrap();
        let before = lock(&pending.run.store)
            .unwrap()
            .list_runs(&pending.run.session, 60)
            .unwrap();
        for (field, value) in [
            ("projectRoot", json!(foreign.path())),
            ("sessionId", json!("other-session")),
            ("runId", json!("other-run")),
            (
                "assistantId",
                if assistant { Value::Null } else { json!("aio") },
            ),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            let reply = host
                .dispatch(
                    Request {
                        id: json!(field),
                        action: "stopPrompt".into(),
                        payload: invalid,
                    },
                    Arc::new(|_| {}),
                )
                .await;
            assert_eq!(
                reply.kind, "error",
                "wrong {field}, assistant={assistant}: {reply:?}"
            );
            assert!(!pending.control.cancel.is_cancelled());
            assert_eq!(
                lock(&pending.run.store)
                    .unwrap()
                    .list_runs(&pending.run.session, 60)
                    .unwrap(),
                before
            );
        }
        let reply = host
            .dispatch(
                Request {
                    id: json!("owned"),
                    action: "stopPrompt".into(),
                    payload: valid.clone(),
                },
                Arc::new(|_| {}),
            )
            .await;
        assert_eq!(reply.kind, "run.control", "{reply:?}");
        assert_eq!(reply.fields["state"], "stopping");
        assert!(pending.control.cancel.is_cancelled());
        assert!(
            host.stop(&valid).is_ok(),
            "Repeated active Stop is idempotent"
        );
        let reply = host
            .complete_prompt(json!("finish"), pending, Arc::new(|_| {}))
            .await;
        assert_eq!(reply.kind, "prompt.result", "{reply:?}");
        assert_eq!(reply.fields["result"]["state"], "cancelled");
        assert!(
            host.stop(&valid).is_err(),
            "Terminal Stop cannot revive the run"
        );
        assert!(lock(&host.active).unwrap().is_empty());
    }
}

#[test]
fn unknown_assistant_stop_rejects_before_mutating_the_run() {
    let (_project, _app, host) = fixture();
    let pending = host
        .begin_prompt(&json!({"prompt":"Do not dispatch","noIndex":true}))
        .unwrap();
    let before = lock(&pending.run.store)
        .unwrap()
        .list_runs(&pending.run.session, 60)
        .unwrap();
    for assistant in [json!("unknown-assistant"), json!(false), json!({})] {
        let error = host
            .stop(&json!({"assistantId":assistant,"runId":pending.run.id,
                "sessionId":pending.run.session}))
            .expect_err("Unknown assistant scope cannot cancel an ordinary run");
        assert!(error.to_string().contains("Unknown assistant"), "{error}");
        assert!(!pending.control.cancel.is_cancelled());
        assert_eq!(
            lock(&pending.run.store)
                .unwrap()
                .list_runs(&pending.run.session, 60)
                .unwrap(),
            before
        );
    }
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
