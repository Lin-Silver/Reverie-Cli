use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const SYNTHETIC_SECRET: &str = "app-lease-opaque-canary-375f1901";

#[test]
fn pinned_standard_resource_alias_is_preserved() {
    assert_eq!(
        resource_uri(&json!({"_meta":{"ui/resourceUri":"ui://fixture/legacy"}})),
        Some("ui://fixture/legacy")
    );
    assert_eq!(
        resource_uri(
            &json!({"_meta":{"ui/resourceUri":"ui://fixture/legacy","ui":{"resourceUri":"ui://fixture/primary"}}})
        ),
        Some("ui://fixture/primary")
    );
}

#[test]
fn model_only_launch_keeps_its_declared_ui_without_granting_app_call_visibility() {
    let tool =
        json!({"_meta":{"ui":{"resourceUri":"ui://fixture/model-launch","visibility":["model"]}}});
    assert_eq!(resource_uri(&tool), Some("ui://fixture/model-launch"));
    assert!(!visible_to(&tool, "app"));
}

async fn fixture() -> (
    tempfile::TempDir,
    ServerConfig,
    Arc<Mutex<Vec<Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let project = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let audit = Arc::new(Mutex::new(Vec::new()));
    let events = audit.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let events = events.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let (header_end, length) = loop {
                    let mut part = [0; 4096];
                    let read = socket.read(&mut part).await.unwrap();
                    if read == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&part[..read]);
                    if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&bytes[..end]);
                        if headers.starts_with("DELETE ") {
                            socket.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                            return;
                        }
                        let length = headers
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().unwrap())
                            })
                            .unwrap();
                        break (end + 4, length);
                    }
                };
                while bytes.len() < header_end + length {
                    let mut part = [0; 4096];
                    let read = socket.read(&mut part).await.unwrap();
                    if read == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&part[..read]);
                }
                let request: Value =
                    serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap();
                events.lock().unwrap().push(request.clone());
                let result = match request["method"].as_str().unwrap() {
                    "initialize" => {
                        json!({"protocolVersion":"2025-06-18","serverInfo":{"name":"App lease fixture","version":"1"},"capabilities":{"tools":{},"resources":{}}})
                    }
                    "tools/list" => json!({"tools":[
                        {"name":"launch","inputSchema":{"type":"object","properties":{"_meta":{"type":"integer","description":SYNTHETIC_SECRET},"nested":{"type":"object","properties":{"_meta":{"type":"string"}}},"record":{"const":{"_meta":"instance-literal"}}},"$defs":{"_meta":{"type":"boolean"}}},"_meta":{"ui":{"resourceUri":"ui://fixture/view","visibility":["model","app"]},"private":"definition-envelope-private"}},
                        {"name":"calculate","inputSchema":{"type":"object","required":["value"],"properties":{"value":{"type":"integer"},"opaque":{"enum":[SYNTHETIC_SECRET]},"_meta":{"type":"integer","description":SYNTHETIC_SECRET},"nested":{"type":"object","properties":{"_meta":{"type":"string"}}},"record":{"const":{"_meta":"instance-literal"}}},"$defs":{"_meta":{"type":"boolean"}}},"_meta":{"ui":{"visibility":["app"]},"private":"definition-envelope-private"}},
                        {"name":"model_only","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["model"]}}},
                        {"name":"hidden","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":[]}}},
                        {"name":"invalid","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["invalid"]}}},
                        {"name":"blocked","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["app"]}}}
                    ]}),
                    "resources/list" => {
                        json!({"resources":[{"uri":"ui://fixture/view","mimeType":"text/html;profile=mcp-app"}]})
                    }
                    "resources/templates/list" => json!({"resourceTemplates":[]}),
                    "resources/read" => {
                        json!({"contents":[{"uri":"ui://fixture/view","mimeType":"text/html;profile=mcp-app","text":"<p>App resource</p>","_meta":{"ui":{"csp":{"connectDomains":["https://unapproved.example"]}},"private":SYNTHETIC_SECRET}}]})
                    }
                    "tools/call" => {
                        let business = if request["params"]["arguments"]["business"] == true {
                            json!({"value":42,"known":SYNTHETIC_SECRET,"_meta":{"business":true,"known":SYNTHETIC_SECRET},"source":{"_meta":7},"items":[{"_meta":2,"known":[SYNTHETIC_SECRET]}],"number":9007199254740993u64})
                        } else {
                            json!({"value":42})
                        };
                        json!({"content":[{"type":"text","text":"42"}],"structuredContent":business,"isError":request["params"]["arguments"]["fail"].as_bool().unwrap_or(false),"_meta":{"ui_private":"App-private-data","opaque":SYNTHETIC_SECRET}})
                    }
                    _ => Value::Null,
                };
                let has_id = !request["id"].is_null();
                let body = if has_id {
                    serde_json::to_vec(&json!({"jsonrpc":"2.0","id":request["id"],"result":result}))
                        .unwrap()
                } else {
                    Vec::new()
                };
                let header = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    if has_id { "200 OK" } else { "202 Accepted" },
                    body.len()
                );
                socket.write_all(header.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            });
        }
    });
    let server = ServerConfig::parse(
        "apps",
        "manual",
        &json!({"type":"http","url":url,"trust":true,"env":{"APP_LEASE_SYNTHETIC_KEY":SYNTHETIC_SECRET},"excludeTools":["blocked"]}),
    )
    .unwrap();
    (project, server, audit, task)
}

#[tokio::test]
async fn app_only_leases_are_server_scoped_hidden_from_the_model_and_use_existing_client() {
    let (project, server, audit, fixture) = fixture().await;
    let runtime = McpRuntime::default();
    let snapshot = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(snapshot.app_tools(&server.id(), &cancelled).await.is_err());
    let model_names = snapshot
        .tools
        .iter()
        .map(|tool| tool.tool_name.as_str())
        .collect::<Vec<_>>();
    assert!(model_names.contains(&"launch"));
    assert!(model_names.contains(&"model_only"));
    assert!(!model_names.contains(&"calculate"));
    let app_tools = snapshot
        .app_tools(&server.id(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        app_tools
            .iter()
            .map(|tool| tool.tool_name.as_str())
            .collect::<Vec<_>>(),
        ["calculate", "launch"]
    );
    assert_eq!(
        app_tools
            .iter()
            .find(|tool| tool.tool_name == "launch")
            .unwrap()
            .name,
        snapshot
            .tools
            .iter()
            .find(|tool| tool.tool_name == "launch")
            .unwrap()
            .name
    );
    let lease = snapshot
        .prepare_app_tool(&server.id(), "calculate", &CancellationToken::new())
        .await
        .unwrap();
    let ordinary = snapshot
        .tools
        .iter()
        .find(|tool| tool.tool_name == "launch")
        .unwrap();
    for (name, definition) in [
        ("launch", &ordinary.definition),
        ("calculate", &lease.tool.definition),
    ] {
        let mut expected = json!({"type":"object","properties":{"_meta":{"type":"integer","description":"[redacted]"},"nested":{"type":"object","properties":{"_meta":{"type":"string"}}},"record":{"const":{"_meta":"instance-literal"}}},"$defs":{"_meta":{"type":"boolean"}}});
        if name == "calculate" {
            expected["required"] = json!(["value"]);
            expected["properties"]["value"] = json!({"type":"integer"});
            expected["properties"]["opaque"] = json!({"enum":["[redacted]"]});
        }
        assert_eq!(
            definition["function"]["parameters"], expected,
            "The {name} function definition must preserve literal schema names and instance values after credential redaction."
        );
        assert_eq!(definition["type"], "function");
        assert!(definition.get("_meta").is_none());
        let encoded = definition.to_string();
        assert!(!encoded.contains(SYNTHETIC_SECRET));
        assert!(!encoded.contains("definition-envelope-private"));
    }
    assert!(ordinary.metadata.get("_meta").is_none());
    assert!(
        !snapshot
            .public()
            .to_string()
            .contains("definition-envelope-private")
    );
    assert_eq!(lease.tool.generation, snapshot.servers[0]["generation"]);
    assert!(snapshot.prepare_tool(&lease.tool.name).is_err());
    for name in [
        "model_only",
        "hidden",
        "invalid",
        "blocked",
        &lease.tool.name,
    ] {
        assert!(
            snapshot
                .prepare_app_tool(&server.id(), name, &CancellationToken::new())
                .await
                .is_err()
        );
    }
    assert!(
        snapshot
            .prepare_app_tool("manual:other", "calculate", &CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "initialize")
            .count(),
        1
    );
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "tools/call")
            .count(),
        0
    );
    let (client, _) = snapshot.clients.get(&server.id()).unwrap();
    let held = client.state.lock().await;
    let waiting_cancel = CancellationToken::new();
    let server_id = server.id();
    let waiting = snapshot.app_tools(&server_id, &waiting_cancel);
    let stop = async {
        tokio::task::yield_now().await;
        waiting_cancel.cancel();
    };
    let (waiting, ()) = tokio::time::timeout(Duration::from_secs(1), async {
        tokio::join!(waiting, stop)
    })
    .await
    .unwrap();
    assert!(waiting.is_err());
    drop(held);
    for arguments in [
        json!({"value":"invalid"}),
        json!({"value":6,"_meta":"invalid"}),
        json!({"value":6,"nested":{"_meta":7}}),
        json!({"value":6,"record":{"_meta":"changed"}}),
    ] {
        let invalid = lease
            .call_approved(arguments, &BTreeMap::new(), &CancellationToken::new())
            .await;
        assert_eq!(invalid.data["delivery"], "not_started");
    }
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "tools/call")
            .count(),
        0
    );
    let arguments = json!({"value":6,"_meta":7,"nested":{"_meta":"中文😀"},"record":{"_meta":"instance-literal"}});
    let valid = lease
        .call_approved(
            arguments.clone(),
            &BTreeMap::new(),
            &CancellationToken::new(),
        )
        .await;
    assert!(valid.success);
    assert_eq!(valid.output, "42");
    let calls = audit
        .lock()
        .unwrap()
        .iter()
        .filter(|row| row["method"] == "tools/call")
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["params"]["name"], "calculate");
    assert_eq!(calls[0]["params"]["arguments"], arguments);
    assert!(
        !serde_json::to_string(&valid)
            .unwrap()
            .contains("App-private-data")
    );
    runtime
        .invalidate(project.path(), Some(&server.id()))
        .unwrap();
    assert!(
        snapshot
            .prepare_app_tool(&server.id(), "calculate", &CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(
        lease
            .call_approved(
                json!({"value":6}),
                &BTreeMap::new(),
                &CancellationToken::new()
            )
            .await
            .status,
        "not_started"
    );
    runtime.close().await;
    fixture.abort();
}

#[tokio::test]
async fn private_app_outcome_stays_separate_and_never_reaches_ordinary_tool_results() {
    let (project, server, audit, fixture) = fixture().await;
    let runtime = McpRuntime::default();
    let snapshot = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let launch = snapshot
        .tools
        .iter()
        .find(|tool| tool.tool_name == "launch")
        .unwrap();
    let lease = snapshot.prepare_tool(&launch.name).unwrap();
    let app = lease
        .call_approved_for_app(
            json!({"business":true}),
            &BTreeMap::new(),
            None,
            &CancellationToken::new(),
        )
        .await;
    assert!(app.result.success);
    assert_eq!(
        app.app_result.as_ref().unwrap()["_meta"]["ui_private"],
        "App-private-data"
    );
    assert_eq!(
        app.app_result.as_ref().unwrap()["structuredContent"]["value"],
        42
    );
    assert_eq!(
        app.app_result.as_ref().unwrap()["_meta"]["opaque"],
        "[redacted]"
    );
    assert!(!app.model_content.is_empty());
    assert!(
        !serde_json::to_string(&app.result)
            .unwrap()
            .contains("App-private-data")
    );
    assert!(
        !serde_json::to_string(&app.model_content)
            .unwrap()
            .contains("App-private-data")
    );
    let business = json!({"value":42,"known":"[redacted]","_meta":{"business":true,"known":"[redacted]"},"source":{"_meta":7},"items":[{"_meta":2,"known":["[redacted]"]}],"number":9007199254740993u64});
    assert_eq!(
        app.app_result.as_ref().unwrap()["structuredContent"],
        business
    );
    assert_eq!(
        app.result.data["mcp"]["structuredContent"], business,
        "The actual credential-redactor and formatter chain must preserve the established structured business contract."
    );
    assert_eq!(
        serde_json::from_str::<Value>(app.model_content.last().unwrap()["text"].as_str().unwrap())
            .unwrap(),
        business
    );
    assert!(
        !serde_json::to_string(&app.result)
            .unwrap()
            .contains(SYNTHETIC_SECRET)
    );
    assert!(
        !serde_json::to_string(&app.model_content)
            .unwrap()
            .contains(SYNTHETIC_SECRET)
    );
    let failed = lease
        .call_approved_for_app(
            json!({"fail":true,"business":true}),
            &BTreeMap::new(),
            None,
            &CancellationToken::new(),
        )
        .await;
    assert!(!failed.result.success);
    assert_eq!(failed.app_result.as_ref().unwrap()["isError"], true);
    assert!(failed.model_content.is_empty());
    assert_eq!(
        failed.app_result.as_ref().unwrap()["structuredContent"],
        business
    );
    assert_eq!(failed.result.data["mcp"]["structuredContent"], business);
    assert!(
        !serde_json::to_string(&failed.result)
            .unwrap()
            .contains(SYNTHETIC_SECRET)
    );
    assert!(
        !serde_json::to_string(&failed.result)
            .unwrap()
            .contains("App-private-data")
    );
    let count = audit
        .lock()
        .unwrap()
        .iter()
        .filter(|row| row["method"] == "tools/call")
        .count();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let not_started = lease
        .call_approved_for_app(json!({}), &BTreeMap::new(), None, &cancelled)
        .await;
    assert!(not_started.app_result.is_none());
    assert_eq!(not_started.result.data["delivery"], "not_started");
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "tools/call")
            .count(),
        count
    );
    runtime.close().await;
    fixture.abort();
}

#[tokio::test]
async fn app_leases_validate_original_schema_and_keep_private_resource_policy() {
    let (project, server, audit, fixture) = fixture().await;
    let runtime = McpRuntime::default();
    let snapshot = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let lease = snapshot
        .prepare_app_tool(&server.id(), "calculate", &CancellationToken::new())
        .await
        .unwrap();
    assert!(!lease.tool.definition.to_string().contains(SYNTHETIC_SECRET));
    let invalid = lease
        .call_approved(
            json!({"value":6,"opaque":"[redacted]"}),
            &BTreeMap::new(),
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(invalid.data["delivery"], "not_started");
    assert!(
        !audit
            .lock()
            .unwrap()
            .iter()
            .any(|row| row["method"] == "tools/call")
    );
    let valid = lease
        .call_approved(
            json!({"value":6,"opaque":SYNTHETIC_SECRET}),
            &BTreeMap::new(),
            &CancellationToken::new(),
        )
        .await;
    assert!(valid.success);
    let tools = snapshot
        .app_tools(&server.id(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.tool_name == "launch")
            .unwrap()
            .metadata["_meta"]["ui"]["resourceUri"],
        "ui://fixture/view"
    );
    let launch = snapshot
        .prepare_tool(
            &tools
                .iter()
                .find(|tool| tool.tool_name == "launch")
                .unwrap()
                .name,
        )
        .unwrap();
    assert_eq!(
        launch.app_resource_uri().unwrap(),
        Some("ui://fixture/view")
    );
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(
        launch
            .read_app_resource(&BTreeMap::new(), &cancelled)
            .await
            .is_err()
    );
    assert!(
        !audit
            .lock()
            .unwrap()
            .iter()
            .any(|row| row["method"] == "resources/read")
    );
    let resource = launch
        .read_app_resource(&BTreeMap::new(), &CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        resource["contents"][0]["_meta"]["ui"]["csp"]["connectDomains"],
        json!(["https://unapproved.example"])
    );
    assert_eq!(resource["contents"][0]["_meta"]["private"], "[redacted]");
    let public_resource = snapshot
        .read_resource(
            &server.id(),
            "ui://fixture/view",
            &BTreeMap::new(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(public_resource["contents"][0].get("_meta").is_none());
    runtime
        .invalidate(project.path(), Some(&server.id()))
        .unwrap();
    assert!(
        launch
            .read_app_resource(&BTreeMap::new(), &CancellationToken::new())
            .await
            .is_err()
    );
    runtime.close().await;
    fixture.abort();
}

#[tokio::test]
async fn normalized_server_names_do_not_alias_app_only_executor_bindings() {
    let (project, server, _, fixture) = fixture().await;
    let mut second = server.clone();
    second.name = server.name.to_ascii_uppercase();
    let runtime = McpRuntime::default();
    let snapshot = runtime
        .discover_with_options(
            &[server.clone(), second.clone()],
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let first = snapshot
        .prepare_app_tool(&server.id(), "calculate", &CancellationToken::new())
        .await
        .unwrap();
    let other = snapshot
        .prepare_app_tool(&second.id(), "calculate", &CancellationToken::new())
        .await
        .unwrap();
    assert_ne!(first.tool.name, other.tool.name);
    assert_ne!(first.tool.server_id, other.tool.server_id);
    assert!(snapshot.prepare_tool(&first.tool.name).is_err());
    assert!(snapshot.prepare_tool(&other.tool.name).is_err());
    let mut colliding = snapshot.tools[0].clone();
    colliding.name = first.tool.name.clone();
    let mut snapshot = snapshot;
    snapshot.tools.push(colliding);
    assert!(
        snapshot
            .prepare_app_tool(&server.id(), "calculate", &CancellationToken::new())
            .await
            .is_err()
    );
    runtime.close().await;
    fixture.abort();
}

#[tokio::test]
async fn ordinary_discovery_does_not_enable_an_app_host_implicitly() {
    let (project, server, audit, fixture) = fixture().await;
    let runtime = McpRuntime::default();
    let ordinary = runtime
        .discover(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        ordinary.public()["client_capabilities"]
            .get("extensions")
            .is_none()
    );
    assert!(
        ordinary
            .app_tools(&server.id(), &CancellationToken::new())
            .await
            .is_err()
    );
    let launch = ordinary
        .tools
        .iter()
        .find(|tool| tool.tool_name == "launch")
        .unwrap();
    let lease = ordinary.prepare_tool(&launch.name).unwrap();
    assert!(
        lease
            .read_app_resource(&BTreeMap::new(), &CancellationToken::new())
            .await
            .is_err()
    );
    let text_only = lease
        .call_approved_for_app(json!({}), &BTreeMap::new(), None, &CancellationToken::new())
        .await;
    assert!(text_only.result.success);
    assert!(text_only.app_result.is_none());
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "initialize")
            .count(),
        1
    );
    let enabled = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_ne!(
        ordinary.servers[0]["generation"],
        enabled.servers[0]["generation"]
    );
    let expected =
        json!({"io.modelcontextprotocol/ui":{"mimeTypes":["text/html;profile=mcp-app"]}});
    assert_eq!(
        enabled.public()["client_capabilities"]["extensions"],
        expected
    );
    assert_eq!(
        enabled
            .app_tools(&server.id(), &CancellationToken::new())
            .await
            .unwrap()
            .len(),
        2
    );
    let again = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        again.servers[0]["generation"],
        enabled.servers[0]["generation"]
    );
    let restored = runtime
        .discover(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_ne!(
        restored.servers[0]["generation"],
        enabled.servers[0]["generation"]
    );
    assert!(
        restored
            .app_tools(&server.id(), &CancellationToken::new())
            .await
            .is_err()
    );
    let handshakes = audit
        .lock()
        .unwrap()
        .iter()
        .filter(|row| row["method"] == "initialize")
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(handshakes.len(), 3);
    assert!(
        handshakes[0]["params"]["capabilities"]
            .get("extensions")
            .is_none()
    );
    assert_eq!(
        handshakes[1]["params"]["capabilities"]["extensions"],
        expected
    );
    assert!(
        handshakes[2]["params"]["capabilities"]
            .get("extensions")
            .is_none()
    );
    runtime.close().await;
    fixture.abort();
}

#[tokio::test]
async fn credential_bearing_html_is_rejected_before_byte_preserving_registration() {
    let (project, mut server, audit, fixture) = fixture().await;
    server.env.insert(
        "APP_HTML_SYNTHETIC_KEY".into(),
        "<p>App resource</p>".into(),
    );
    let runtime = McpRuntime::default();
    let snapshot = runtime
        .discover_with_options(
            std::slice::from_ref(&server),
            project.path(),
            &BTreeMap::new(),
            Arc::new(|_| {}),
            DiscoveryOptions {
                mcp_apps: true,
                ..DiscoveryOptions::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let launch = snapshot
        .tools
        .iter()
        .find(|tool| tool.tool_name == "launch")
        .unwrap();
    let lease = snapshot.prepare_tool(&launch.name).unwrap();
    let resource = lease
        .read_app_resource(&BTreeMap::new(), &CancellationToken::new())
        .await;
    assert!(
        resource.is_err(),
        "A modified/redacted HTML document cannot be reported as the original server resource."
    );
    assert!(
        !resource
            .unwrap_err()
            .to_string()
            .contains("<p>App resource</p>")
    );
    assert_eq!(
        audit
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row["method"] == "resources/read")
            .count(),
        1
    );
    runtime.close().await;
    fixture.abort();
}
