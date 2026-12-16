use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn sampling() -> Value {
    json!({"messages":[{"role":"user","content":{"type":"text","text":"review this"}}],"maxTokens":32})
}
fn elicitation() -> Value {
    json!({"message":"Choose a label","requestedSchema":{"type":"object","properties":{"label":{"type":"string","minLength":2}},"required":["label"]}})
}
fn approved() -> ClientRequestDecision {
    ClientRequestDecision::Sampling {
        result: json!({"role":"assistant","content":{"type":"text","text":"reviewed response"},"model":"configured-model"}),
        prompt_approved: true,
        response_approved: true,
    }
}
fn owner() -> ClientRequestOwner {
    ClientRequestOwner {
        project: PathBuf::from("fixture-project"),
        session_id: "session-a".into(),
        run_id: "run-a".into(),
        call_id: "call-a".into(),
    }
}
fn support(handler: ClientRequestHandler) -> ClientRequestSupport {
    ClientRequestSupport::new(
        ClientRequestCapabilities {
            sampling: true,
            elicitation: true,
        },
        handler,
    )
}
fn request(id: Value, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}
async fn reply(dispatch: Dispatch) -> Option<Value> {
    match dispatch {
        Dispatch::Immediate(value) => Some(value),
        Dispatch::Pending(_, future) => future.await,
    }
}

#[test]
fn capabilities_are_opt_in_and_offer_only_form_without_optional_sampling() {
    assert_eq!(
        ClientRequestCapabilities::default().public(),
        json!({"roots":{"listChanged":false}})
    );
    let capabilities = ClientRequestCapabilities {
        sampling: true,
        elicitation: true,
    }
    .public();
    assert_eq!(capabilities["sampling"], json!({}));
    assert_eq!(capabilities["elicitation"], json!({}));
    assert!(capabilities["sampling"].get("tools").is_none());
    assert!(capabilities["elicitation"].get("url").is_none());
}

#[test]
fn sampling_validates_preferences_content_and_version_without_enabling_tools() {
    assert!(parse_kind("sampling/createMessage", &sampling(), "2025-06-18").is_ok());
    for (field, value) in [
        ("maxTokens", json!(0)),
        (
            "messages",
            json!([{"role":"system","content":{"type":"text","text":"bad"}}]),
        ),
        ("modelPreferences", json!({"speedPriority":1.1})),
        ("tools", json!([])),
        ("toolChoice", json!({"mode":"auto"})),
        ("includeContext", json!("unknown")),
    ] {
        let mut params = sampling();
        params[field] = value;
        assert!(
            parse_kind("sampling/createMessage", &params, "2025-06-18").is_err(),
            "{field}"
        );
    }
    let mut params = sampling();
    params["messages"][0]["content"] = json!([{"type":"text","text":"array content"}]);
    assert!(parse_kind("sampling/createMessage", &params, "2025-06-18").is_err());
    assert!(parse_kind("sampling/createMessage", &params, "2025-11-25").is_ok());
    params["includeContext"] = json!("allServers");
    assert!(parse_kind("sampling/createMessage", &params, "2025-11-25").is_err());
    assert!(parse_kind("sampling/createMessage", &sampling(), "2030-01-01").is_err());
    for annotations in [
        json!({"audience":["system"]}),
        json!({"priority":2}),
        json!({"lastModified":false}),
    ] {
        let mut params = sampling();
        params["messages"][0]["content"]["annotations"] = annotations;
        assert!(parse_kind("sampling/createMessage", &params, "2025-06-18").is_err());
    }
}

#[test]
fn elicitation_schema_is_flat_offline_and_version_specific() {
    assert!(parse_kind("elicitation/create", &elicitation(), "2025-06-18").is_ok());
    for schema in [
        json!({"type":"object","properties":{"x":{"$ref":"file:///secret"}}}),
        json!({"type":"object","properties":{"x":{"$ref":"https://example.invalid/schema"}}}),
        json!({"type":"object","properties":{"x":{"type":"object","properties":{}}}}),
        json!({"type":"object","properties":{"x":{"type":"string","format":"password"}}}),
        json!({"type":"object","properties":{"x":{"type":"number","default":"wrong"}}}),
    ] {
        let mut params = elicitation();
        params["requestedSchema"] = schema;
        assert!(parse_kind("elicitation/create", &params, "2025-06-18").is_err());
    }
    let mut params = elicitation();
    params["mode"] = json!("url");
    params["url"] = json!("https://example.invalid/credentials");
    assert!(parse_kind("elicitation/create", &params, "2025-11-25").is_err());
    params = elicitation();
    params["requestedSchema"]["properties"]["label"] =
        json!({"type":"array","items":{"type":"string","enum":["a","b"]},"maxItems":2});
    assert!(parse_kind("elicitation/create", &params, "2025-06-18").is_err());
    assert!(parse_kind("elicitation/create", &params, "2025-11-25").is_ok());
}

#[test]
fn sampling_cannot_return_success_without_both_reviews() {
    let kind = parse_kind("sampling/createMessage", &sampling(), "2025-06-18").unwrap();
    for (prompt_approved, response_approved) in [(false, false), (false, true), (true, false)] {
        let decision = ClientRequestDecision::Sampling {
            result: json!({"role":"assistant","content":{"type":"text","text":"hidden"},"model":"model"}),
            prompt_approved,
            response_approved,
        };
        let response = decision_reply(&json!(9), &kind, "2025-06-18", decision);
        assert!(response.get("error").is_some());
        assert!(!response.to_string().contains("hidden"));
    }
    let response = decision_reply(&json!(9), &kind, "2025-06-18", approved());
    assert_eq!(response["id"], 9);
    assert_eq!(response["result"]["model"], "configured-model");
    let response = decision_reply(
        &json!(9),
        &kind,
        "2025-11-25",
        ClientRequestDecision::Sampling {
            result: json!({"role":"assistant","content":{"type":"text","text":"tool response"},"model":"configured-model","stopReason":"toolUse"}),
            prompt_approved: true,
            response_approved: true,
        },
    );
    assert!(response.get("error").is_some());
}

#[test]
fn elicitation_validates_accepted_answers_and_omits_declined_content() {
    let kind = parse_kind("elicitation/create", &elicitation(), "2025-06-18").unwrap();
    let rejected = decision_reply(
        &json!(1),
        &kind,
        "2025-06-18",
        ClientRequestDecision::Elicitation {
            action: ElicitationAction::Accept,
            content: Some(json!({"label":"x"})),
        },
    );
    assert!(rejected.get("error").is_some());
    let accepted = decision_reply(
        &json!(1),
        &kind,
        "2025-06-18",
        ClientRequestDecision::Elicitation {
            action: ElicitationAction::Accept,
            content: Some(json!({"label":"ok"})),
        },
    );
    assert_eq!(accepted["result"]["content"]["label"], "ok");
    for (decision, action) in [
        (ClientRequestDecision::Decline, "decline"),
        (ClientRequestDecision::Cancel, "cancel"),
    ] {
        let response = decision_reply(&json!(1), &kind, "2025-06-18", decision);
        assert_eq!(response["result"]["action"], action);
        assert!(response["result"].get("content").is_none());
    }
    let response = decision_reply(
        &json!(1),
        &kind,
        "2025-06-18",
        ClientRequestDecision::Elicitation {
            action: ElicitationAction::Decline,
            content: Some(json!({"label":"must not send"})),
        },
    );
    assert_eq!(response["result"]["action"], "decline");
    assert!(response["result"].get("content").is_none());
}

#[tokio::test]
async fn no_active_owner_never_calls_handler() {
    let calls = Arc::new(AtomicUsize::new(0));
    let called = calls.clone();
    let support = support(Arc::new(move |_| {
        called.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { approved() })
    }));
    let router = ClientRequestRouter::new();
    let response = reply(router.dispatch(&request(json!(1), "sampling/createMessage", sampling())))
        .await
        .unwrap();
    assert!(response.get("error").is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let cancel = CancellationToken::new();
    let guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(7),
            &cancel,
        )
        .unwrap();
    let response = reply(router.dispatch(&request(json!(2), "sampling/createMessage", sampling())))
        .await
        .unwrap();
    assert_eq!(response["result"]["model"], "configured-model");
    drop(guard);
    let response = reply(router.dispatch(&request(json!(3), "sampling/createMessage", sampling())))
        .await
        .unwrap();
    assert!(response.get("error").is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn callback_receives_frozen_binding_and_duplicate_does_not_run_twice() {
    let calls = Arc::new(AtomicUsize::new(0));
    let called = calls.clone();
    let support = support(Arc::new(move |request| {
        called.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.binding.session_id, "session-a");
        assert_eq!(request.binding.run_id, "run-a");
        assert_eq!(request.binding.call_id, "call-a");
        assert_eq!(request.binding.server_id, "server");
        assert_eq!(request.binding.generation, "fixed-generation");
        assert_eq!(request.binding.parent_request_id, 41);
        assert_eq!(request.binding.server_request_id, "reverse-1");
        Box::pin(async move {
            request.cancel.cancelled().await;
            approved()
        })
    }));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "fixed-generation",
            "2025-06-18",
            json!(41),
            &cancel,
        )
        .unwrap();
    let pending = router.dispatch(&request(
        json!("reverse-1"),
        "sampling/createMessage",
        sampling(),
    ));
    let task = tokio::spawn(reply(pending));
    tokio::task::yield_now().await;
    let duplicate = reply(router.dispatch(&request(
        json!("reverse-1"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert_eq!(duplicate["error"]["code"], -32600);
    assert!(task.await.unwrap().is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn server_cancel_unblocks_waiting_callback_and_parent_drop_suppresses_late_result() {
    let support = support(Arc::new(|request| {
        Box::pin(async move {
            request.cancel.cancelled().await;
            approved()
        })
    }));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(5),
            &cancel,
        )
        .unwrap();
    let pending = router.dispatch(&request(
        json!("cancel-me"),
        "sampling/createMessage",
        sampling(),
    ));
    let task = tokio::spawn(reply(pending));
    tokio::task::yield_now().await;
    assert!(router.cancel(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"cancel-me"}})));
    let response = tokio::time::timeout(std::time::Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(response["error"]["code"], -32800);
    let pending = router.dispatch(&request(
        json!("parent-dropped"),
        "sampling/createMessage",
        sampling(),
    ));
    let task = tokio::spawn(reply(pending));
    tokio::task::yield_now().await;
    drop(guard);
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn malformed_and_unadvertised_requests_never_enter_callback() {
    let support = ClientRequestSupport::new(
        ClientRequestCapabilities::default(),
        Arc::new(|_| panic!("unadvertised callback")),
    );
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(8),
            &cancel,
        )
        .unwrap();
    for id in [json!(null), json!([]), json!(1.5), json!(true)] {
        let response = reply(router.dispatch(&request(id, "sampling/createMessage", sampling())))
            .await
            .unwrap();
        assert_eq!(response["error"]["code"], -32600);
    }
    let response = reply(router.dispatch(&request(json!(1), "sampling/createMessage", sampling())))
        .await
        .unwrap();
    assert_eq!(response["error"]["code"], -32601);
}

#[tokio::test]
async fn server_request_ids_cannot_be_replayed_under_a_new_owner() {
    let support = support(Arc::new(|_| Box::pin(async { approved() })));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(1),
            &cancel,
        )
        .unwrap();
    let response = reply(router.dispatch(&request(
        json!("once"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert!(response.get("result").is_some());
    drop(guard);
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(2),
            &cancel,
        )
        .unwrap();
    let response = reply(router.dispatch(&request(
        json!("once"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert_eq!(response["error"]["code"], -32600);
}

#[tokio::test]
async fn pending_and_total_request_limits_bound_host_work() {
    let support = support(Arc::new(|_| Box::pin(async { approved() })));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(1),
            &cancel,
        )
        .unwrap();
    let mut pending = Vec::new();
    for id in 0..MAX_PENDING {
        pending.push(router.dispatch(&request(json!(id), "sampling/createMessage", sampling())));
    }
    let response = reply(router.dispatch(&request(
        json!("over-pending-limit"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert_eq!(response["error"]["code"], -32000);
    drop(pending);
    drop(guard);
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(2),
            &cancel,
        )
        .unwrap();
    for id in 0..MAX_REQUESTS {
        let response = reply(router.dispatch(&request(
            json!(format!("completed-{id}")),
            "sampling/createMessage",
            sampling(),
        )))
        .await
        .unwrap();
        assert!(response.get("result").is_some());
    }
    let response = reply(router.dispatch(&request(
        json!("over-total-limit"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert_eq!(response["error"]["code"], -32000);
}

#[tokio::test]
async fn handler_panics_become_bounded_errors() {
    for handler in [
        Arc::new(|_| -> ClientRequestFuture { panic!("private creation detail") })
            as ClientRequestHandler,
        Arc::new(|_| -> ClientRequestFuture { Box::pin(async { panic!("private future detail") }) })
            as ClientRequestHandler,
    ] {
        let support = support(handler);
        let router = ClientRequestRouter::new();
        let cancel = CancellationToken::new();
        let _guard = router
            .activate(
                &support,
                &owner(),
                "server",
                "generation",
                "2025-06-18",
                json!(1),
                &cancel,
            )
            .unwrap();
        let response = reply(router.dispatch(&request(
            json!("panic"),
            "sampling/createMessage",
            sampling(),
        )))
        .await
        .unwrap();
        assert_eq!(response["error"]["code"], -32603);
        assert!(!response.to_string().contains("private"));
    }
}

#[tokio::test]
async fn parent_response_arrival_expires_owner_before_the_receiver_is_scheduled() {
    let support = support(Arc::new(|_| {
        panic!("A completed parent cannot invoke its callback")
    }));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(17),
            &cancel,
        )
        .unwrap();
    router.complete_parent(&json!({"jsonrpc":"2.0","id":17,"result":{}}));
    let response = reply(router.dispatch(&request(
        json!("after-parent"),
        "sampling/createMessage",
        sampling(),
    )))
    .await
    .unwrap();
    assert_eq!(response["error"]["code"], -32000);
}

#[tokio::test]
async fn approved_replies_keep_an_owner_ticket_until_transport_transmission() {
    let support = support(Arc::new(|_| Box::pin(async { approved() })));
    let router = ClientRequestRouter::new();
    let cancel = CancellationToken::new();
    let _guard = router
        .activate(
            &support,
            &owner(),
            "server",
            "generation",
            "2025-06-18",
            json!(19),
            &cancel,
        )
        .unwrap();
    let Dispatch::Pending(ticket, future) = router.dispatch(&request(
        json!("queued-reply"),
        "sampling/createMessage",
        sampling(),
    )) else {
        panic!("expected callback")
    };
    assert!(future.await.unwrap().get("result").is_some());
    assert!(!ticket.is_cancelled());
    router.complete_parent(&json!({"jsonrpc":"2.0","id":19,"result":{}}));
    assert!(ticket.is_cancelled());
}

#[tokio::test]
#[ignore = "Requires loopback.mjs --test-exe; see mcp-callback-contract.md"]
async fn loopback_client_requests_all_transports() {
    use super::super::{McpRuntime, Notify, ServerConfig};
    use std::{collections::BTreeMap, fs};
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MCP_CLIENT_REQUEST_ROOT").expect("fixture output root"),
    );
    let fixture = PathBuf::from(
        std::env::var_os("REVERIE_MCP_CLIENT_REQUEST_FIXTURE").expect("Node fixture path"),
    );
    let node = std::env::var("REVERIE_MCP_CLIENT_NODE").expect("Node executable");
    let base = std::env::var("REVERIE_MCP_CLIENT_REQUEST_URL").expect("loopback server URL");
    let project = root.join("工作区");
    let other = root.join("other-project");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&other).unwrap();
    let project = crate::config::canonical_project(&project).unwrap();
    let receipts = Arc::new(Mutex::new(Vec::<Value>::new()));
    for protocol in ["2025-06-18", "2025-11-25"] {
        let version = if protocol == "2025-11-25" {
            "v11"
        } else {
            "v06"
        };
        for transport in ["stdio", "http", "sse"] {
            let run = format!("run-{transport}-{protocol}");
            let raw = match transport {
                "stdio" => {
                    json!({"type":"stdio","command":node,"args":[fixture,"--serve-stdio","--protocol",protocol],"env":{"REVERIE_MCP_CLIENT_AUDIT":root.join(format!("stdio-{version}.jsonl"))},"trust":true,"timeout":2000})
                }
                _ => {
                    json!({"type":transport,"url":format!("{base}/{transport}/{version}"),"trust":true,"timeout":2000})
                }
            };
            let server =
                ServerConfig::parse(&format!("{transport}-{version}"), "manual", &raw).unwrap();
            let expected_server = server.id();
            let expected_run = run.clone();
            let expected_project = project.clone();
            let calls = Arc::new(AtomicUsize::new(0));
            let called = calls.clone();
            let tokens = Arc::new(Mutex::new(Vec::<CancellationToken>::new()));
            let captured_tokens = tokens.clone();
            let frozen = Arc::new(Mutex::new(String::new()));
            let expected_generation = frozen.clone();
            let captured = receipts.clone();
            let support = support(Arc::new(move |request| {
                called.fetch_add(1, Ordering::SeqCst);
                assert_eq!(request.binding.project, expected_project);
                assert_eq!(request.binding.session_id, "fixture-session");
                assert_eq!(request.binding.run_id, expected_run);
                assert_eq!(request.binding.server_id, expected_server);
                assert_eq!(
                    request.binding.generation,
                    *expected_generation.lock().unwrap()
                );
                assert_eq!(request.binding.protocol_version, protocol);
                assert!(request.binding.parent_request_id.is_u64());
                assert!(request.binding.server_request_id.is_string());
                let scenario = match &request.kind {
                    ClientRequestKind::Sampling { params } => params["metadata"]["fixture_case"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    ClientRequestKind::Elicitation { message, .. } => {
                        message.rsplit(' ').next().unwrap().to_owned()
                    }
                };
                assert_eq!(request.binding.call_id, format!("call-{scenario}"));
                captured.lock().unwrap().push(json!({"transport":transport,"protocol":protocol,"scenario":scenario,"parent_id":request.binding.parent_request_id,"server_id":request.binding.server_request_id}));
                captured_tokens.lock().unwrap().push(request.cancel.clone());
                Box::pin(async move {
                    if [
                        "duplicate",
                        "server_cancel",
                        "finish_early",
                        "parent_cancel",
                        "parent_timeout",
                    ]
                    .contains(&scenario.as_str())
                    {
                        request.cancel.cancelled().await;
                    }
                    match scenario.as_str() {
                        "form" => ClientRequestDecision::Elicitation {
                            action: ElicitationAction::Accept,
                            content: Some(json!({"label":"reviewed"})),
                        },
                        "bad_answer" => ClientRequestDecision::Elicitation {
                            action: ElicitationAction::Accept,
                            content: Some(json!({"label":"x"})),
                        },
                        "decline_form" | "decline_sample" => ClientRequestDecision::Decline,
                        "cancel_form" => ClientRequestDecision::Cancel,
                        _ => ClientRequestDecision::Sampling {
                            result: json!({"role":"assistant","content":{"type":"text","text":"reviewed fixture response"},"model":"fixture-approved-model","stopReason":"endTurn"}),
                            prompt_approved: scenario != "unreviewed",
                            response_approved: scenario != "unreviewed",
                        },
                    }
                })
            }));
            let runtime = McpRuntime::new();
            let notify: Notify = Arc::new(|_| {});
            let cancel = CancellationToken::new();
            let snapshot = runtime
                .discover_with_client_requests(
                    std::slice::from_ref(&server),
                    &project,
                    &BTreeMap::new(),
                    notify.clone(),
                    &support,
                    &cancel,
                )
                .await
                .unwrap();
            assert_eq!(
                snapshot.servers[0]["status"],
                "ready",
                "{transport} {protocol}: {}",
                snapshot.public()
            );
            assert_eq!(snapshot.servers[0]["protocol_version"], protocol);
            assert_eq!(
                snapshot.public()["client_capabilities"]["sampling"],
                json!({})
            );
            assert_eq!(
                calls.load(Ordering::SeqCst),
                0,
                "Discovery cannot invoke the handler"
            );
            *frozen.lock().unwrap() = snapshot.tools[0].generation.clone();
            let lease = snapshot.prepare_tool(&snapshot.tools[0].name).unwrap();
            for scenario in [
                "sample",
                "form",
                "decline_sample",
                "decline_form",
                "cancel_form",
                "bad_answer",
                "unreviewed",
                "bad_params",
                "external_schema",
                "duplicate",
                "server_cancel",
                "no_owner",
                "finish_early",
                "sample",
            ] {
                let before = calls.load(Ordering::SeqCst);
                let owner = ClientRequestOwner {
                    project: project.clone(),
                    session_id: "fixture-session".into(),
                    run_id: run.clone(),
                    call_id: format!("call-{scenario}"),
                };
                let result = if scenario == "no_owner" {
                    lease
                        .call_approved(json!({"case":scenario}), &BTreeMap::new(), &cancel)
                        .await
                } else {
                    lease
                        .call_approved_with_client_requests(
                            json!({"case":scenario}),
                            &BTreeMap::new(),
                            &owner,
                            &cancel,
                        )
                        .await
                };
                assert!(
                    result.success,
                    "{transport} {protocol} {scenario}: {result:?}"
                );
                if ["bad_params", "external_schema", "no_owner"].contains(&scenario) {
                    assert_eq!(
                        calls.load(Ordering::SeqCst),
                        before,
                        "{scenario} must not reach the callback"
                    );
                }
                assert!(
                    tokens
                        .lock()
                        .unwrap()
                        .iter()
                        .all(CancellationToken::is_cancelled),
                    "All completed owners release their callback tokens"
                );
            }
            let wrong_owner = ClientRequestOwner {
                project: other.clone(),
                session_id: "fixture-session".into(),
                run_id: run.clone(),
                call_id: "wrong-project".into(),
            };
            let result = lease
                .call_approved_with_client_requests(
                    json!({"case":"sample"}),
                    &BTreeMap::new(),
                    &wrong_owner,
                    &cancel,
                )
                .await;
            assert_eq!(result.status, "not_started");
            for scenario in ["parent_cancel", "parent_timeout"] {
                let snapshot = runtime
                    .discover_with_client_requests(
                        std::slice::from_ref(&server),
                        &project,
                        &BTreeMap::new(),
                        notify.clone(),
                        &support,
                        &cancel,
                    )
                    .await
                    .unwrap();
                *frozen.lock().unwrap() = snapshot.tools[0].generation.clone();
                let lease = snapshot.prepare_tool(&snapshot.tools[0].name).unwrap();
                let owner = ClientRequestOwner {
                    project: project.clone(),
                    session_id: "fixture-session".into(),
                    run_id: run.clone(),
                    call_id: format!("call-{scenario}"),
                };
                let stopped = CancellationToken::new();
                if scenario == "parent_cancel" {
                    let stop = stopped.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                        stop.cancel();
                    });
                }
                let result = lease
                    .call_approved_with_client_requests(
                        json!({"case":scenario}),
                        &BTreeMap::new(),
                        &owner,
                        &stopped,
                    )
                    .await;
                assert_eq!(
                    result.status, "unknown",
                    "{transport} {protocol} {scenario}: {result:?}"
                );
                assert!(
                    tokens
                        .lock()
                        .unwrap()
                        .iter()
                        .all(CancellationToken::is_cancelled)
                );
            }
            runtime.close().await;
            let legacy = McpRuntime::new();
            let snapshot = legacy
                .discover(
                    std::slice::from_ref(&server),
                    &project,
                    &BTreeMap::new(),
                    notify,
                    &cancel,
                )
                .await
                .unwrap();
            assert!(
                snapshot.public()["client_capabilities"]
                    .get("sampling")
                    .is_none()
            );
            assert!(
                snapshot.public()["client_capabilities"]
                    .get("elicitation")
                    .is_none()
            );
            legacy.close().await;
        }
    }
    fs::write(
        root.join("native-client-requests.json"),
        serde_json::to_vec_pretty(&*receipts.lock().unwrap()).unwrap(),
    )
    .unwrap();
}
