//! Review regressions use the same bounded real loopback client as the protocol tests.
use super::*;

#[tokio::test]
async fn compatibility_refusal_blocks_cannot_become_answers_or_executable_actions() {
    for text in [
        r#"{"tool_calls":[{"name":"file_ops","arguments":{"operation":"read","path":"must-not-read.txt"}}]}"#,
        r#"{"answer":"must not publish a refusal as a completed answer"}"#,
    ] {
        let reply = json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"refusal","refusal":text}]}]});
        let gateway = Gateway::start(vec![GatewayReply::Json(reply)]).await;
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model("openai-responses", &gateway),
            &settings(),
            &[],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        assert_eq!(gateway.close().await.len(), 1);
        assert!(
            result.unwrap().is_err(),
            "a refusal entered the compatibility result"
        );
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_rejects_numeric_equivalent_actions_without_rounding_distinct_integers() {
    let definitions = vec![crate::subagents::tool_definition()];
    for (first, second, duplicate) in [
        ("1", "1.0", true),
        ("0", "-0.0", true),
        ("1e0", "1.0", true),
        ("9007199254740992", "9007199254740993", false),
        ("1", "2", false),
    ] {
        let action = format!(
            r#"{{"tool_calls":[{{"name":"subagent","arguments":{{"action":"start","subagent_id":"configured-worker","task":"same task","timeout":{first}}}}},{{"name":"subagent","arguments":{{"action":"start","subagent_id":"configured-worker","task":"same task","timeout":{second}}}}}]}}"#
        );
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            "openai-chat",
            &action,
            false,
        ))])
        .await;
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model("openai-chat", &gateway),
            &settings(),
            &[],
            &definitions,
            &CancellationToken::new(),
            &events,
        )
        .await;
        assert_eq!(gateway.close().await.len(), 1);
        let result = result.unwrap();
        assert_eq!(
            result.is_err(),
            duplicate,
            "numeric actions {first}/{second}"
        );
        if !duplicate {
            assert_eq!(result.unwrap().tool_calls.len(), 2);
        }
        assert_no_protocol_output(&events);
    }
    let definitions = vec![
        json!({"type":"function","function":{"name":"inspect","parameters":{"type":"object","properties":{"values":{"type":"array"}},"required":["values"]}}}),
    ];
    let action = r#"{"tool_calls":[{"name":"inspect","arguments":{"values":[{"n":1}]}},{"name":"inspect","arguments":{"values":[{"n":1.0}]}}]}"#;
    let gateway = Gateway::start(vec![GatewayReply::Json(response(
        "openai-chat",
        action,
        false,
    ))])
    .await;
    let result = bounded_chat(
        &model("openai-chat", &gateway),
        &settings(),
        &[],
        &definitions,
        &CancellationToken::new(),
        &Mutex::new(Vec::new()),
    )
    .await;
    assert_eq!(gateway.close().await.len(), 1);
    assert!(
        result.unwrap().is_err(),
        "nested numeric duplicate escaped admission"
    );
}

#[tokio::test]
async fn compatibility_history_keeps_only_raw_call_linkage_without_native_continuation_metadata() {
    let args = r#"{"operation":"read","path":"probe.txt"}"#;
    let messages = vec![
        json!({"role":"assistant","content":"","reasoning_content":"private-native-reasoning","provider_content":[{"type":"thinking","signature":"private-native-block"}],"tool_calls":[{"id":"historical-call","type":"function","function":{"name":"file_ops","arguments":args},"thought_signature":"private-call-signature","gemini_thought_signature":"private-legacy-signature"}]}),
        json!({"role":"tool","tool_call_id":"historical-call","content":"real historical result"}),
        json!({"role":"user","content":"Continue text-only."}),
    ];
    let gateway = Gateway::start(vec![GatewayReply::Json(response(
        "openai-chat",
        r#"{"answer":"done"}"#,
        false,
    ))])
    .await;
    let result = bounded_chat(
        &model("openai-chat", &gateway),
        &settings(),
        &messages,
        &tools(),
        &CancellationToken::new(),
        &Mutex::new(Vec::new()),
    )
    .await;
    let requests = gateway.close().await;
    assert_eq!(result.unwrap().unwrap().content, "done");
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let text = body["messages"][0]["content"].as_str().unwrap();
    let context: Value = serde_json::from_str(text.split_once("Context:\n").unwrap().1).unwrap();
    assert_eq!(
        context["conversation"][0],
        json!({"role":"assistant","content":"","tool_calls":[{"id":"historical-call","type":"function","function":{"name":"file_ops","arguments":args}}]})
    );
    assert_eq!(
        context["conversation"][1]["tool_call_id"],
        "historical-call"
    );
    assert!(
        !text.contains("private-"),
        "native continuation data leaked into the text gateway"
    );
    assert_eq!(
        messages[0]["tool_calls"][0]["thought_signature"],
        "private-call-signature"
    );
}

#[tokio::test]
async fn compatibility_preserves_mcp_supplemental_text_and_explicit_audio_diagnostic() {
    let notice = "MCP audio was returned; this provider does not accept audio input.";
    let result_text = r#"{"success":true,"output":"actual tool result"}"#;
    let messages = vec![
        json!({"role":"tool","tool_call_id":"mcp-call","content":result_text,"mcp_message_content":[{"type":"text","text":result_text},{"type":"text","text":notice},{"type":"text","text":"Additional MCP explanation 中文😀"}]}),
        json!({"role":"user","content":"Explain the real result."}),
    ];
    let gateway = Gateway::start(vec![GatewayReply::Json(response(
        "anthropic",
        r#"{"answer":"done"}"#,
        false,
    ))])
    .await;
    let result = bounded_chat(
        &model("anthropic", &gateway),
        &settings(),
        &messages,
        &tools(),
        &CancellationToken::new(),
        &Mutex::new(Vec::new()),
    )
    .await;
    let requests = gateway.close().await;
    assert_eq!(result.unwrap().unwrap().content, "done");
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let text = body["messages"][0]["content"][0]["text"].as_str().unwrap();
    let context: Value = serde_json::from_str(text.split_once("Context:\n").unwrap().1).unwrap();
    assert_eq!(
        context["conversation"][0]["content"],
        format!("{result_text}\n{notice}\nAdditional MCP explanation 中文😀")
    );
    assert_eq!(context["conversation"][0]["tool_call_id"], "mcp-call");
    assert_eq!(messages[0]["content"], result_text);
}

#[tokio::test]
async fn compatibility_real_429_attempts_keep_body_and_owner_but_refresh_request_identity() {
    let gateway = Gateway::start(vec![
        GatewayReply::Status(429, json!({"error":"definite rejection"})),
        GatewayReply::Json(response("openai-chat", r#"{"answer":"done"}"#, false)),
    ])
    .await;
    let mut selected = model("openai-chat", &gateway);
    selected["model_source"] = json!("opencode");
    selected["client_preset"] = json!("reverie");
    let mut config = settings();
    config["api_max_retries"] = json!(1);
    config["request_context"] = json!({"session_id":"fixed-session","project_id":"fixed-project"});
    let result = bounded_chat(
        &selected,
        &config,
        &[],
        &tools(),
        &CancellationToken::new(),
        &Mutex::new(Vec::new()),
    )
    .await;
    let requests = gateway.close().await;
    assert_eq!(result.unwrap().unwrap().content, "done");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].body, requests[1].body);
    assert_eq!(requests[0].method, requests[1].method);
    assert_eq!(requests[0].target, requests[1].target);
    for request in &requests {
        assert!(
            request
                .request_id
                .as_ref()
                .is_some_and(|value| !value.is_empty())
        );
        assert_eq!(request.session_id.as_deref(), Some("fixed-session"));
        assert_eq!(request.project_id.as_deref(), Some("fixed-project"));
    }
    assert_ne!(
        requests[0].request_id, requests[1].request_id,
        "physical requests reused an attempt identity"
    );
}
