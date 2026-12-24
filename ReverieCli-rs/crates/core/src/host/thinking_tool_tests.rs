use super::*;

fn thinking_call(name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: format!("call-{name}"),
        name: name.into(),
        arguments: arguments.to_string(),
    }
}

#[tokio::test]
async fn disabled_thinking_tool_alias_is_rejected_before_execution() {
    let (_project, _app, host) = fixture();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Do not enable the feature","noIndex":true}))
        .unwrap();
    let result = host
        .tool(
            &run,
            &control,
            &thinking_call("think", json!({"thought":"public summary"})),
            &json!({"thought":"public summary"}),
            &|_| {},
        )
        .await;
    assert!(
        result.is_err(),
        "disabled direct invocation must be rejected"
    );
    assert!(result.unwrap_err().to_string().contains("disabled"));
}

#[tokio::test]
async fn enabled_thinking_tool_returns_a_typed_public_summary() {
    let (_project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Summarize a plan","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    let arguments = json!({
        "thought":"The fixture should persist this public summary.",
        "topic":"Persistence",
        "next_step":"Check the saved tool message."
    });
    let result = host
        .tool(
            &run,
            &control,
            &thinking_call("deep_think", arguments.clone()),
            &arguments,
            &|_| {},
        )
        .await
        .expect("enabled Thinking Tool should execute");
    assert!(result.success, "{result:?}");
    assert_eq!(result.data["tag"], "think_tool");
    assert_eq!(result.data["thought"], arguments["thought"]);
    assert_eq!(result.data["topic"], arguments["topic"]);
    assert_eq!(result.data["next_step"], arguments["next_step"]);
}

#[tokio::test]
async fn enabled_thinking_tool_alias_uses_the_same_summary_executor() {
    let (_project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Use the compatible alias","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    let arguments = json!({"thought":"The alias maps to the canonical summary tool."});
    let result = host
        .tool(
            &run,
            &control,
            &thinking_call("think_tool", arguments.clone()),
            &arguments,
            &|_| {},
        )
        .await
        .expect("enabled alias should execute through the same tool");
    assert!(result.success, "{result:?}");
    assert_eq!(result.data["tag"], "think_tool");
    assert_eq!(result.data["thought"], arguments["thought"]);
}

use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn thinking_tool_discovery_tracks_the_effective_setting_without_duplicate_aliases() {
    let (_project, _app, host) = fixture();
    let configuration = lock(&host.kernel).unwrap().config.path.clone();
    let mut settings: Value =
        serde_json::from_slice(&std::fs::read(&configuration).unwrap()).unwrap();
    for enabled in [false, true, false] {
        settings["thinking_tool"] = json!(enabled);
        crate::config::atomic_json(&configuration, &settings).unwrap();
        let reply = host
            .dispatch(
                Request {
                    id: json!("think-catalog"),
                    action: "listTools".into(),
                    payload: json!({}),
                },
                Arc::new(|_| {}),
            )
            .await;
        assert_eq!(reply.kind, "tools", "{reply:?}");
        let tools = reply.fields["tools"].as_array().unwrap();
        let summaries = tools
            .iter()
            .filter(|tool| tool["name"] == "deep_think")
            .collect::<Vec<_>>();
        assert_eq!(summaries.len(), usize::from(enabled));
        assert!(tools.iter().all(|tool| {
            !["think", "think_tool", "deep_thinking"]
                .iter()
                .any(|name| tool["name"] == *name)
        }));
        if enabled {
            assert_eq!(
                summaries[0]["aliases"],
                json!(["think", "think_tool", "deep_thinking"])
            );
            assert_eq!(summaries[0]["parameters"]["required"], json!(["thought"]));
            assert_eq!(
                summaries[0]["parameters"]["properties"]["thought"]["type"],
                "string"
            );
        }
    }
}

#[test]
fn disabled_thinking_tool_cannot_create_an_approval() {
    let (_project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Reject before approval","noIndex":true}))
        .unwrap();
    run.config["security"]["permission_mode"] = json!("strict");
    let args = json!({"thought":"Do not queue a disabled feature."});
    for name in ["deep_think", "think", "think_tool", "deep_thinking"] {
        let result = host.approval(
            &run,
            &control,
            &thinking_call(name, args.clone()),
            &args,
            None,
        );
        let error = result
            .err()
            .expect("disabled summary must fail before approval");
        assert!(error.to_string().contains("disabled"), "{error}");
    }
    assert!(lock(&control.approvals).unwrap().is_empty());
}

#[tokio::test]
async fn thinking_tool_rejects_non_string_empty_and_unknown_arguments_without_coercion() {
    let (_project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Validate summaries","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    let valid = json!({"thought":"A valid public summary."});
    assert!(
        host.tool(
            &run,
            &control,
            &thinking_call("deep_think", valid.clone()),
            &valid,
            &|_| {}
        )
        .await
        .unwrap()
        .success
    );
    for args in [
        json!({}),
        json!({"thought":"  \r\n "}),
        json!({"thought":null}),
        json!({"thought":12}),
        json!({"thought":true}),
        json!({"thought":{ "public":"not text" }}),
        json!({"thought":["not text"]}),
        json!({"thought":"Public summary","topic":[]}),
        json!({"thought":"Public summary","next_step":{}}),
        json!({"thought":"Public summary","command":"must not execute"}),
    ] {
        let result = host
            .tool(
                &run,
                &control,
                &thinking_call("deep_think", args.clone()),
                &args,
                &|_| {},
            )
            .await;
        assert!(
            result.is_err(),
            "invalid summary was accepted: {args}: {result:?}"
        );
    }
}

#[tokio::test]
async fn thinking_tool_remains_read_only_and_uses_the_existing_cancellation_boundary() {
    let (project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Public summary only","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    run.config["security"] = json!({"permission_level":"read_only","permission_mode":"normal"});
    let args = json!({"thought":"A public plan with no workspace side effect.","topic":null,"next_step":null});
    let call = thinking_call("deep_thinking", args.clone());
    assert!(
        host.approval(&run, &control, &call, &args, None)
            .unwrap()
            .is_none()
    );
    let before = std::fs::read_dir(project.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    let result = host
        .tool(&run, &control, &call, &args, &|_| {})
        .await
        .unwrap();
    assert!(result.success, "{result:?}");
    assert_eq!(result.data["thought"], args["thought"]);
    let after = std::fs::read_dir(project.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(after, before);
    control.cancel.cancel();
    let error = host
        .tool(&run, &control, &call, &args, &|_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("cancelled"));
}

#[test]
fn thinking_tool_aliases_cannot_escape_plugin_allow_or_deny_ceilings() {
    use crate::plugins::components::{ToolPolicy, ToolSelector};
    let root = tempfile::tempdir().unwrap();
    let selector = |declared: &str| ToolSelector {
        raw: declared.into(),
        declared_tool: declared.into(),
        tool: "deep_think".into(),
        argument_pattern: None,
    };
    for declared in ["deep_think", "think", "think_tool", "deep_thinking"] {
        let allowed = ToolPolicy {
            tools: Default::default(),
            allow: Some(vec![selector(declared)]),
            deny: vec![],
        };
        let denied = ToolPolicy {
            tools: Default::default(),
            allow: None,
            deny: vec![selector(declared)],
        };
        for called in ["deep_think", "think", "think_tool", "deep_thinking"] {
            assert!(
                super::super::component_policy::authorize(
                    &allowed,
                    called,
                    &json!({"thought":"Public plan"}),
                    root.path()
                )
                .is_ok(),
                "{declared} allows {called}"
            );
            assert!(
                super::super::component_policy::authorize(
                    &denied,
                    called,
                    &json!({"thought":"Public plan"}),
                    root.path()
                )
                .is_err(),
                "{declared} denies {called}"
            );
            let empty = ToolPolicy {
                tools: Default::default(),
                allow: Some(vec![]),
                deny: vec![],
            };
            assert!(
                super::super::component_policy::authorize(
                    &empty,
                    called,
                    &json!({"thought":"Public plan"}),
                    root.path()
                )
                .is_err()
            );
            let parameterized = ToolPolicy {
                tools: Default::default(),
                allow: Some(vec![ToolSelector {
                    argument_pattern: Some("*".into()),
                    ..selector(declared)
                }]),
                deny: vec![],
            };
            assert!(
                super::super::component_policy::authorize(
                    &parameterized,
                    called,
                    &json!({"thought":"Public plan"}),
                    root.path()
                )
                .is_err()
            );
        }
    }
}

#[tokio::test]
async fn thinking_tool_capability_and_child_restrictions_reject_every_alias() {
    let (project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Keep existing capability ceilings","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    let args = json!({"thought":"Public plan, not a capability grant."});
    run.model["tool_calling"] = json!(false);
    for name in ["deep_think", "think", "think_tool", "deep_thinking"] {
        let call = thinking_call(name, args.clone());
        assert!(host.approval(&run, &control, &call, &args, None).is_err());
        assert!(
            host.tool(&run, &control, &call, &args, &|_| {})
                .await
                .is_err()
        );
    }
    run.model["tool_calling"] = json!(true);
    run.child = Some(crate::subagents::ChildPolicy {
        execution_root: project.path().into(),
        read_only: true,
        read_scope: vec![project.path().into()],
        write_scope: vec![],
        desktop_allowed: false,
        delegation_allowed: false,
    });
    for name in ["deep_think", "think", "think_tool", "deep_thinking"] {
        let call = thinking_call(name, args.clone());
        assert!(host.approval(&run, &control, &call, &args, None).is_err());
        assert!(
            host.tool(&run, &control, &call, &args, &|_| {})
                .await
                .is_err()
        );
    }
    run.child = None;
    run.config["mode"] = json!("writer");
    assert!(
        host.approval(
            &run,
            &control,
            &thinking_call("deep_think", args.clone()),
            &args,
            None
        )
        .unwrap()
        .is_none()
    );
    assert!(
        host.tool(
            &run,
            &control,
            &thinking_call("deep_think", args.clone()),
            &args,
            &|_| {}
        )
        .await
        .unwrap()
        .success
    );
}

async fn check_strict_approval_publication(fail_write: bool) {
    let (project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Check approval ordering","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    run.config["security"]["permission_mode"] = json!("strict");
    let args = json!({"thought":"Synthetic public progress summary."});
    let call = thinking_call("think", args.clone());
    let approval = host
        .approval(&run, &control, &call, &args, None)
        .unwrap()
        .unwrap();
    let database = lock(&run.store).unwrap().database_path.clone();
    let observer =
        rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let persisted = || {
        observer
            .query_row(
                "SELECT state FROM task_runs WHERE id=? AND session_id=?",
                rusqlite::params![run.id, run.session],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(persisted(), "running");
    if fail_write {
        lock(&run.store)
            .unwrap()
            .db
            .execute_batch(
                "CREATE TEMP TRIGGER reject_wait BEFORE UPDATE ON task_runs
                 WHEN NEW.state='waiting_user'
                 BEGIN SELECT RAISE(ABORT,'fixture wait failure'); END;",
            )
            .unwrap();
    }
    let published = Mutex::new(Vec::new());
    let emit = |event: Value| {
        if event["type"] != "approval.request" {
            return;
        }
        published.lock().unwrap().push(persisted());
        host.resolve(
            &json!({"approvalId":event["approval_id"],"projectRoot":project.path(),
                "sessionId":run.session,"runId":run.id,"decision":"deny"}),
            false,
        )
        .unwrap();
    };
    let error = host
        .approve_tool(&run, &control, &call, &args, approval, &emit)
        .await
        .expect_err("No call should be approved")
        .to_string();
    if fail_write {
        assert!(error.contains("fixture wait failure"), "{error}");
        assert!(published.lock().unwrap().is_empty());
    } else {
        assert!(error.contains("denied"), "{error}");
        assert_eq!(*published.lock().unwrap(), ["waiting_user"]);
    }
    assert_eq!(persisted(), "running");
    assert!(lock(&control.approvals).unwrap().is_empty());
}

#[tokio::test]
async fn strict_approval_publication_follows_durable_wait() {
    check_strict_approval_publication(false).await;
}

#[tokio::test]
async fn strict_approval_publication_skips_failed_wait_write() {
    check_strict_approval_publication(true).await;
}

#[tokio::test]
async fn thinking_tool_uses_strict_approval_and_revalidates_disabled_pending_calls() {
    let (project, _app, host) = fixture();
    let PendingRun { mut run, control } = host
        .begin_prompt(&json!({"prompt":"Approve the public summary","noIndex":true}))
        .unwrap();
    run.config["thinking_tool"] = json!(true);
    run.config["security"]["permission_mode"] = json!("strict");
    let args = json!({"thought":"A public plan still follows permission mode."});
    let call = thinking_call("think", args.clone());
    let mut approval = host
        .approval(&run, &control, &call, &args, None)
        .unwrap()
        .expect("Strict mode must not exempt summaries");
    let events = Mutex::new(Vec::new());
    approval
        .present(&control, &|event| events.lock().unwrap().push(event))
        .unwrap();
    assert_eq!(events.lock().unwrap()[0]["read_only"], true);
    let denied = json!({"approvalId":approval.id,"projectRoot":project.path(),"sessionId":run.session,"runId":run.id,"decision":"deny"});
    host.resolve(&denied, false).unwrap();
    let answer = approval
        .answer(&run, &control, false, &|_| panic!("Duplicate approval"))
        .await
        .unwrap()
        .unwrap();
    assert!(approval.apply(&run, &control, &answer).is_err());
    assert!(lock(&control.approvals).unwrap().is_empty());
    let mut approval = host
        .approval(&run, &control, &call, &args, None)
        .unwrap()
        .unwrap();
    approval.present(&control, &|_| {}).unwrap();
    host.resolve(&json!({"approvalId":approval.id,"projectRoot":project.path(),"sessionId":run.session,"runId":run.id,"decision":"once"}), false).unwrap();
    let answer = approval
        .answer(&run, &control, false, &|_| panic!("Duplicate approval"))
        .await
        .unwrap()
        .unwrap();
    host.validate_pending(&run, &call, &args, &approval)
        .unwrap();
    approval.apply(&run, &control, &answer).unwrap();
    assert!(
        host.tool(&run, &control, &call, &args, &|_| {})
            .await
            .unwrap()
            .success
    );
    run.config["thinking_tool"] = json!(false);
    assert!(
        host.validate_pending(&run, &call, &args, &approval)
            .is_err()
    );
}

async fn thinking_request(socket: &mut tokio::net::TcpStream) -> Value {
    let mut bytes = Vec::new();
    loop {
        let mut part = [0; 8192];
        let count = tokio::time::timeout(std::time::Duration::from_secs(3), socket.read(&mut part))
            .await
            .unwrap()
            .unwrap();
        assert_ne!(count, 0, "request ended before its body");
        bytes.extend_from_slice(&part[..count]);
        assert!(bytes.len() <= 1024 * 1024, "fixture request bound exceeded");
        if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..split]);
            let length = head
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            if bytes.len() >= split + 4 + length {
                return serde_json::from_slice(&bytes[split + 4..split + 4 + length]).unwrap();
            }
        }
    }
}

async fn thinking_response(socket: &mut tokio::net::TcpStream, content: Value) {
    let body = content.to_string();
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    socket.shutdown().await.unwrap();
}

#[tokio::test]
async fn thinking_tool_native_transports_execute_and_return_the_same_typed_result_history() {
    for provider in ["openai-chat", "openai-responses", "anthropic", "gemini"] {
        let (_project, _app, host) = fixture();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let mut pending = host
            .begin_prompt(&json!({"prompt":"Record one public plan then answer","noIndex":true}))
            .unwrap();
        pending.run.config["thinking_tool"] = json!(true);
        pending.run.config["api_max_retries"] = json!(0);
        pending.run.model["provider"] = json!(provider);
        pending.run.model["base_url"] = json!(address);
        let session = pending.run.session.clone();
        let store = pending.run.store.clone();
        let server_stop = CancellationToken::new();
        let stopped = server_stop.clone();
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for step in 0..2 {
                let (mut socket, _) = tokio::select! { biased; _=stopped.cancelled()=>break, accepted=listener.accept()=>accepted.unwrap() };
                requests.push(thinking_request(&mut socket).await);
                let args = json!({"thought":"One visible public plan 中文😀"});
                let reply = match provider {
                    "openai-responses" => {
                        json!({"status":"completed","output":if step == 0 {json!([{"type":"function_call","call_id":"native-plan","name":"deep_think","arguments":args.to_string()}])} else {json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Final native answer."}]}])}})
                    }
                    "anthropic" => {
                        json!({"type":"message","role":"assistant","content":if step == 0 {json!([{"type":"tool_use","id":"native-plan","name":"deep_think","input":args}])} else {json!([{"type":"text","text":"Final native answer."}])},"stop_reason":if step == 0 {"tool_use"} else {"end_turn"}})
                    }
                    "gemini" => {
                        json!({"candidates":[{"content":{"role":"model","parts":if step == 0 {json!([{"functionCall":{"id":"native-plan","name":"deep_think","args":args}}])} else {json!([{"text":"Final native answer."}])}},"finishReason":"STOP"}]})
                    }
                    _ => {
                        json!({"choices":[{"message":if step == 0 {json!({"role":"assistant","content":"","tool_calls":[{"id":"native-plan","type":"function","function":{"name":"deep_think","arguments":args.to_string()}}]})} else {json!({"role":"assistant","content":"Final native answer."})},"finish_reason":if step == 0 {"tool_calls"} else {"stop"}}]})
                    }
                };
                thinking_response(&mut socket, reply).await;
            }
            requests
        });
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            host.run_prompt(pending, Arc::new(|_| {})),
        )
        .await;
        server_stop.cancel();
        let requests = tokio::time::timeout(std::time::Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        let result = result.unwrap().unwrap();
        assert_eq!(requests.len(), 2, "{provider}: {result}");
        assert_eq!(
            result["result"]["output_text"], "Final native answer.",
            "{provider}"
        );
        assert_eq!(result["result"]["thinking_text"], "");
        let definitions = match provider {
            "gemini" => &requests[0]["tools"][0]["functionDeclarations"],
            _ => &requests[0]["tools"],
        };
        let definition = definitions
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["function"]["name"] == "deep_think" || tool["name"] == "deep_think")
            .unwrap();
        let schema = match provider {
            "openai-chat" => &definition["function"]["parameters"],
            "anthropic" => &definition["input_schema"],
            "gemini" => &definition["parametersJsonSchema"],
            _ => &definition["parameters"],
        };
        assert_eq!(schema["required"], json!(["thought"]));
        let history = lock(&store).unwrap().page(&session, None, 100).unwrap();
        let tools = history
            .messages
            .iter()
            .filter(|message| message["role"] == "tool" && message["tool_call_id"] == "native-plan")
            .collect::<Vec<_>>();
        assert_eq!(tools.len(), 1);
        let result: Value = serde_json::from_str(tools[0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(result["success"], true);
        assert_eq!(result["data"]["tag"], "think_tool");
        assert_eq!(result["data"]["thought"], "One visible public plan 中文😀");
        let rows = match provider {
            "openai-responses" => &requests[1]["input"],
            "gemini" => &requests[1]["contents"],
            _ => &requests[1]["messages"],
        };
        let found = rows.as_array().unwrap().iter().any(|row| match provider {
            "openai-responses" => {
                row["type"] == "function_call_output" && row["call_id"] == "native-plan"
            }
            "anthropic" => row["content"].as_array().is_some_and(|parts| {
                parts.iter().any(|part| {
                    part["type"] == "tool_result" && part["tool_use_id"] == "native-plan"
                })
            }),
            "gemini" => row["parts"].as_array().is_some_and(|parts| {
                parts
                    .iter()
                    .any(|part| part["functionResponse"]["id"] == "native-plan")
            }),
            _ => row["role"] == "tool" && row["tool_call_id"] == "native-plan",
        });
        assert!(
            found,
            "{provider}: typed tool result was absent from the actual second request"
        );
    }
}

#[tokio::test]
async fn compatibility_tools_use_normal_executor_permissions_and_owner_bound_history() {
    for assistant in [false, true] {
        for denied in [false, true] {
            let (_project, app, host) = fixture();
            if assistant {
                let snapshot =
                    models::capture(&lock(&host.kernel).unwrap().config.effective().unwrap());
                crate::modes::aio::AioStore::open(app.path())
                    .unwrap()
                    .enable(&snapshot)
                    .unwrap();
            }
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}/v1", listener.local_addr().unwrap());
            let payload = if assistant {
                json!({"prompt":"Use the text runner","noIndex":true,"assistantId":"aio","sessionId":crate::modes::aio::MAINLINE})
            } else {
                json!({"prompt":"Use the text runner","noIndex":true})
            };
            let mut pending = host.begin_prompt(&payload).unwrap();
            pending.run.config["api_compatibility"] = json!(true);
            pending.run.config["thinking_tool"] = json!(true);
            pending.run.config["api_max_retries"] = json!(0);
            pending.run.config["security"] = json!({"permission_mode":"normal","permission_level":if denied {"read_only"} else {"full_control"}});
            pending.run.model["base_url"] = json!(address);
            let execution_root = pending.run.execution_root.clone();
            let owned_root = pending.run.root.clone();
            let owned_run = pending.run.id.clone();
            let session = pending.run.session.clone();
            let store = pending.run.store.clone();
            let server_stop = CancellationToken::new();
            let stopped = server_stop.clone();
            let server = tokio::spawn(async move {
                let mut requests = Vec::new();
                for step in 0..3 {
                    let (mut socket, _) = tokio::select! { biased; _=stopped.cancelled()=>break, accepted=listener.accept()=>accepted.unwrap() };
                    let body = thinking_request(&mut socket).await;
                    requests.push(body);
                    let reply = match step {
                        0 => {
                            json!({"tool_calls":[{"name":"deep_think","arguments":{"thought":"Public plan: check the owner and then write the approved fixture."}}]})
                        }
                        1 => {
                            json!({"tool_calls":[{"name":"create_file","arguments":{"path":"compatibility-effect.txt","content":"one actual write 中文😀"}}]})
                        }
                        _ => json!({"answer":"The real executor finished."}),
                    };
                    thinking_response(&mut socket, json!({"choices":[{"message":{"role":"assistant","content":reply.to_string()},"finish_reason":"stop"}]})).await;
                }
                requests
            });
            let events = Arc::new(Mutex::new(Vec::new()));
            let target = events.clone();
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                host.run_prompt(
                    pending,
                    Arc::new(move |event| target.lock().unwrap().push(event)),
                ),
            )
            .await;
            server_stop.cancel();
            let requests = tokio::time::timeout(std::time::Duration::from_secs(3), server)
                .await
                .unwrap()
                .unwrap();
            let result = result.unwrap().unwrap();
            assert_eq!(
                requests.len(),
                3,
                "compatibility must continue through the real tool results"
            );
            assert_eq!(result["result"]["state"], "completed", "{result}");
            assert_eq!(
                result["result"]["output_text"],
                "The real executor finished."
            );
            assert_eq!(result["result"]["thinking_text"], "");
            let path = execution_root.join("compatibility-effect.txt");
            assert_eq!(path.exists(), !denied);
            if !denied {
                assert_eq!(
                    std::fs::read_to_string(&path).unwrap(),
                    "one actual write 中文😀"
                );
            }
            let messages = lock(&store)
                .unwrap()
                .page(&session, None, 100)
                .unwrap()
                .messages;
            let summaries = messages
                .iter()
                .filter(|message| message["role"] == "tool" && message["name"] == "deep_think")
                .collect::<Vec<_>>();
            assert_eq!(summaries.len(), 1);
            let summary: Value =
                serde_json::from_str(summaries[0]["content"].as_str().unwrap()).unwrap();
            assert_eq!(summary["data"]["tag"], "think_tool");
            let file_results = messages
                .iter()
                .filter(|message| message["role"] == "tool" && message["name"] == "create_file")
                .collect::<Vec<_>>();
            assert_eq!(file_results.len(), 1);
            let file_result: Value =
                serde_json::from_str(file_results[0]["content"].as_str().unwrap()).unwrap();
            assert_eq!(file_result["success"], !denied);
            if denied {
                assert!(
                    file_result["error"]
                        .as_str()
                        .unwrap()
                        .contains("permission")
                );
            }
            let text = requests[2]["messages"][0]["content"].as_str().unwrap();
            let context: Value =
                serde_json::from_str(text.split_once("Context:\n").unwrap().1).unwrap();
            assert_eq!(
                context["conversation"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|message| message["role"] == "tool"
                        && message["tool_call_id"] == file_results[0]["tool_call_id"])
                    .count(),
                1
            );
            let tool_events = events.lock().unwrap();
            let results = tool_events
                .iter()
                .filter(|event| {
                    event["type"] == "ui.event" && event["event"]["event"] == "tool_result"
                })
                .collect::<Vec<_>>();
            assert_eq!(results.len(), 2);
            assert!(results.iter().all(|event| event["session_id"] == session
                && event["project_root"] == json!(owned_root)
                && event["run_id"] == owned_run));
        }
    }
}

#[tokio::test]
async fn thinking_only_batches_are_suppressed_then_reset_after_real_tool_work() {
    let (project, _app, host) = fixture();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut pending = host
        .begin_prompt(&json!({"prompt":"Use public plans, then do real work","noIndex":true}))
        .unwrap();
    pending.run.config["thinking_tool"] = json!(true);
    pending.run.config["api_max_retries"] = json!(0);
    pending.run.model["base_url"] = json!(address);
    let session = pending.run.session.clone();
    let store = pending.run.store.clone();
    let server_stop = CancellationToken::new();
    let stopped = server_stop.clone();
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for step in 0..8 {
            let (mut socket, _) = tokio::select! { biased; _=stopped.cancelled()=>break, accepted=listener.accept()=>accepted.unwrap() };
            let body = thinking_request(&mut socket).await;
            requests.push(body);
            let message = if step == 5 {
                json!({"role":"assistant","content":"","tool_calls":[{"id":"actual-file","type":"function","function":{"name":"create_file","arguments":json!({"path":"thinking-reset.txt","content":"actual local side effect"}).to_string()}}]})
            } else if step == 7 {
                json!({"role":"assistant","content":"A final answer, separate from the public plan."})
            } else {
                json!({"role":"assistant","content":"","tool_calls":[{"id":format!("public-plan-{step}"),"type":"function","function":{"name":if step == 4 {"think_tool"} else {"deep_think"},"arguments":json!({"thought":format!("Public plan summary {step}.")}).to_string()}}]})
            };
            thinking_response(&mut socket, json!({"choices":[{"message":message,"finish_reason":if step == 7 {"stop"} else {"tool_calls"}}]})).await;
        }
        requests
    });
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        host.run_prompt(pending, Arc::new(|_| {})),
    )
    .await;
    server_stop.cancel();
    let requests = tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    let result = result.unwrap().unwrap();
    assert_eq!(
        requests.len(),
        8,
        "the loop must reach the final answer after real work"
    );
    assert_eq!(result["result"]["state"], "completed", "{result}");
    assert_eq!(
        result["result"]["output_text"],
        "A final answer, separate from the public plan."
    );
    assert_eq!(result["result"]["thinking_text"], "");
    let available = |request: &Value| {
        request["tools"].as_array().is_some_and(|tools| {
            tools
                .iter()
                .any(|tool| tool["function"]["name"] == "deep_think")
        })
    };
    assert!(available(&requests[0]));
    let nudge = &requests[2]["messages"].as_array().unwrap().last().unwrap()["content"];
    assert!(
        nudge.as_str().is_some_and(|text| !text.trim().is_empty()),
        "the second thinking-only batch must prompt concrete work"
    );
    assert_eq!(
        requests[2]["messages"].as_array().unwrap().last().unwrap()["role"],
        "system"
    );
    assert!(
        !available(&requests[4]),
        "four thinking-only batches must remove the tool"
    );
    assert!(
        !available(&requests[5]),
        "a suppressed alias must not reset the guard"
    );
    assert!(available(&requests[6]), "real tool work resets suppression");
    assert_eq!(
        std::fs::read_to_string(project.path().join("thinking-reset.txt")).unwrap(),
        "actual local side effect"
    );
    let history = lock(&store).unwrap().page(&session, None, 100).unwrap();
    let results = history
        .messages
        .iter()
        .filter(|message| message["role"] == "tool" && message["name"] == "deep_think")
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 5);
    for message in results {
        let data: Value = serde_json::from_str(message["content"].as_str().unwrap()).unwrap();
        assert_eq!(data["data"]["tag"], "think_tool");
        assert_eq!(data["success"], true);
    }
    let suppressed = history
        .messages
        .iter()
        .find(|message| message["role"] == "tool" && message["name"] == "think_tool")
        .unwrap();
    let result: Value = serde_json::from_str(suppressed["content"].as_str().unwrap()).unwrap();
    assert_eq!(result["success"], false);
    assert!(
        result["error"]
            .as_str()
            .is_some_and(|error| error.to_lowercase().contains("suppress"))
    );
}
