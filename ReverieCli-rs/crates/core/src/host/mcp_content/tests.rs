use super::*;

#[test]
fn shared_feedback_public_mcp_tool_string_keeps_its_original_compact_bytes() {
    let compact = r#"{"success":true,"output":"  exact\r\n😀  ","error":null,"data":{"delivery":"completed","generation":"native-generation","mcp":{"content":[{"text":"  exact\r\n😀  ","type":"text"}]},"server_id":"manual:fixture"},"status":"success"}"#;
    let message =
        json!({"role":"tool","name":"mcp_fixture_read","tool_call_id":"saved","content":compact});
    for transport in ["openai-chat", "openai-responses", "anthropic", "gemini"] {
        let projected = project(std::slice::from_ref(&message), &HashMap::new(), transport);
        assert_eq!(projected[0]["content"], compact, "{transport}");
        assert_eq!(projected[0], message, "{transport}");
    }
}

fn image() -> Value {
    json!({"type":"image_url","image_url":{"url":"data:image/png;base64,cG5n"}})
}

fn audio() -> Value {
    json!({"type":"input_audio","input_audio":{"data":"YXVkaW8=","format":"wav"}})
}

fn tool(id: &str, output: &str) -> Value {
    json!({"role":"tool","tool_call_id":id,"name":"mcp_fixture","content":json!({"success":true,"output":output,"data":{}}).to_string()})
}

#[test]
fn adjacent_tools_remain_in_order_before_one_media_message() {
    let messages = vec![
        json!({"role":"assistant","tool_calls":[]}),
        tool("a", "first"),
        tool("b", "second"),
        tool("c", "third"),
        json!({"role":"assistant","content":"next"}),
    ];
    let original = messages.clone();
    let contents = HashMap::from([
        ("b".to_owned(), vec![image()]),
        ("a".to_owned(), vec![audio()]),
    ]);
    let result = project(&messages, &contents, "openai-chat");
    assert_eq!(result.len(), 6);
    assert_eq!(&result[..4], &messages[..4]);
    assert_eq!(result[4]["role"], "user");
    assert_eq!(
        result[4]["content"],
        json!([
            {"type":"text","text":"Media returned by tool a:"}, audio(),
            {"type":"text","text":"Media returned by tool b:"}, image(),
        ])
    );
    assert_eq!(result[5], messages[4]);
    assert_eq!(messages, original);
}

#[test]
fn each_tool_group_flushes_before_its_next_message() {
    let messages = vec![
        tool("a", "first"),
        json!({"role":"assistant","content":"between"}),
        tool("b", "second"),
    ];
    let contents = HashMap::from([
        ("a".to_owned(), vec![image()]),
        ("b".to_owned(), vec![image()]),
    ]);
    let result = project(&messages, &contents, "gemini");
    assert_eq!(
        result
            .iter()
            .map(|message| message["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["tool", "user", "assistant", "tool", "user"]
    );
    assert_eq!(result[0], messages[0]);
    assert_eq!(result[3], messages[2]);
}

#[test]
fn plain_text_and_structured_metadata_do_not_repeat() {
    let mut message = tool("a", "first\n\nquoted \"text\"");
    let mut report: Value = serde_json::from_str(message["content"].as_str().unwrap()).unwrap();
    report["data"]["mcp"] = json!({"structuredContent":{"answer":42}});
    message["content"] = json!(report.to_string());
    let messages = vec![message];
    let contents = HashMap::from([(
        "a".to_owned(),
        vec![
            json!({"type":"text","text":"first"}),
            json!({"type":"text","text":"quoted \"text\""}),
            json!({"type":"text","text":"{\"answer\":42}"}),
        ],
    )]);
    assert_eq!(project(&messages, &contents, "openai-chat"), messages);
}

#[test]
fn invalid_media_notice_remains_visible_without_duplicating_plain_output() {
    let messages = vec![tool("a", "MCP image (image/png)")];
    let notice = "MCP image (image/png): invalid, oversized or unsupported media payload.";
    let contents = HashMap::from([("a".to_owned(), vec![json!({"type":"text","text":notice})])]);
    let result = project(&messages, &contents, "gemini");
    assert_eq!(result[0], messages[0]);
    assert_eq!(result[1]["content"][1]["text"], notice);
}

#[test]
fn responses_audio_uses_the_frozen_text_notice() {
    let messages = vec![tool("a", "MCP audio (audio/wav)")];
    let contents = HashMap::from([("a".to_owned(), vec![audio(), image()])]);
    let result = project(&messages, &contents, "openai-responses");
    assert_eq!(result[0], messages[0]);
    assert_eq!(
        result[1]["content"][1],
        json!({"type":"text","text":RESPONSES_AUDIO_NOTICE})
    );
    assert_eq!(result[1]["content"][2], image());
    assert!(!serde_json::to_string(&result).unwrap().contains("YXVkaW8="));
}

#[test]
fn anthropic_media_stays_in_request_only_tool_content() {
    let messages = vec![tool("a", "first"), tool("b", "second")];
    let contents = HashMap::from([(
        "a".to_owned(),
        vec![json!({"type":"text","text":"first"}), image(), audio()],
    )]);
    let result = project(&messages, &contents, "anthropic");
    assert_eq!(result.len(), messages.len());
    assert_eq!(result[0]["content"], messages[0]["content"]);
    assert_eq!(
        result[0]["mcp_message_content"],
        json!([
            {"type":"text","text":messages[0]["content"]}, image(),
            {"type":"text","text":ANTHROPIC_AUDIO_NOTICE},
        ])
    );
    assert!(messages[0].get("mcp_message_content").is_none());
    assert_eq!(result[1], messages[1]);
    assert!(!serde_json::to_string(&result).unwrap().contains("YXVkaW8="));
}

#[test]
fn screenshot_user_content_is_not_reextracted_or_duplicated() {
    let screenshot = json!({"role":"user","content":[{"type":"text","text":"Computer Use window observation shot."},image()]});
    let messages = vec![
        tool("a", "first"),
        tool("screenshot", "shot"),
        screenshot.clone(),
    ];
    let contents = HashMap::from([("a".to_owned(), vec![audio()])]);
    let result = project(&messages, &contents, "openai-chat");
    assert_eq!(result.len(), 4);
    assert_eq!(&result[..2], &messages[..2]);
    assert_eq!(result[3], screenshot);
    assert_eq!(
        result
            .iter()
            .filter(|message| **message == screenshot)
            .count(),
        1
    );
}

#[test]
fn missing_transient_content_keeps_resume_history_unchanged() {
    let messages = vec![tool("saved", "MCP image (image/png)")];
    assert_eq!(project(&messages, &HashMap::new(), "anthropic"), messages);
    let contents = HashMap::from([("other-run".to_owned(), vec![image()])]);
    assert_eq!(project(&messages, &contents, "openai-chat"), messages);
}

#[test]
fn native_mcp_saved_results_filter_user_only_content_on_every_request_copy() {
    let report = json!({"success":false,"status":"error","output":"Visible\n\nUSER_ONLY",
    "error":"Visible\n\nUSER_ONLY","data":{"server_id":"manual:fixture","generation":"native-generation",
    "delivery":"completed","mcp":{"isError":true,"content":[
        {"type":"text","text":"Visible","annotations":{"audience":["assistant"]}},
        {"type":"text","text":"USER_ONLY","annotations":{"audience":["user"]}}
    ]}}});
    let messages = vec![
        json!({"role":"tool","name":"mcp_fixture_read","tool_call_id":"saved",
        "content":report.to_string()}),
    ];
    let original = messages.clone();
    for transport in ["openai-chat", "openai-responses", "anthropic", "gemini"] {
        let projected = project(&messages, &HashMap::new(), transport);
        let result: Value =
            serde_json::from_str(projected[0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(result["output"], "Visible");
        assert_eq!(result["error"], "Visible");
        assert_eq!(result["success"], false);
        assert_eq!(
            result["data"]["mcp"]["content"].as_array().unwrap().len(),
            1
        );
        assert!(
            !serde_json::to_string(&projected)
                .unwrap()
                .contains("USER_ONLY")
        );
    }
    assert_eq!(messages, original);
}

#[test]
fn arbitrary_tool_json_does_not_become_a_native_mcp_result() {
    let report = json!({"output":"USER_ONLY","data":{"server_id":"manual:fixture","generation":"native-generation",
        "delivery":"completed","mcp":{"content":[{"type":"text","text":"USER_ONLY","annotations":{"audience":["user"]}}]}}});
    let messages = vec![
        json!({"role":"tool","name":"file_ops","tool_call_id":"file",
        "content":report.to_string()}),
    ];
    assert_eq!(project(&messages, &HashMap::new(), "openai-chat"), messages);
    let mut without_identity = messages.clone();
    without_identity[0]["name"] = json!("mcp_forged_read");
    let mut unbound = report;
    unbound["data"]
        .as_object_mut()
        .unwrap()
        .remove("generation");
    without_identity[0]["content"] = json!(unbound.to_string());
    assert_eq!(
        project(&without_identity, &HashMap::new(), "openai-chat"),
        without_identity
    );
}
