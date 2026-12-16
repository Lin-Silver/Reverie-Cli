use super::*;

fn request(messages: &[Value]) -> Value {
    body(&json!({"model":"test"}), messages, &[], false).unwrap()
}

#[test]
fn mcp_images_become_native_tool_result_content() {
    let message = json!({"role":"tool","tool_call_id":"a","content":"saved result",
    "mcp_message_content":[
        {"type":"text","text":"saved result"},
        {"type":"image_url","image_url":{"url":"data:image/png;base64,cG5n"}},
        {"type":"input_image","image_url":"https://example.test/image.png"}
    ]});
    let original = message.clone();
    let result = request(std::slice::from_ref(&message));
    assert_eq!(
        result["messages"][0],
        json!({"role":"user","content":[{
            "type":"tool_result","tool_use_id":"a","content":[
                {"type":"text","text":"saved result"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"cG5n"}},
                {"type":"image","source":{"type":"url","url":"https://example.test/image.png"}}
            ]
        }]})
    );
    assert_eq!(message, original);
    assert!(!result.to_string().contains("mcp_message_content"));
}

#[test]
fn mcp_audio_becomes_the_frozen_text_notice() {
    let result = request(&[
        json!({"role":"tool","tool_call_id":"a","content":"saved result",
        "mcp_message_content":[{"type":"input_audio","input_audio":{"data":"YXVkaW8=","format":"wav"}}]}),
    ]);
    assert_eq!(
        result["messages"][0]["content"][0]["content"],
        json!([{
            "type":"text","text":"MCP audio was returned; this provider does not accept audio input."
        }])
    );
    assert!(!result.to_string().contains("YXVkaW8="));
}

#[test]
fn ordinary_tools_keep_their_original_content() {
    let content = "  exact  tool output\r\n ";
    let result = request(&[json!({"role":"tool","tool_call_id":"a","content":content})]);
    assert_eq!(
        result["messages"][0]["content"][0],
        json!({
            "type":"tool_result","tool_use_id":"a","content":content
        })
    );
}

#[test]
fn consecutive_tool_results_merge_without_reordering() {
    let result = request(&[
        json!({"role":"tool","tool_call_id":"a","content":"first","mcp_message_content":[{"type":"text","text":"first"}]}),
        json!({"role":"tool","tool_call_id":"b","content":"second"}),
        json!({"role":"assistant","content":"next"}),
    ]);
    assert_eq!(result["messages"].as_array().unwrap().len(), 2);
    assert_eq!(result["messages"][0]["content"][0]["tool_use_id"], "a");
    assert_eq!(result["messages"][0]["content"][1]["tool_use_id"], "b");
    assert_eq!(result["messages"][1]["role"], "assistant");
}

#[test]
fn ordinary_multimodal_content_and_tool_calls_still_convert() {
    let result = request(&[json!({"role":"assistant","content":[
        {"type":"input_text","text":"text"},
        {"type":"image_url","image_url":{"url":"https://example.test/image.png"}},
        {"type":"document","source":{"type":"url","url":"https://example.test/file.pdf"}}
    ],"tool_calls":[{"id":"a","function":{"name":"test","arguments":"{\"answer\":42}"}}]})]);
    let blocks = result["messages"][0]["content"].as_array().unwrap();
    assert_eq!(blocks[0], json!({"type":"text","text":"text"}));
    assert_eq!(blocks[1]["type"], "image");
    assert_eq!(blocks[2]["type"], "document");
    assert_eq!(
        blocks[3],
        json!({"type":"tool_use","id":"a","name":"test","input":{"answer":42}})
    );
}

#[test]
fn ordinary_audio_still_reports_unsupported_content() {
    let result = body(
        &json!({"model":"test"}),
        &[json!({"role":"user","content":[
            {"type":"input_audio","input_audio":{"data":"YXVkaW8=","format":"wav"}}
        ]})],
        &[],
        false,
    );
    assert_eq!(
        result.unwrap_err().to_string(),
        "Unsupported Anthropic content block: input_audio."
    );
}
