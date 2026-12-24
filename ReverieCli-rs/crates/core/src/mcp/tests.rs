use super::*;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "Requires the Node loopback fixture; run scripts/verification/rust-mcp-smoke.mjs"]
async fn native_protocol_rpc() {
    let root = PathBuf::from(std::env::var_os("REVERIE_MCP_SMOKE_ROOT").expect("smoke root"));
    let repository = crate::config::canonical_project(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    )
    .unwrap();
    let fixture = repository.join("scripts/verification/rust-mcp-smoke.mjs");
    let node = std::env::var("REVERIE_MCP_NODE").expect("Node executable");
    let base = std::env::var("REVERIE_MCP_FIXTURE_URL").expect("loopback server");
    let project = root.join("工作区");
    fs::create_dir_all(&project).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let notify: Notify = Arc::new(move |value| captured.lock().unwrap().push(value));
    let cancel = CancellationToken::new();
    let mut checks = Vec::new();
    for (transport, raw) in [
        (
            "stdio",
            json!({"type":"stdio","command":node,"args":[fixture,"--serve-stdio","repeat","repeat"],
            "env":{"MCP_FIXTURE_SECRET":"fixture-private-secret","MCP_FIXTURE_AUDIT":root.join("stdio-audit.jsonl")},"timeout":1200}),
        ),
        (
            "http",
            json!({"type":"http","url":format!("{base}/http"),"headers":{"Authorization":"Bearer fixture-private-secret"},"timeout":1200}),
        ),
        (
            "sse",
            json!({"type":"sse","url":format!("{base}/sse"),"headers":{"Authorization":"Bearer fixture-private-secret"},"timeout":1200}),
        ),
    ] {
        let runtime = McpRuntime::new();
        let mut configuration = raw.clone();
        let untrusted = ServerConfig::parse(transport, "manual", &configuration).unwrap();
        let untrusted_snapshot = runtime
            .discover(
                &[untrusted],
                &project,
                &BTreeMap::new(),
                notify.clone(),
                &cancel,
            )
            .await
            .unwrap();
        assert!(untrusted_snapshot.tools.is_empty());
        assert_eq!(untrusted_snapshot.servers[0]["status"], "trust_required");
        if transport == "stdio" {
            assert!(!root.join("stdio-audit.jsonl").exists());
        }
        configuration["trust"] = json!(true);
        let server = ServerConfig::parse(transport, "manual", &configuration).unwrap();
        let snapshot = runtime
            .discover(
                std::slice::from_ref(&server),
                &project,
                &BTreeMap::new(),
                notify.clone(),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(
            snapshot.servers[0]["status"],
            "partial",
            "{transport}: {}",
            snapshot.public()
        );
        assert_eq!(snapshot.servers[0]["protocol_version"], "2025-06-18");
        assert!(
            snapshot
                .tools
                .iter()
                .all(|tool| !["app_only", "broken"].contains(&tool.tool_name.as_str()))
        );
        let tool = |name: &str| {
            snapshot
                .tools
                .iter()
                .find(|tool| tool.tool_name == name)
                .unwrap()
                .name
                .clone()
        };
        let echo = snapshot.prepare_tool(&tool("echo")).unwrap();
        let result = echo
            .call_approved(json!({"message":"中文🙂"}), &BTreeMap::new(), &cancel)
            .await;
        assert!(result.success, "{transport}: {result:?}");
        assert!(result.output.contains("中文🙂"));
        assert!(
            !serde_json::to_string(&result)
                .unwrap()
                .contains("fixture-private-secret")
        );
        assert!(result.data["mcp"].get("_meta").is_none());
        assert!(result.data["mcp"]["content"][0].get("_meta").is_none());
        assert_eq!(
            result.data["mcp"]["structuredContent"],
            json!({"fixture":true,"_meta":{"secret":"[redacted]"}}),
            "Structured business fields survive the actual result chain; known credentials remain redacted."
        );
        let resource = snapshot
            .read_resource(&server.id(), "fixture://note", &BTreeMap::new(), &cancel)
            .await
            .unwrap();
        assert_eq!(resource["contents"][0]["text"], "fixture resource");
        let prompt = snapshot
            .get_prompt(
                &server.id(),
                "fixture-prompt",
                json!({"name":"reader"}),
                &BTreeMap::new(),
                &cancel,
            )
            .await
            .unwrap();
        assert!(prompt["messages"].is_array());
        assert_eq!(prompt["messages"][0]["role"], "user");
        assert!(
            prompt["messages"][0]["content"]["text"]
                .as_str()
                .unwrap()
                .contains("reader")
        );
        for arguments in [
            json!({"name":7}),
            json!({"name":null}),
            json!({"name":true}),
            json!({"name":[]}),
            json!({"name":{"nested":"value"}}),
            json!({"name":"reader","other":7}),
        ] {
            let rejected = snapshot
                .get_prompt(
                    &server.id(),
                    "fixture-prompt",
                    arguments,
                    &BTreeMap::new(),
                    &cancel,
                )
                .await
                .unwrap_err();
            assert_eq!(
                rejected.to_string(),
                "MCP prompt argument values must be strings.",
                "{transport}: non-string prompt values must be refused before RPC."
            );
        }
        if transport == "stdio" {
            let prompts = fs::read_to_string(root.join("stdio-audit.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|value| value["method"] == "prompts/get")
                .collect::<Vec<_>>();
            assert_eq!(prompts.len(), 1);
            assert_eq!(prompts[0]["arguments"], json!({"name":"reader"}));
        }
        let raw = "  reader\r\n中文😀 ${not_expanded} \\literal  ";
        let arguments = json!({"name":raw,"_meta":"literal-prompt-argument","empty":""});
        let exact = snapshot
            .get_prompt(
                &server.id(),
                "fixture-prompt",
                arguments.clone(),
                &BTreeMap::new(),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(
            exact["messages"][0]["content"]["text"],
            format!("Hello {raw}")
        );
        if transport == "stdio" {
            let prompts = fs::read_to_string(root.join("stdio-audit.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|value| value["method"] == "prompts/get")
                .collect::<Vec<_>>();
            assert_eq!(prompts.len(), 2);
            assert_eq!(prompts[1]["arguments"], arguments);
        }
        let failure = snapshot
            .prepare_tool(&tool("fail"))
            .unwrap()
            .call_approved(json!({}), &BTreeMap::new(), &cancel)
            .await;
        assert!(!failure.success);
        assert_eq!(failure.output, "fixture tool failure");
        assert_eq!(failure.data["delivery"], "completed");
        let rpc_failure = snapshot
            .prepare_tool(&tool("rpc_error"))
            .unwrap()
            .call_approved(json!({}), &BTreeMap::new(), &cancel)
            .await;
        assert!(!rpc_failure.success);
        assert_eq!(rpc_failure.data["delivery"], "completed");
        assert!(
            !rpc_failure
                .error
                .unwrap()
                .contains("fixture-private-secret")
        );
        let resource_failure = snapshot
            .read_resource(&server.id(), "fixture://failure", &BTreeMap::new(), &cancel)
            .await
            .unwrap_err();
        assert!(
            !resource_failure
                .to_string()
                .contains("fixture-private-secret")
        );
        for arguments in [json!({}), json!({"message":7})] {
            let invalid = echo
                .call_approved(arguments, &BTreeMap::new(), &cancel)
                .await;
            assert_eq!(invalid.status, "not_started");
            assert_eq!(invalid.data["delivery"], "not_started");
        }
        if transport == "stdio" {
            let calls = fs::read_to_string(root.join("stdio-audit.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|value| value["method"] == "tools/call" && value["tool"] == "echo")
                .count();
            assert_eq!(
                calls, 1,
                "Invalid arguments must not reach the stdio server."
            );
        }
        let progress = snapshot
            .prepare_tool(&tool("progress"))
            .unwrap()
            .call_approved(json!({}), &BTreeMap::new(), &cancel)
            .await;
        assert!(progress.success);
        let event_text = serde_json::to_string(&*events.lock().unwrap()).unwrap();
        assert!(event_text.contains("mcp.progress"));
        assert!(!event_text.contains("fixture-private-secret"));
        let rotation = snapshot
            .prepare_tool(&tool("rotate"))
            .unwrap()
            .call_approved(json!({}), &BTreeMap::new(), &cancel)
            .await;
        assert!(rotation.success);
        let obsolete = echo
            .call_approved(
                json!({"message":"must not execute"}),
                &BTreeMap::new(),
                &cancel,
            )
            .await;
        assert_eq!(obsolete.status, "not_started");
        let next = runtime
            .discover(
                std::slice::from_ref(&server),
                &project,
                &BTreeMap::new(),
                notify.clone(),
                &cancel,
            )
            .await
            .unwrap();
        assert_ne!(
            snapshot.servers[0]["generation"],
            next.servers[0]["generation"]
        );
        let hang = next
            .tools
            .iter()
            .find(|tool| tool.tool_name == "hang")
            .unwrap();
        let cancelled = next
            .prepare_tool(&hang.name)
            .unwrap()
            .call_approved(json!({}), &BTreeMap::new(), &cancel)
            .await;
        assert_eq!(cancelled.status, "unknown");
        assert_eq!(cancelled.data["delivery"], "unknown");
        let after_timeout = next
            .tools
            .iter()
            .find(|tool| tool.tool_name == "echo")
            .unwrap();
        let obsolete = next
            .prepare_tool(&after_timeout.name)
            .unwrap()
            .call_approved(
                json!({"message":"must not replay after timeout"}),
                &BTreeMap::new(),
                &cancel,
            )
            .await;
        assert_eq!(obsolete.status, "not_started");
        let mut generation = next.servers[0]["generation"].clone();
        let encodings: &[&str] = if transport == "http" {
            &["sse", "json"]
        } else {
            &["sse"]
        };
        for encoding in encodings {
            for shape in ["null", "boolean", "number", "string", "array"] {
                let current = runtime
                    .discover(
                        std::slice::from_ref(&server),
                        &project,
                        &BTreeMap::new(),
                        notify.clone(),
                        &cancel,
                    )
                    .await
                    .unwrap();
                assert_ne!(generation, current.servers[0]["generation"]);
                generation = current.servers[0]["generation"].clone();
                let target = current
                    .tools
                    .iter()
                    .find(|tool| tool.tool_name == "fail")
                    .unwrap();
                let lease = current.prepare_tool(&target.name).unwrap();
                if shape == "null" {
                    let valid = lease
                        .call_approved(
                            json!({"_fixture_result":"object","_fixture_encoding":encoding}),
                            &BTreeMap::new(),
                            &cancel,
                        )
                        .await;
                    assert!(valid.success, "{transport}/{encoding}: {valid:?}");
                    assert_eq!(valid.data["delivery"], "completed");
                    assert_eq!(valid.output, "fixture object result");
                    assert_eq!(
                        valid.data["mcp"]["structuredContent"],
                        json!({"nested":[null,true,7,"literal",[]]})
                    );
                }
                let arguments = json!({"_fixture_result":shape,"_fixture_encoding":encoding});
                let malformed = lease
                    .call_approved(arguments.clone(), &BTreeMap::new(), &cancel)
                    .await;
                assert!(
                    !malformed.success,
                    "{transport}/{encoding}/{shape}: {malformed:?}"
                );
                assert_eq!(malformed.status, "unknown");
                assert_eq!(malformed.data["delivery"], "unknown");
                assert_eq!(
                    malformed.error.as_deref(),
                    Some("MCP returned a non-object JSON-RPC result.")
                );
                assert!(malformed.data.get("mcp").is_none());
                let obsolete = lease
                    .call_approved(arguments, &BTreeMap::new(), &cancel)
                    .await;
                assert!(!obsolete.success);
                assert_eq!(obsolete.status, "not_started");
                assert_eq!(obsolete.data["delivery"], "not_started");
            }
            let recovered = runtime
                .discover(
                    std::slice::from_ref(&server),
                    &project,
                    &BTreeMap::new(),
                    notify.clone(),
                    &cancel,
                )
                .await
                .unwrap();
            assert_ne!(generation, recovered.servers[0]["generation"]);
            let target = recovered
                .tools
                .iter()
                .find(|tool| tool.tool_name == "fail")
                .unwrap();
            let valid = recovered
                .prepare_tool(&target.name)
                .unwrap()
                .call_approved(
                    json!({"_fixture_result":"object","_fixture_encoding":encoding}),
                    &BTreeMap::new(),
                    &cancel,
                )
                .await;
            assert!(valid.success, "{transport}/{encoding}: {valid:?}");
            assert_eq!(valid.data["delivery"], "completed");
            assert_eq!(valid.output, "fixture object result");
            assert_eq!(
                valid.data["mcp"]["structuredContent"],
                json!({"nested":[null,true,7,"literal",[]]})
            );
        }
        if transport == "stdio" {
            let replies = fs::read_to_string(root.join("stdio-audit.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|value| value.get("result_shape").is_some())
                .collect::<Vec<_>>();
            assert_eq!(
                replies.len(),
                7,
                "Malformed results must never be replayed."
            );
            assert_eq!(
                replies
                    .iter()
                    .map(|value| value["result_shape"].clone())
                    .collect::<Vec<_>>(),
                vec![
                    json!("object"),
                    json!("null"),
                    json!("boolean"),
                    json!("number"),
                    json!("string"),
                    json!("array"),
                    json!("object")
                ]
            );
            assert!(
                replies
                    .iter()
                    .all(|value| value["tool"] == "fail" && value["result_encoding"] == "sse")
            );
        }
        let discover = async || {
            runtime
                .discover(
                    std::slice::from_ref(&server),
                    &project,
                    &BTreeMap::new(),
                    notify.clone(),
                    &cancel,
                )
                .await
                .unwrap()
        };
        let business = json!({"nested":[null,true,7,"原文😀",[]],"label":"[redacted]"});
        for &encoding in encodings {
            for (method, shapes) in [
                (
                    "resources/read",
                    &[
                        "bad-contents",
                        "bad-resource-item",
                        "bad-resource-payload",
                        "bad-missing",
                        "bad-meta",
                        "bad-second",
                        "bad-uri",
                        "bad-text",
                        "bad-blob",
                        "bad-mime",
                        "bad-item-meta",
                        "empty",
                        "text",
                        "blob",
                        "rpc-failure",
                    ][..],
                ),
                (
                    "prompts/get",
                    &[
                        "bad-messages",
                        "bad-message",
                        "bad-content",
                        "bad-missing",
                        "bad-second",
                        "bad-meta",
                        "bad-description",
                        "bad-block",
                        "bad-text",
                        "bad-image",
                        "bad-audio",
                        "bad-link",
                        "bad-size",
                        "bad-embedded",
                        "bad-block-meta",
                        "bad-audience",
                        "bad-priority",
                        "empty",
                        "resource-link",
                        "embedded-resource",
                        "media",
                        "rpc-failure",
                    ][..],
                ),
            ] {
                let invoke = async |current: &McpSnapshot, shape: &str| {
                    if method == "resources/read" {
                        let suffix = if encoding == "json" { "?json" } else { "" };
                        current
                            .read_resource(
                                &server.id(),
                                &format!("fixture://{shape}{suffix}"),
                                &BTreeMap::new(),
                                &cancel,
                            )
                            .await
                    } else {
                        let args = json!({"name":"reader","_fixture_shape":shape,"_fixture_encoding":encoding});
                        current
                            .get_prompt(
                                &server.id(),
                                "fixture-prompt",
                                args,
                                &BTreeMap::new(),
                                &cancel,
                            )
                            .await
                    }
                };
                let mut current = discover().await;
                for &shape in shapes {
                    let response = invoke(&current, shape).await;
                    if shape.starts_with("bad-") {
                        let error = response.expect_err("invalid MCP read result was accepted");
                        assert_eq!(
                            error.to_string(),
                            format!("MCP {method} returned an invalid result structure."),
                            "{transport}/{encoding}/{shape}"
                        );
                        assert_eq!(
                            error.downcast_ref::<Failure>().unwrap().delivery,
                            Delivery::Unknown
                        );
                        let stale = invoke(&current, "empty").await.unwrap_err();
                        assert_eq!(
                            stale.to_string(),
                            "MCP connection or catalogue changed; this call was not replayed."
                        );
                        assert_eq!(
                            stale.downcast_ref::<Failure>().unwrap().delivery,
                            Delivery::NotStarted
                        );
                        let recovered = discover().await;
                        assert_ne!(
                            current.servers[0]["generation"],
                            recovered.servers[0]["generation"]
                        );
                        current = recovered;
                        continue;
                    }
                    if shape == "rpc-failure" {
                        let error = response.unwrap_err();
                        assert_eq!(
                            error.to_string(),
                            "MCP JSON-RPC error -32603: Fixture RPC failure [redacted]"
                        );
                        assert_eq!(
                            error.downcast_ref::<Failure>().unwrap().delivery,
                            Delivery::Completed
                        );
                        assert_eq!(
                            current.servers[0]["generation"],
                            discover().await.servers[0]["generation"]
                        );
                        continue;
                    }
                    let value = response.unwrap();
                    assert!(!value.to_string().contains("fixture-private-secret"));
                    assert!(!value.to_string().contains("_meta"));
                    let messages = &value["messages"];
                    match shape {
                        "empty" => assert_eq!(
                            value,
                            if method == "resources/read" {
                                json!({"contents":[]})
                            } else {
                                json!({"messages":[]})
                            }
                        ),
                        "text" => {
                            assert_eq!(value["extra"], business);
                            assert_eq!(
                                value["contents"],
                                json!([{"uri":"fixture://note","text":"  原文😀\r\n  ","extra":business},{"uri":"urn:fixture:empty","text":""}])
                            );
                        }
                        "blob" => {
                            assert_eq!(value["contents"][0]["blob"], "AQI=");
                            assert_eq!(
                                value["contents"][0]["mimeType"],
                                "application/octet-stream"
                            );
                            assert_eq!(value["extra"]["preserve"], true);
                            assert_eq!(
                                value["contents"][1],
                                json!({"uri":"urn:fixture:both", "text":"kept", "blob":""})
                            );
                            assert_eq!(
                                value["contents"][2],
                                json!({"uri":"urn:fixture:empty", "blob":""})
                            );
                        }
                        "resource-link" => {
                            assert_eq!(value["description"], "fixture prompt");
                            assert_eq!(messages[0]["role"], "assistant");
                            assert_eq!(
                                messages[0]["content"],
                                json!({"type":"resource_link","name":"fixture","uri":"fixture://note","description":"linked resource","title":"Note","size":2,"icons":"June extension"})
                            );
                        }
                        "embedded-resource" => assert_eq!(
                            messages[0]["content"],
                            json!({"type":"resource","resource":{"uri":"fixture://embedded","text":"embedded resource"}})
                        ),
                        "media" => {
                            assert_eq!(value["extra"], business);
                            assert_eq!(
                                messages,
                                &json!([
                                    {"role":"user","extra":7,"content":{"type":"text","text":"  原文😀\r\n  ","extra":business}},
                                    {"role":"assistant","content":{"type":"image","mimeType":"image/png","data":"AQI=","annotations":{"audience":["user","assistant"],"priority":0,"extra":true}}},
                                    {"role":"user","content":{"type":"audio","mimeType":"audio/wav","data":"AwQ="}},
                                    {"role":"assistant","content":{"type":"resource","resource":{"uri":"fixture://part","blob":"BQY=","extra":business}}}
                                ])
                            );
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        if transport == "stdio" {
            configuration["args"] = json!([fixture, "--serve-stdio", "--november"]);
            let newer = ServerConfig::parse("november", "manual", &configuration).unwrap();
            for shape in ["resource-link", "bad-icon-src", "bad-icon-theme", "icons"] {
                let current = runtime
                    .discover(
                        std::slice::from_ref(&newer),
                        &project,
                        &BTreeMap::new(),
                        notify.clone(),
                        &cancel,
                    )
                    .await
                    .unwrap();
                assert_eq!(current.servers[0]["protocol_version"], "2025-11-25");
                let args = json!({"name":"reader", "_fixture_shape":shape});
                let response = current
                    .get_prompt(
                        &newer.id(),
                        "fixture-prompt",
                        args.clone(),
                        &BTreeMap::new(),
                        &cancel,
                    )
                    .await;
                if shape == "icons" {
                    assert_eq!(
                        response.unwrap()["messages"][0]["content"]["icons"],
                        json!([{"src":"https://example.test/icon.png","sizes":["32x32"],"theme":"dark","mimeType":"image/png","extra":true}])
                    );
                } else {
                    let error = response.unwrap_err();
                    assert_eq!(
                        error.to_string(),
                        "MCP prompts/get returned an invalid result structure."
                    );
                    assert_eq!(
                        error.downcast_ref::<Failure>().unwrap().delivery,
                        Delivery::Unknown
                    );
                    let stale = current
                        .get_prompt(
                            &newer.id(),
                            "fixture-prompt",
                            args,
                            &BTreeMap::new(),
                            &cancel,
                        )
                        .await
                        .unwrap_err();
                    assert_eq!(
                        stale.downcast_ref::<Failure>().unwrap().delivery,
                        Delivery::NotStarted
                    );
                }
            }
        }
        runtime.retain_configurations(&project, &[]).unwrap();
        runtime.close().await;
        checks.push(format!("{transport}: real RPC, pagination, roots, resources, prompts, trust, private fields, errors, generation and timeout"));
    }
    fs::write(
        root.join("native-result.json"),
        serde_json::to_vec_pretty(&json!({"checks":checks})).unwrap(),
    )
    .unwrap();
}
