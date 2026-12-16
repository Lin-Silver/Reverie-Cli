use super::*;
use serde_json::json;

fn resource(uri: &str) -> Value {
    json!({"contents":[{"uri":uri,"mimeType":MCP_APP_MIME,"text":"<!doctype html><html>offline</html>"}]})
}

#[test]
fn validates_only_exact_offline_resource_and_preserves_binding() {
    let uri = "ui://fixture/dashboard";
    let binding = json!({"server_name":"fixture", "identity":"fixed", "unknown":{"keep":true}});
    let validated = validate_ui_resource(&resource(uri), uri, &binding).unwrap();
    assert_eq!(validated.html(), "<!doctype html><html>offline</html>");
    assert_eq!(validated.source()["kind"], "mcp");
    assert_eq!(validated.source()["identity"], "fixed");
    assert_eq!(validated.source()["unknown"], binding["unknown"]);
    assert_eq!(validated.source()["granted_csp"], json!({}));
    assert_eq!(validated.source()["granted_permissions"], json!({}));
    assert_eq!(
        validated.source()["content_hash"].as_str().unwrap().len(),
        64
    );
    assert_eq!(validated.source()["cache_key"].as_str().unwrap().len(), 64);
}

#[test]
fn refuses_uri_traversal_credentials_queries_and_encoded_separators() {
    for uri in [
        "https://fixture/dashboard",
        "ui:///dashboard",
        "ui://u:p@fixture/a",
        "ui://fixture/a?x=1",
        "ui://fixture/a#x",
        "ui://fixture/../a",
        "ui://fixture/%2e%2e/a",
        "ui://fixture/a%5cb",
        "ui://fixture/a%00b",
        "ui://fixture/%zz",
    ] {
        assert!(
            validate_ui_resource(&resource(uri), uri, &json!({"server_name":"fixture"})).is_err(),
            "{uri}"
        );
    }
    let uri = "ui://fixture/a";
    assert!(
        validate_ui_resource(
            &resource("ui://fixture/b"),
            uri,
            &json!({"server_name":"fixture"})
        )
        .is_err()
    );
}

#[test]
fn refuses_nonempty_offline_csp_permissions_and_legacy_csp() {
    let uri = "ui://fixture/a";
    for meta in [
        json!({"ui":{"csp":{"connectDomains":["https://example.test"]}}}),
        json!({"ui":{"csp":{"typo":[]}}}),
        json!({"ui":{"permissions":{"camera":{}}}}),
        json!({"openai/widgetCSP":{"connect_domains":[]}}),
        json!({"ui":false}),
    ] {
        let mut input = resource(uri);
        input["contents"][0]["_meta"] = meta;
        assert!(validate_ui_resource(&input, uri, &json!({"server_name":"fixture"})).is_err());
    }
    let mut input = resource(uri);
    input["contents"][0]["_meta"] = json!({"ui":{"csp":{"connectDomains":[],"resourceDomains":[],"frameDomains":[],"baseUriDomains":[]},"permissions":{},"prefersBorder":true}});
    assert!(validate_ui_resource(&input, uri, &json!({"server_name":"fixture"})).is_ok());
}

#[test]
fn enforces_mime_one_text_resource_and_utf8_byte_limit() {
    let uri = "ui://fixture/a";
    let binding = json!({"server_name":"fixture"});
    let mut input = resource(uri);
    input["contents"][0]["mimeType"] = json!(" Text/HTML ; profile=mcp-app ");
    assert!(validate_ui_resource(&input, uri, &binding).is_ok());
    input["contents"][0]["mimeType"] = json!("text/html");
    assert!(validate_ui_resource(&input, uri, &binding).is_err());
    input = resource(uri);
    input["contents"][0]["text"] = json!("界".repeat(700_000));
    assert!(validate_ui_resource(&input, uri, &binding).is_err());
    assert!(validate_ui_resource(&json!({"contents":[{},{}]}), uri, &binding).is_err());
    assert!(
        validate_ui_resource(
            &json!({"contents":[{"uri":uri,"mimeType":MCP_APP_MIME,"blob":"eA=="}]}),
            uri,
            &binding
        )
        .is_err()
    );
}

#[test]
fn public_projection_preserves_structured_business_keys_exactly() {
    let business = json!({"_meta":{"business":true},"source":{"_meta":7},"items":[{"_meta":2}],"number":9007199254740993u64});
    let input = json!({"content":[{"type":"text","text":"ok","_meta":{"private":"secret"},"nested":{"_meta":1,"keep":true}}],"structuredContent":business,"isError":false,"_meta":{"credential":"private"},"other":"private"});
    let public = public_mcp_result(&input);
    assert_eq!(public["structuredContent"], business);
    assert_eq!(
        public["content"],
        json!([{"type":"text","text":"ok","nested":{"keep":true}}])
    );
    assert!(public.get("_meta").is_none());
    assert!(public.get("other").is_none());

    for is_error in [false, true] {
        let mut envelope = input.clone();
        envelope["isError"] = json!(is_error);
        let original = envelope.clone();
        let formatted = crate::mcp::result::format_call_result(&envelope);
        assert_eq!(
            formatted.history_result["structuredContent"], public["structuredContent"],
            "The actual MCP result consumer must preserve the same structured business fields as the App projection."
        );
        assert_eq!(formatted.history_result["content"], public["content"]);
        assert!(formatted.history_result.get("_meta").is_none());
        assert_eq!(formatted.output, "ok");
        assert_eq!(formatted.is_error, is_error);
        assert_eq!(formatted.message_content.len(), 2);
        assert_eq!(
            formatted.message_content[0],
            json!({"type":"text","text":"ok"})
        );
        assert_eq!(
            serde_json::from_str::<Value>(formatted.message_content[1]["text"].as_str().unwrap())
                .unwrap(),
            business
        );
        for value in [&formatted.history_result, &json!(formatted.message_content)] {
            assert!(!value.to_string().contains("secret"));
            assert!(!value.to_string().contains("credential"));
        }
        assert_eq!(envelope, original);
    }
}

#[test]
fn normalization_fails_closed_and_retains_pinned_legacy_template_alias() {
    assert_eq!(
        normalize_tool_ui(&json!({"_meta":{"ui/resourceUri":"ui://fixture/standard"}}))["resourceUri"],
        "ui://fixture/standard"
    );
    assert_eq!(
        normalize_tool_ui(&json!({})),
        json!({"resourceUri":null,"visibility":["model","app"]})
    );
    assert_eq!(
        normalize_tool_ui(&json!({"_meta":{"ui":false}})),
        json!({"visibility":[]})
    );
    assert_eq!(
        normalize_tool_ui(
            &json!({"_meta":{"openai/outputTemplate":"ui://fixture/a","ui":{"visibility":["app"],"unknown":8}}})
        ),
        json!({"resourceUri":"ui://fixture/a","visibility":["app"],"unknown":8})
    );
    assert_eq!(
        normalize_tool_ui(&json!({"_meta":{"ui":{"visibility":["invalid"]}}}))["visibility"],
        json!([])
    );
}

#[test]
fn tool_binding_rejects_ambiguous_names_and_updates_cache_identity() {
    let uri = "ui://fixture/a";
    let mut validated =
        validate_ui_resource(&resource(uri), uri, &json!({"server_name":"fixture"})).unwrap();
    let before = validated.source()["cache_key"].clone();
    validated
        .bind_tools(&[("refresh".into(), "mcp__fixture__refresh".into())])
        .unwrap();
    assert_eq!(
        validated.source()["tool_bindings"]["refresh"],
        "mcp__fixture__refresh"
    );
    assert_ne!(validated.source()["cache_key"], before);
    assert!(
        validated
            .bind_tools(&[
                ("refresh".into(), "one".into()),
                ("refresh".into(), "two".into())
            ])
            .is_err()
    );
}

#[test]
fn tool_binding_limit_refuses_truncation_and_preserves_existing_binding() {
    let uri = "ui://fixture/a";
    let mut validated =
        validate_ui_resource(&resource(uri), uri, &json!({"server_name":"fixture"})).unwrap();
    let bindings = (0..32)
        .map(|index| (format!("tool_{index}"), format!("executor_{index}")))
        .collect::<Vec<_>>();
    validated.bind_tools(&bindings).unwrap();
    assert_eq!(
        validated.source()["tool_bindings"]
            .as_object()
            .unwrap()
            .len(),
        32
    );
    assert_eq!(
        validated.source()["tool_bindings"]["tool_31"],
        "executor_31"
    );
    let before = validated.source().clone();
    let mut too_many = bindings;
    too_many.push(("tool_32".into(), "executor_32".into()));
    assert!(
        validated.bind_tools(&too_many).is_err(),
        "An App must not receive a successful binding with silently missing tools."
    );
    assert_eq!(validated.source(), &before);
    assert_eq!(validated.html(), "<!doctype html><html>offline</html>");
}
